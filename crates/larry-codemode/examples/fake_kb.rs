//! What the knowledge-base seam is for, with the spike's fake corpus to stand in for `crates/larry-kb`
//! until it implements `KbProvider`: 50 passages enter the sandbox, three citations leave it.
//!
//! `cargo run -p larry-codemode --example fake_kb`
//!
//! An example, not a test. The corpus is fake and lives here, not in the host: the host ships `NoKb`.

use std::path::Path;

use larry_codemode::{Budget, CodeMode, KbAnchor, KbHit, KbProvider};
use larry_library::Subject;

fn main() {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/larry-codemode");
    let scratch = target.join("scratch-kb");
    if let Err(error) = open_or_create(&scratch) {
        println!("could not open the scratch subject: {error}");
        return;
    }

    let with_corpus = CodeMode::with_kb(std::sync::Arc::new(Corpus::fake()));
    let no_corpus = CodeMode::new();
    let dts = with_corpus.dts();
    println!("== the kb seam ==");
    println!(
        "larry.d.ts is the same text with a corpus and without one: {} bindings, {} bytes\n",
        dts.matches("): ").count(),
        dts.len()
    );

    for (title, code, script) in [
        ("1. a real corpus: search 50, keep 3", &with_corpus, SEARCH),
        ("2. anchors: what grounds one subskill", &with_corpus, ANCHORS),
        ("3. NoKb: an empty list and a note, never a silent zero", &no_corpus, NO_CORPUS),
    ] {
        let report = code.run(&scratch, script, Budget::default());
        println!("--- {title} ---");
        for line in script.lines() {
            println!("  | {line}");
        }
        println!("  -> ok={} elapsed={:.1} ms", report.ok(), report.elapsed_ms);
        for log in &report.logs {
            println!("  log: {log}");
        }
        match &report.value {
            Ok(value) => println!("  result: {value}"),
            Err(error) => println!("  error: [{}] {}", error.kind, error.message),
        }
        println!();
    }
}

/// A subject directory for the demo, created through the library when it is not there yet.
///
/// The subskills are the ids the fake corpus files its passages under, so `kb.anchors("moves")` has a
/// real subskill to answer about: the host checks every subskill id against the map.
fn open_or_create(dir: &Path) -> larry_library::Result<()> {
    if Subject::open(dir).is_ok() {
        return Ok(());
    }
    let mut subject = Subject::create(dir, "Rust ownership", "scratch-kb")?;
    let objective = subject.create_objective("Rust ownership", "read and fix an ownership bug", 4)?;
    let mut map = objective.skill_map()?;
    map.add_subskill("moves", "Move semantics", None)?;
    map.add_subskill("borrows", "Borrowing and lifetimes", None)?;
    map.add_subskill("drop", "Drop and RAII", None)?;
    objective.save_skill_map(&map)?;
    Ok(())
}

/// Fifty fake book passages, with an owner-shaped snippet, tagged to one subskill.
struct Corpus {
    hits: Vec<KbHit>,
}

const CHAPTERS: [&str; 5] = [
    "Ownership",
    "References and Borrowing",
    "The Slice Type",
    "Ownership and Functions",
    "What is Ownership",
];

impl Corpus {
    /// The spike's corpus: 50 passages from a made-up Rust book, `score` descending.
    fn fake() -> Self {
        let hits = (0..50)
            .map(|index| KbHit {
                id: format!("doc-{:02}", index + 1),
                title: format!(
                    "The Rust Book, chapter {}: {}",
                    index / 10 + 1,
                    CHAPTERS[index % CHAPTERS.len()]
                ),
                snippet: "A binding is a name for a value, and the compiler enforces one owner at a \
                          time."
                    .to_owned(),
                score: 1.0 - (index as f64) * 0.01,
                source: "sources/rust-book.pdf".to_owned(),
                locator: format!("p. {}", 20 + index * 7),
                subskill: Some("moves".to_owned()),
            })
            .collect();
        Corpus { hits }
    }
}

impl KbProvider for Corpus {
    fn name(&self) -> &str {
        "fake-corpus (example)"
    }

    fn search(
        &self,
        _subject_dir: &Path,
        query: &str,
        k: usize,
        subskill: Option<&str>,
    ) -> Vec<KbHit> {
        let needle = query.to_lowercase();
        let mut hits: Vec<KbHit> = self
            .hits
            .iter()
            .filter(|hit| subskill.is_none_or(|id| hit.subskill.as_deref() == Some(id)))
            .filter(|hit| {
                hit.snippet.to_lowercase().contains(&needle)
                    || hit.title.to_lowercase().contains(&needle)
            })
            .take(k)
            .cloned()
            .collect();
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits
    }

    fn anchors(&self, _subject_dir: &Path, subskill: &str, k: usize) -> Vec<KbAnchor> {
        self.hits
            .iter()
            .filter(|hit| hit.subskill.as_deref() == Some(subskill))
            .take(k)
            .map(|hit| KbAnchor {
                subskill: subskill.to_owned(),
                locator: hit.locator.clone(),
                title: hit.title.clone(),
                snippet: hit.snippet.clone(),
                source: "sources/rust-book.pdf".to_owned(),
            })
            .collect()
    }
}

const SEARCH: &str = r#"
// 50 hits never reach the context: filter, cut, and return three citations.
const hits = larry.kb.search("owner", { k: 50 });
const short = hits
  .filter((h) => h.snippet.toLowerCase().includes("owner"))
  .slice(0, 3)
  .map((h) => `${h.locator}: ${h.snippet.slice(0, 46)}…`);
console.log(`searched ${hits.length}, kept ${short.length}`);
return { searched: hits.length, citations: short };
"#;

const ANCHORS: &str = r#"
// What the material actually says about one subskill: read it before asserting anything.
const anchors = larry.kb.anchors("moves", { k: 2 });
console.log(`${anchors.length} passages ground "moves"`);
return anchors.map((a) => ({ locator: a.locator, source: a.source }));
"#;

const NO_CORPUS: &str = r#"
// No corpus attached: larry.kb.search is empty, and larry.context().kb.note says why.
const hits = larry.kb.search("owner", { k: 10 });
const kb = larry.context().kb;
console.log(`provider=${kb.provider}, hits=${hits.length}`);
console.log(`note: ${kb.note ?? "(none)"}`);
return { provider: kb.provider, hits: hits.length };
"#;
