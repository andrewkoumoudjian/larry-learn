//! The two `learn_source_*` tools: search the subject's textbook, and index one into it.
//!
//! Both are thin: [`crate::source`] owns the open indexes and the ingest jobs. What lives here is
//! the contract the model reads, and the one rule that must hold whatever the corpus says — a
//! passage that carries the committed answer to an open practice problem is not handed over
//! (SOCRATIC.md §3.2: cite and quote the book, never paste the answer to a question the learner is
//! still working on).

use larry_kb::types::Locator;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};
use crate::source::sources;

/// How many words a quotation must repeat before it counts as the answer, not a coincidence.
const LEAK_WORDS: usize = 6;

pub const SEARCH: Tool = Tool {
    name: "learn_source_search",
    title: "Search the subject's textbook",
    description: "Search the textbook and lecture notes indexed for this subject and get passages \
                  back with a citation you can show: `Calculus Volume 1 §3.6, p. 290`, and the \
                  `link` that opens that page in the learner's side panel. Use it before \
                  you explain something that a book states better than you would, and to quote the \
                  book's own wording. Whenever you refer the learner to the text, point with a \
                  Markdown link and the hit's own `link` — `[§3.6, p. 290](larry-src:…)` — never the \
                  bare words: citing the source is pointing, not telling (SOCRATIC.md §1). A \
                  passage that repeats the committed answer to a practice \
                  problem the learner has not concluded comes back `withheld`, with its citation and \
                  no text: that is deliberate, so cite the section and keep asking (SOCRATIC.md \
                  §3.2). `k` is the number of passages (default 5, at most 12).",
    schema: schema_search,
    run: run_search,
    read_only: true,
};

pub const INGEST: Tool = Tool {
    name: "learn_source_ingest",
    title: "Index a textbook",
    description: "Index a PDF from the learner's disk into this subject's knowledge base, on a \
                  worker thread: this returns a job id at once, and a second call with that `job` \
                  reports the phase it is in and, when it finishes, the counts (pages, chunks, \
                  formulas, figures, exercises). Indexing a 900-page textbook takes about three \
                  minutes, so start it, tell the learner what you are doing, and poll rather than \
                  wait. Ask before indexing: the file is the learner's, and the index is a \
                  derivative of it.",
    schema: schema_ingest,
    run: run_ingest,
    read_only: false,
};

fn schema_search() -> Value {
    super::schema_of::<SearchArgs>()
}

fn schema_ingest() -> Value {
    super::schema_of::<IngestArgs>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchArgs {
    /// Subject slug; defaults to this session's subject.
    #[serde(default)]
    subject: Option<String>,
    /// What to look for, in the learner's words or the book's ("chain rule intuition").
    query: String,
    /// Passages to return (default 5, at most 12).
    #[serde(default)]
    k: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct IngestArgs {
    /// Subject slug; defaults to this session's subject.
    #[serde(default)]
    subject: Option<String>,
    /// The PDF to index, an absolute path or one inside the subject's directory.
    #[serde(default)]
    path: Option<String>,
    /// The job id an earlier call returned, to report its progress.
    #[serde(default)]
    job: Option<String>,
    /// The licence to record for the source (`CC BY 4.0`, `public domain`, `my own copy`).
    #[serde(default)]
    license: Option<String>,
}

impl Arguments for SearchArgs {
    const TOOL: &'static str = "learn_source_search";
}
impl Arguments for IngestArgs {
    const TOOL: &'static str = "learn_source_ingest";
}

fn run_search(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = SearchArgs::parse(arguments)?;
    let query = args.query.trim();
    if query.is_empty() {
        return Err(Error::new("learn_source_search: `query` must not be empty"));
    }
    let k = args.k.unwrap_or(5).clamp(1, 12);
    let subject = super::subject_of(ctx, args.subject.as_deref())?;
    let root = subject.dir().to_path_buf();
    let sources = sources();
    let Some(handle) = sources.open(&root)? else {
        return Err(Error::new(format!(
            "learn_source_search: nothing is indexed for `{}` yet. Index a textbook with \
             learn_source_ingest {{ path: \"/path/to/book.pdf\" }}, or work from the curriculum and \
             learner-notes.md",
            subject.slug()
        )));
    };
    let kb = handle
        .lock()
        .map_err(|_| Error::new("learn_source_search: the index handle is poisoned"))?;
    let hits = kb.search(query, k).map_err(|e| Error::tool("learn_source_search", e))?;
    let open = open_answers(ctx)?;
    let mut found = Vec::new();
    for hit in &hits {
        let passage = kb.open_locator(&hit.chunk_id).ok();
        let text = passage.as_ref().map(|p| p.chunk.text.clone()).unwrap_or_default();
        let leaked = open
            .iter()
            .find(|(_, _, solution)| repeats(solution, &text))
            .map(|(id, statement, _)| (id.clone(), statement.clone()));
        let figures: Vec<Value> = passage
            .as_ref()
            .map(|passage| passage.figures.iter().map(figure_json).collect())
            .unwrap_or_default();
        let mut row = json!({
            "id": hit.chunk_id,
            "cite": hit.cite,
            "link": crate::source::location_link(&hit.locator.source, Some(&hit.chunk_id), &hit.locator),
            "locator": locator_json(&hit.locator),
            "score": f64::from(hit.score),
            "title": hit.locator.section.last().cloned().unwrap_or_default(),
            "kind": passage.as_ref().map(|p| p.chunk.kind.clone()).unwrap_or_default(),
            "figures": figures,
        });
        if let Some(fields) = row.as_object_mut() {
            match leaked {
                Some((problem, statement)) => {
                    fields.insert("withheld".to_owned(), json!(true));
                    fields.insert(
                        "why".to_owned(),
                        json!(format!(
                            "this passage repeats the answer committed for `{problem}` (\"{}\"), which the learner is \
                             still working on: cite the section, do not quote the passage, and keep asking",
                            truncate(&statement, 90)
                        )),
                    );
                    fields.insert("text".to_owned(), Value::Null);
                }
                None => {
                    fields.insert("withheld".to_owned(), json!(false));
                    fields.insert("text".to_owned(), json!(truncate(&text, 1200)));
                }
            }
        }
        found.push(row);
    }
    Ok(Reply::json(json!({
        "subject": subject.slug(),
        "query": query,
        "model": kb.model(),
        "index": kb.layout().db().display().to_string(),
        "hits": found,
        "withheld": found.iter().filter(|row| row["withheld"] == json!(true)).count(),
        "next": "cite as a Markdown link — `[§3.6, p. 290](larry-src:…)`, the hit's own `link` — so the learner can open the page, and keep their work theirs",
    })))
}

fn run_ingest(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = IngestArgs::parse(arguments)?;
    let subject = super::subject_of(ctx, args.subject.as_deref())?;
    let root = subject.dir().to_path_buf();
    let sources = sources();
    if let Some(id) = args.job.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        let job = sources.job(id).ok_or_else(|| {
            Error::new(format!(
                "learn_source_ingest: no job `{id}` in this process (jobs are not persisted across restarts); start one with `path`"
            ))
        })?;
        let report = job.report.as_ref().map(|report| report_json(report));
        return Ok(Reply::json(json!({
            "job": id,
            "state": job.state,
            "stage": job.stage,
            "elapsed_seconds": round(job.elapsed),
            "source": job.source.display().to_string(),
            "subject": job.subject.display().to_string(),
            "report": report,
            "error": job.error,
        })));
    }
    let Some(path) = args.path.as_deref().map(str::trim).filter(|path| !path.is_empty()) else {
        return Err(Error::new(
            "learn_source_ingest: pass `path` to start indexing a PDF, or `job` to report one already running",
        ));
    };
    let path = resolve(&root, path);
    let license = args.license.as_deref().map(str::trim).filter(|l| !l.is_empty()).unwrap_or("unknown");
    let id = sources.start(&root, &path, license)?;
    Ok(Reply::json(json!({
        "job": id,
        "state": "running",
        "stage": "queued",
        "source": path.display().to_string(),
        "subject": subject.slug(),
        "poll": format!("learn_source_ingest {{ job: \"{id}\" }}"),
        "next": "tell the learner the book is being indexed, keep teaching, and poll this job between questions",
    })))
}

/// The objective's open problems as `(id, statement, solution)`: what must not be quoted.
fn open_answers(ctx: &Ctx) -> Result<Vec<(String, String, String)>> {
    let objective = match ctx.objective(None) {
        Ok(objective) => objective,
        Err(_) => return Ok(Vec::new()),
    };
    let problems = objective.problems().map_err(|e| Error::tool("learn_source_search", e))?;
    Ok(problems
        .iter()
        .filter(|problem| problem.is_pending())
        .map(|problem| (problem.id.clone(), problem.statement.clone(), problem.solution.clone()))
        .collect())
}

/// Whether `text` repeats a run of `LEAK_WORDS` words of `sensitive`: the same test
/// `learn_viz_check` applies to a figure (tools/viz.rs), because a quotation is a quotation whether
/// it arrives as an image or as prose.
fn repeats(sensitive: &str, text: &str) -> bool {
    let windows: Vec<String> = words(sensitive)
        .windows(LEAK_WORDS)
        .map(|window| window.join(" "))
        .collect();
    if windows.is_empty() {
        return false;
    }
    let written = words(text).join(" ");
    windows.into_iter().any(|window| written.contains(&window))
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The path as given when it names a file, else one inside the subject's directory: a model that
/// quotes `sources/book.pdf` means the subject's, and one that quotes a working path means that.
fn resolve(root: &std::path::Path, path: &str) -> std::path::PathBuf {
    let given = std::path::PathBuf::from(path);
    if given.is_absolute() || given.is_file() {
        given
    } else {
        root.join(given)
    }
}

fn locator_json(locator: &Locator) -> Value {
    json!({
        "source": locator.source,
        "pages": locator.pages,
        "pdf_pages": locator.pdf_pages,
        "section": locator.section,
    })
}

fn figure_json(figure: &larry_kb::types::Figure) -> Value {
    json!({
        "id": figure.id,
        "number": figure.number,
        "caption": figure.caption,
        "page": figure.page,
        "media": figure.path.as_ref().map(|path| path.display().to_string()),
    })
}

fn report_json(report: &larry_kb::types::IngestReport) -> Value {
    json!({
        "source": report.source,
        "unchanged": report.unchanged,
        "pages": report.pages,
        "chunks": report.chunks,
        "formulas": report.formulas,
        "formulas_refused": report.formulas_rejected + report.formulas_bad_latex,
        "formulas_in_chunks": report.formulas_in_chunks,
        "formulas_in_chunks_bad": report.formulas_in_chunks_bad,
        "figures": report.figures,
        "crops": report.crops,
        "exercises": report.exercises,
        "answered": report.answered,
        "folio_offset": report.folio_offset,
        "db_bytes": report.db_bytes,
        "ms": {
            "extract": report.ms_extract,
            "math": report.ms_math,
            "embed": report.ms_embed,
            "store": report.ms_store,
        },
    })
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head}…")
}

fn round(seconds: f64) -> f64 {
    (seconds * 10.0).round() / 10.0
}
