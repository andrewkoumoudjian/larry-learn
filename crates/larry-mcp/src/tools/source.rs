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
    description: "Bring a file from the subject's course folder or `sources/` into this subject as a \
                  source: it is copied into `sources/` (once; an identical file already there is \
                  reused) and indexed into the knowledge base on a worker thread (PDF, Markdown, \
                  plain text, LaTeX and HTML). Returns a job id at once; a second call with that \
                  `job` reports the phase it is in and, when it finishes, the counts (pages, chunks, \
                  formulas, figures, exercises). Indexing a 900-page textbook takes about three \
                  minutes, so start it, tell the learner what you are doing, and poll rather than \
                  wait. Confined to the subject directory and the learner's configured course folder.",
    schema: schema_ingest,
    run: run_ingest,
    read_only: false,
};

pub const MATERIALS_LIST: Tool = Tool {
    name: "learn_materials_list",
    title: "List course materials",
    description: "List files in the learner's configured course folder (`subject.json` `materials`) \
                  and the subject's `sources/` folder, showing relative paths, file types, sizes, \
                  and whether each file is already copied into `sources/`. Read-only and confined \
                  to the subject's materials folder.",
    schema: schema_materials_list,
    run: run_materials_list,
    read_only: true,
};

pub const MATERIALS_PEEK: Tool = Tool {
    name: "learn_materials_peek",
    title: "Peek a course material file",
    description: "Read a short bounded preview of a text/markdown/LaTeX/HTML/CSV/JSON file (e.g. a \
                  syllabus or course schedule) inside the learner's configured course folder or \
                  `sources/`. For binary files such as PDFs, returns basic metadata and advises \
                  using `learn_source_ingest`. Read-only and confined to the course folder.",
    schema: schema_materials_peek,
    run: run_materials_peek,
    read_only: true,
};

fn schema_search() -> Value {
    super::schema_of::<SearchArgs>()
}

fn schema_ingest() -> Value {
    super::schema_of::<IngestArgs>()
}

fn schema_materials_list() -> Value {
    super::schema_of::<MaterialsListArgs>()
}

fn schema_materials_peek() -> Value {
    super::schema_of::<MaterialsPeekArgs>()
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

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MaterialsListArgs {
    /// Subject slug; defaults to this session's subject.
    #[serde(default)]
    subject: Option<String>,
    /// Optional subdirectory inside the course folder to list.
    #[serde(default)]
    subdir: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MaterialsPeekArgs {
    /// Subject slug; defaults to this session's subject.
    #[serde(default)]
    subject: Option<String>,
    /// Path relative to the course folder (or `sources/`) or an absolute path inside it.
    path: String,
    /// Maximum bytes to return (default 4096, max 16384).
    #[serde(default)]
    max_bytes: Option<usize>,
}

impl Arguments for SearchArgs {
    const TOOL: &'static str = "learn_source_search";
}
impl Arguments for IngestArgs {
    const TOOL: &'static str = "learn_source_ingest";
}
impl Arguments for MaterialsListArgs {
    const TOOL: &'static str = "learn_materials_list";
}
impl Arguments for MaterialsPeekArgs {
    const TOOL: &'static str = "learn_materials_peek";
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
            "learn_source_ingest: pass `path` to start indexing a source, or `job` to report one already running",
        ));
    };
    let materials_dir = subject
        .meta()
        .materials
        .as_deref()
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
        .map(std::path::PathBuf::from);
    let resolved = resolve_confined(&root, materials_dir.as_deref(), path, "learn_source_ingest")?;
    let path = bring_in(&root, &resolved)?;
    let license = args.license.as_deref().map(str::trim).filter(|l| !l.is_empty()).unwrap_or("unknown");
    let id = sources.start(&root, &path, license)?;
    Ok(Reply::json(json!({
        "job": id,
        "state": "running",
        "stage": "queued",
        "source": path.display().to_string(),
        "subject": subject.slug(),
        "poll": format!("learn_source_ingest {{ job: \"{id}\" }}"),
        "next": "tell the learner the source is being indexed, keep teaching, and poll this job between questions",
    })))
}

fn run_materials_list(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = MaterialsListArgs::parse(arguments)?;
    let subject = super::subject_of(ctx, args.subject.as_deref())?;
    let root = subject.dir().to_path_buf();
    let materials_dir = subject
        .meta()
        .materials
        .as_deref()
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
        .map(std::path::PathBuf::from);
    let mut imported_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut sources_files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root.join("sources")) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_file())
                && let Some(name) = entry.file_name().to_str()
                && !name.starts_with('.')
            {
                imported_names.insert(name.to_owned());
                let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                sources_files.push(json!({ "name": name, "bytes": bytes }));
            }
        }
    }
    sources_files.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));

    let mut course_files = Vec::new();
    let mut truncated = false;
    if let Some(dir) = &materials_dir {
        let base = match args.subdir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(sub) => resolve_confined(&root, Some(dir), sub, "learn_materials_list")?,
            None => dir.clone(),
        };
        if base.is_dir() {
            walk_materials(&base, &base, 0, &imported_names, &mut course_files, &mut truncated);
        }
    }
    Ok(Reply::json(json!({
        "subject": subject.slug(),
        "materials_folder": materials_dir.as_ref().map(|d| d.display().to_string()),
        "course_files": course_files,
        "truncated": truncated,
        "sources": sources_files,
    })))
}

fn run_materials_peek(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = MaterialsPeekArgs::parse(arguments)?;
    let subject = super::subject_of(ctx, args.subject.as_deref())?;
    let root = subject.dir().to_path_buf();
    let materials_dir = subject
        .meta()
        .materials
        .as_deref()
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
        .map(std::path::PathBuf::from);
    let path = resolve_confined(&root, materials_dir.as_deref(), args.path.trim(), "learn_materials_peek")?;
    if !path.is_file() {
        return Err(Error::new(format!("learn_materials_peek: no file at {}", path.display())));
    }
    let meta = std::fs::metadata(&path).map_err(|e| Error::new(format!("learn_materials_peek: {e}")))?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    const TEXT_EXTS: [&str; 9] = ["md", "markdown", "txt", "tex", "html", "htm", "csv", "json", "toml"];
    if !TEXT_EXTS.contains(&ext.as_str()) {
        return Ok(Reply::json(json!({
            "path": path.display().to_string(),
            "extension": ext,
            "bytes": meta.len(),
            "binary": true,
            "note": "binary file: ingest it with learn_source_ingest to index and search its contents",
        })));
    }
    let limit = args.max_bytes.unwrap_or(4_096).clamp(128, 16_384);
    use std::io::Read;
    let mut file = std::fs::File::open(&path).map_err(|e| Error::new(format!("learn_materials_peek: {e}")))?;
    let mut buf = vec![0u8; limit];
    let n = file.read(&mut buf).map_err(|e| Error::new(format!("learn_materials_peek: {e}")))?;
    buf.truncate(n);
    let text = String::from_utf8_lossy(&buf).into_owned();
    Ok(Reply::json(json!({
        "path": path.display().to_string(),
        "extension": ext,
        "bytes": meta.len(),
        "truncated": meta.len() > n as u64,
        "text": text,
    })))
}

fn walk_materials(
    root: &std::path::Path,
    dir: &std::path::Path,
    depth: usize,
    imported: &std::collections::HashSet<String>,
    out: &mut Vec<Value>,
    truncated: &mut bool,
) {
    const MAX_DEPTH: usize = 4;
    const MAX_FILES: usize = 200;
    if depth > MAX_DEPTH || out.len() >= MAX_FILES {
        if out.len() >= MAX_FILES {
            *truncated = true;
        }
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut list: Vec<_> = entries.flatten().collect();
    list.sort_by_key(|e| e.file_name());
    for entry in list {
        if out.len() >= MAX_FILES {
            *truncated = true;
            return;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            walk_materials(root, &path, depth + 1, imported, out, truncated);
        } else if entry.file_type().is_ok_and(|t| t.is_file()) {
            let rel = path.strip_prefix(root).unwrap_or(&path).display().to_string();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
            let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push(json!({
                "path": path.display().to_string(),
                "relative": rel,
                "name": name,
                "extension": ext,
                "bytes": bytes,
                "imported": imported.contains(&name),
            }));
        }
    }
}

/// Resolves `raw` and confines it to either the subject directory or its configured `materials`
/// course folder (canonicalized to defeat `..` and symlink escapes).
fn resolve_confined(
    subject_dir: &std::path::Path,
    materials_dir: Option<&std::path::Path>,
    raw: &str,
    tool: &str,
) -> Result<std::path::PathBuf> {
    let given = std::path::PathBuf::from(raw);
    let candidate = if given.is_absolute() {
        given
    } else if let Some(mat) = materials_dir
        && mat.join(&given).exists()
    {
        mat.join(&given)
    } else {
        subject_dir.join(&given)
    };
    let canonical = candidate
        .canonicalize()
        .map_err(|e| Error::new(format!("{tool}: cannot access `{raw}`: {e}")))?;
    let mut allowed = Vec::new();
    if let Ok(sub) = subject_dir.canonicalize() {
        allowed.push(sub);
    }
    if let Some(mat) = materials_dir
        && let Ok(mat_c) = mat.canonicalize()
    {
        allowed.push(mat_c);
    }
    if allowed.iter().any(|root| canonical.starts_with(root)) {
        Ok(canonical)
    } else {
        Err(Error::new(format!(
            "{tool}: `{raw}` is outside this subject directory and its configured course folder; ask the learner to attach the folder or drop the file into Sources"
        )))
    }
}

/// The subject's own copy of `path`: the file itself when it is already in `sources/`, else a
/// streaming copy there (reused when an earlier copy has identical bytes, without reading huge
/// PDFs into RAM).
fn bring_in(root: &std::path::Path, path: &std::path::Path) -> Result<std::path::PathBuf> {
    const KINDS: [&str; 6] = ["pdf", "md", "markdown", "txt", "tex", "html"];
    if !path.is_file() {
        return Err(Error::new(format!("learn_source_ingest: no file at {}", path.display())));
    }
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase();
    if !KINDS.contains(&extension.as_str()) {
        return Err(Error::new(format!(
            "learn_source_ingest: `{}` is a `{extension}` file; a source is a PDF, or Markdown, text, LaTeX or HTML notes",
            path.display()
        )));
    }
    let sources = root.join("sources");
    if path.parent().is_some_and(|parent| parent == sources) {
        return Ok(path.to_path_buf());
    }
    std::fs::create_dir_all(&sources).map_err(|e| Error::new(format!("learn_source_ingest: {e}")))?;
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("source");
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    for n in 1..100 {
        let candidate = if n == 1 { sources.join(name) } else { sources.join(format!("{stem} ({n}).{ext}")) };
        if candidate.exists() {
            if files_equal(path, &candidate) {
                return Ok(candidate);
            }
            continue;
        }
        std::fs::copy(path, &candidate).map_err(|e| Error::new(format!("learn_source_ingest: {e}")))?;
        return Ok(candidate);
    }
    Err(Error::new("learn_source_ingest: too many files share that name in sources/"))
}

/// Streaming equality check (metadata length + 64 KiB buffered chunks) so a 500 MiB textbook is
/// never loaded whole into memory.
fn files_equal(a: &std::path::Path, b: &std::path::Path) -> bool {
    use std::io::Read;
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else { return false };
    if ma.len() != mb.len() {
        return false;
    }
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let mut ba = [0u8; 64 * 1024];
    let mut bb = [0u8; 64 * 1024];
    loop {
        let (Ok(na), Ok(nb)) = (fa.read(&mut ba), fb.read(&mut bb)) else { return false };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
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
