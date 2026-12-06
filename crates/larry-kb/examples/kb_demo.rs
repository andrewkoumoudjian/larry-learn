//! The knowledge-base spike, end to end: ingest a real textbook PDF, build the hybrid index, run
//! realistic queries, print locators/citations/timings/sizes, and align a small curriculum map.
//!
//! ```text
//! CARGO_TARGET_DIR=target/larry-kb cargo run --release -p larry-kb --example kb_demo -- \
//!   target/kb-sandbox/subject target/kb-sandbox/sources/calculus-vol1.pdf target/kb-sandbox/models
//! ```
//!
//! Everything it writes stays under the sandbox directory it is given.

use std::path::{Path, PathBuf};
use std::time::Instant;

use larry_kb::SearchMode;
use larry_kb::align::{self, AnchorsFile};
use larry_kb::kb::{IngestOptions, Kb};
use larry_kb::types::{AnchorStatus, SourceMeta};

const CURRICULUM_MAP: &str = "\
# Calculus 1 — curriculum map

| Unit | Depends on | Learner outcome | Evidence of use |
| --- | --- | --- | --- |
| Unit 1: Limits and continuity | — | Evaluate limits, including one-sided limits and the squeeze theorem, and decide whether a function is continuous | Solves a limit without a graph, states why the limit exists |
| Unit 2: The derivative | Unit 1 | Define the derivative as a limit and compute derivatives from the definition | Computes f'(a) from the definition and explains each step |
| Unit 3: Differentiation rules | Unit 2 | Differentiate products, quotients and compositions, including the chain rule, implicitly and with inverse functions | Applies the chain rule to a composite and explains why the inner derivative appears |
| Unit 4: Applications of derivatives | Unit 3 | Use derivatives for related rates, extrema, curve shape and optimisation | Sets up a related-rates problem and justifies the model |
";

const QUERIES: [&str; 5] = [
    "chain rule intuition",
    "limit of sin x over x",
    "related rates ladder problem",
    "derivative of a composite function proof",
    "linear approximation and differentials",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let subject = PathBuf::from(args.next().unwrap_or_else(|| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/kb-sandbox/subject"
        )
        .to_string()
    }));
    let pdf = PathBuf::from(args.next().unwrap_or_else(|| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/kb-sandbox/sources/calculus-vol1.pdf"
        )
        .to_string()
    }));
    let models = PathBuf::from(args.next().unwrap_or_else(|| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/kb-sandbox/models"
        )
        .to_string()
    }));

    section("open");
    let started = Instant::now();
    let mut kb = Kb::open(&subject, Some(&models))?;
    println!("subject {}", subject.display());
    println!("index   {}", kb.layout().db().display());
    println!("model   {} (dense: {})", kb.model(), kb.has_dense());
    println!("open    {} ms", started.elapsed().as_millis());

    section("ingest");
    let options = IngestOptions {
        now: now_rfc3339(),
        crop_media: true,
        pdfium: std::env::var_os("PDFIUM_LIB_PATH").map(PathBuf::from),
        // The licence the source is under is the caller's to say (`KB_DEMO_LICENSE`); the demo
        // never claims one for a book it did not check.
        license: std::env::var_os("KB_DEMO_LICENSE")
            .and_then(|value| value.into_string().ok())
            .unwrap_or_else(|| "unspecified".to_string()),
    };
    let started = Instant::now();
    let report = kb.ingest(&pdf, &options)?;
    let total = started.elapsed().as_millis();
    println!("source       {}", report.source);
    println!("pages        {}", report.pages);
    println!(
        "chunks       {}  (store {} / vectors {})",
        report.chunks,
        kb.store().counts()?.0,
        kb.store().counts()?.1
    );
    let found = report.formulas + report.formulas_rejected + report.formulas_bad_latex;
    println!(
        "formulas     {found} regions: {} replaced, {} refused (pdf-inspector gate), {} bad latex, {} unmatched",
        report.formulas, report.formulas_rejected, report.formulas_bad_latex, report.formulas_unmatched
    );
    println!(
        "gate         {} spans in chunks, {} refused there (must be 0)",
        report.formulas_in_chunks, report.formulas_in_chunks_bad
    );
    println!("reasons      {:?}", report.math_reasons);
    for (reason, raw, latex) in &report.math_samples {
        println!("  {reason:<28} raw={raw:.60?} latex={latex:.60?}");
    }
    println!(
        "figures      {} captions, {} crops",
        report.figures, report.crops
    );
    println!(
        "exercises    {} found, {} with a book answer",
        report.exercises, report.answered
    );
    println!(
        "timings      extract {} ms · math {} ms · embed {} ms · store {} ms · total {} ms",
        report.ms_extract, report.ms_math, report.ms_embed, report.ms_store, total
    );
    println!(
        "disk         {} bytes ({:.1} MiB)",
        report.db_bytes,
        report.db_bytes as f64 / 1048576.0
    );
    println!("catalog      {}", kb.layout().catalog().display());
    println!(
        "folio offset {} (votes {:?})",
        report.folio_offset,
        &report.folio_votes[..report.folio_votes.len().min(3)]
    );
    println!("index.md     {}", kb.layout().index().display());

    section("incremental re-ingest");
    let started = Instant::now();
    let again = kb.ingest(&pdf, &options)?;
    println!(
        "unchanged {} in {} ms",
        again.unchanged,
        started.elapsed().as_millis()
    );

    section("queries");
    for query in QUERIES {
        println!("\n> {query}");
        let started = Instant::now();
        let hits = kb.search(query, 3)?;
        let elapsed = started.elapsed();
        for (rank, hit) in hits.iter().enumerate() {
            println!(
                "  {}. {:>7.4}  {}  [{}]",
                rank + 1,
                hit.score,
                hit.cite,
                hit.chunk_id
            );
            println!("     {}", first_sentence(&hit.preview, 150));
        }
        println!("  {} hits in {} µs", hits.len(), elapsed.as_micros());
    }

    section("lexical vs dense");
    for mode in [SearchMode::Lexical, SearchMode::Dense, SearchMode::Hybrid] {
        let started = Instant::now();
        let hits = kb.search_mode("related rates ladder", 3, mode)?;
        println!(
            "{mode:?}: {} in {} µs → {}",
            hits.len(),
            started.elapsed().as_micros(),
            hits.first().map(|h| h.cite.clone()).unwrap_or_default()
        );
    }

    section("open a locator");
    if let Some(hit) = kb.search("chain rule intuition", 1)?.first() {
        let passage = kb.open_locator(&hit.chunk_id)?;
        println!("cite    {}", passage.cite);
        println!("section {}", passage.chunk.locator.section.join(" › "));
        println!(
            "pages   pdf {:?} / printed {:?}",
            passage.chunk.locator.pdf_pages, passage.chunk.locator.pages
        );
        println!("tokens  {}", passage.chunk.tokens);
        println!(
            "figures {:?}",
            passage
                .figures
                .iter()
                .map(|f| (f.number.clone(), f.path.clone()))
                .collect::<Vec<_>>()
        );
        println!("neighbours {:?}", passage.neighbours);
        println!("\n{}", truncate(&passage.chunk.text, 900));
    }

    section("exercise bank");
    let problems = kb.problems(&report.source, "6", &now_rfc3339())?;
    println!("chapter 6 problems with a book answer: {}", problems.len());
    if let Some(problem) = problems.iter().find(|p| p.solution.len() > 20) {
        println!("  id        {}", problem.id);
        println!("  statement {}", truncate(&problem.statement, 200));
        println!("  solution  {}", truncate(&problem.solution, 200));
    }
    let objective = subject.join("objectives/calculus-1-foundations");
    let written = kb.write_exercise_bank(
        &report.source,
        "6",
        &objective.join("problems"),
        &["chain-rule".to_string()],
        &now_rfc3339(),
    )?;
    println!(
        "written to {}: {written} files",
        objective.join("problems").display()
    );

    section("anchor a curriculum map");
    let map = subject.join("curriculum/curriculum-map.md");
    if let Some(parent) = map.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // A subject's own map is the learner's: align against it, and write the demo's only where
    // there is none.
    let curriculum = match std::fs::read_to_string(&map) {
        Ok(existing) if !existing.trim().is_empty() => existing,
        _ => {
            std::fs::write(&map, CURRICULUM_MAP)?;
            CURRICULUM_MAP.to_string()
        }
    };
    let started = Instant::now();
    let anchors = kb.propose_anchors(&curriculum, &now_rfc3339(), 4)?;
    println!(
        "proposed {} targets in {} ms",
        anchors.targets.len(),
        started.elapsed().as_millis()
    );
    for target in &anchors.targets {
        println!("\n{} ({})", target.name, target.id);
        for anchor in &target.anchors {
            println!(
                "  {:>6.4} {:9} {}  p.{:?}\n         {}",
                anchor.score,
                anchor.status.as_str(),
                anchor.locator.section.last().cloned().unwrap_or_default(),
                anchor.locator.pdf_pages,
                truncate(&anchor.quote, 110)
            );
        }
    }

    // Stage 2: the agent opens the top proposal for Unit 3 and confirms it.
    if let Some(unit) = anchors
        .targets
        .iter()
        .find(|t| t.id == "unit-3-differentiation-rules")
        && let Some(top) = unit.anchors.first()
    {
        {
            let passage = kb.open_locator(&top.chunk)?;
            let judged = kb.judge_anchor(
                &unit.id,
                &top.chunk,
                AnchorStatus::Confirmed,
                "The section derives and states the chain rule; the anchor is the right place to read it.",
                &now_rfc3339(),
            )?;
            println!(
                "\nconfirmed {} → {} ({} confirmed anchor(s))",
                judged.id,
                passage.cite,
                judged
                    .anchors
                    .iter()
                    .filter(|a| a.status == AnchorStatus::Confirmed)
                    .count()
            );
        }
    }
    let file = align::read_file(&kb.layout().anchors())?.unwrap_or(AnchorsFile {
        version: 1,
        source_hash: String::new(),
        updated: String::new(),
        targets: Vec::new(),
    });
    println!(
        "anchors.json: {} bytes, {} targets, {:.1} KiB store",
        std::fs::metadata(kb.layout().anchors())
            .map(|m| m.len())
            .unwrap_or(0),
        file.targets.len(),
        kb.store().db_bytes() as f64 / 1024.0
    );

    section("media");
    let media = kb.layout().media_dir();
    let mut files: Vec<PathBuf> = walk(&media);
    files.sort();
    println!("{} crops under {}", files.len(), media.display());
    let bytes: u64 = files
        .iter()
        .filter_map(|path| std::fs::metadata(path).ok().map(|m| m.len()))
        .sum();
    println!("{:.1} KiB total", bytes as f64 / 1024.0);
    for path in files.iter().take(5) {
        println!("  {}", path.display());
    }

    section("sources");
    let sources: Vec<SourceMeta> = kb.sources()?;
    for source in sources {
        println!(
            "{} · {} pp · {} · sha {}…",
            source.id,
            source.pages,
            source.license,
            &source.sha256[..12]
        );
    }
    println!(
        "\nschema: {}",
        kb.store()
            .meta("schema_version")?
            .unwrap_or_else(|| "-".to_string())
    );
    Ok(())
}

fn section(title: &str) {
    println!("\n=== {title} ===");
}

fn truncate(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let cut: String = flat.chars().take(max).collect();
    format!("{cut}…")
}

fn first_sentence(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = flat.find(". ").map_or(flat.len(), |index| index + 1);
    truncate(&flat[..end], max)
}

fn walk(directory: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// RFC 3339 in UTC. One local wall-clock read, at the demo's boundary.
#[allow(clippy::disallowed_methods)]
fn now_rfc3339() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as i64;
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// Hinnant's civil-from-days: days since 1970-01-01 to `(year, month, day)`.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { y + 1 } else { y }, month, day)
}
