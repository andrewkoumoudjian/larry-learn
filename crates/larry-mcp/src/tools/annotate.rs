//! The two annotation tools: `learn_annotations` (what the learner marked, noted or questioned) and
//! `learn_point` (the tutor puts a passage in front of them).
//!
//! Both are thin over `larry_library::annotations` — the file is the record, and the viewer draws
//! from the same file, so nothing here keeps state. What lives here is the contract the model
//! reads, and the one rule that must hold: a point names *where to look and what to hold in mind*,
//! never the answer (SOCRATIC.md §3.3: telling is the exception, and a question is the instrument).

use larry_library::annotations::{Annotation, AnnotationKind, Author};
use larry_library::source_link::SourceTarget;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};

pub const LIST: Tool = Tool {
    name: "learn_annotations",
    title: "What the learner marked in the sources",
    description: "List the learner's annotations of this subject's sources: the passages they \
                  highlighted, the notes they wrote and the passages they asked about, with the \
                  `larry-src:` link that opens each one. Read them before choosing the next \
                  question: a highlight says what they were looking at, a note says what they think \
                  it means, and a question is what they already stumbled on — pitch the question at \
                  that, and never treat a note as evidence of understanding (SOCRATIC.md §2). Filter \
                  by `source`, by a page range, or by `subskill`; no filter lists the whole set.",
    schema: schema_list,
    run: run_list,
    read_only: true,
};

pub const POINT: Tool = Tool {
    name: "learn_point",
    title: "Point at a passage",
    description: "Put a passage of the learner's own material in front of them: it lands in their \
                  source viewer as a tutor highlight, with your one-sentence `note` on it, and the \
                  app opens it at that page. Use it when the answer is on the page and what they \
                  need is to look — \"what does 4.3 assume about spanning?\" — not when they need the \
                  answer in words (that is `learn_explain`, and only after the attempts). Give a \
                  `chunk` from learn_source_search, or a `source` with `page` and the `quote` you are \
                  pointing at. The `note` says where to look and what to hold in mind; the answer, \
                  your explanation and the next question's answer never go in it.",
    schema: schema_point,
    run: run_point,
    read_only: false,
};

fn schema_list() -> Value {
    super::schema_of::<ListArgs>()
}

fn schema_point() -> Value {
    super::schema_of::<PointArgs>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListArgs {
    /// Source id, or its path under `sources/`. Absent lists every source.
    #[serde(default)]
    source: Option<String>,
    /// First page of a PDF page range (1-based, PDF numbering).
    #[serde(default)]
    from_page: Option<u32>,
    /// Last page of the range; defaults to `from_page`.
    #[serde(default)]
    to_page: Option<u32>,
    /// Only annotations made about this subskill id.
    #[serde(default)]
    subskill: Option<String>,
    /// learner | tutor | all (default learner).
    #[serde(default)]
    author: Option<String>,
    /// At most this many, newest first (default 50, at most 200).
    #[serde(default)]
    limit: Option<usize>,
}

impl Arguments for ListArgs {
    const TOOL: &'static str = "learn_annotations";
}

fn run_list(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = ListArgs::parse(arguments)?;
    let subject = ctx.subject()?;
    let all = subject.annotations().map_err(|e| Error::tool("learn_annotations", e))?;
    let wanted_author = match args.author.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
        None | Some("learner") => Some(Author::Learner),
        Some("tutor") => Some(Author::Tutor),
        Some("all") | Some("any") => None,
        Some(other) => {
            return Err(Error::new(format!(
                "learn_annotations: `author` is learner, tutor or all (got `{other}`)"
            )));
        }
    };
    let mut picked: Vec<&Annotation> = match args.source.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
        Some(source) => {
            let from = args.from_page.unwrap_or(0);
            let to = args.to_page.unwrap_or(from).max(from);
            if from > 0 {
                all.pages(source, from, to)
            } else {
                all.for_source(source)
            }
        }
        None => all.items.iter().collect(),
    };
    if let Some(subskill) = args.subskill.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
        picked.retain(|item| item.subskill.as_deref() == Some(subskill));
    }
    if let Some(author) = wanted_author {
        picked.retain(|item| item.author == author);
    }
    // Newest first: the most recent note is the one the next question should answer to.
    picked.reverse();
    let limit = args.limit.unwrap_or(50).clamp(1, 200);
    let total = picked.len();
    picked.truncate(limit);
    let rows: Vec<Value> = picked.iter().map(|item| annotation_json(item)).collect();
    if rows.is_empty() {
        return Ok(Reply::json(json!({
            "count": 0,
            "total": 0,
            "annotations": [],
            "note": "nothing marked here yet: ask, don't look for a note",
        })));
    }
    Ok(Reply::json(json!({
        "count": rows.len(),
        "total": total,
        "skipped": all.skipped,
        "annotations": rows,
    })))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PointArgs {
    /// A chunk id from learn_source_search; its source, page and text fill in the rest.
    #[serde(default)]
    chunk: Option<String>,
    /// The source id, or its path under `sources/`. Required without `chunk`.
    #[serde(default)]
    source: Option<String>,
    /// The PDF page (1-based). Required without `chunk`.
    #[serde(default)]
    page: Option<u32>,
    /// The words on the page you are pointing at; the viewer re-anchors on it. Defaults to the
    /// chunk's opening when a `chunk` is given.
    #[serde(default)]
    quote: Option<String>,
    /// Where to look and what to hold in mind, in one sentence. Not the answer.
    note: String,
    /// The subskill it is for, so the learner's map can show it.
    #[serde(default)]
    subskill: Option<String>,
}

impl Arguments for PointArgs {
    const TOOL: &'static str = "learn_point";
}

fn run_point(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = PointArgs::parse(arguments)?;
    let note = args.note.trim();
    if note.is_empty() {
        return Err(Error::new(
            "learn_point: `note` says where to look and what to hold in mind; a bare highlight leaves the learner without a question",
        ));
    }
    let subject = ctx.subject()?;
    let chunk = args.chunk.as_deref().map(str::trim).filter(|id| !id.is_empty());
    // A chunk names its own source, page and text; without one the caller names them.
    let (source, quote, target) = match chunk {
        Some(id) => {
            let sources = crate::source::sources();
            let handle = sources
                .open(subject.dir())
                .map_err(|e| Error::tool("learn_point", e))?
                .ok_or_else(|| {
                    Error::new(format!(
                        "learn_point: nothing is indexed for `{}` yet, so chunk `{id}` cannot be opened; pass `source`, `page` and `quote` instead",
                        subject.slug()
                    ))
                })?;
            let passage = {
                let kb = handle.lock().map_err(|_| Error::new("learn_point: the index handle is poisoned"))?;
                kb.open_locator(id).map_err(|e| {
                    Error::tool(&format!("learn_point (chunk `{id}`)"), e)
                })?
            };
            let source = passage.chunk.source.clone();
            let page = passage.chunk.locator.pdf_pages.first().copied();
            let quote = match args.quote.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
                Some(quote) => quote.to_owned(),
                None => passage.chunk.text.clone(),
            };
            let mut target = SourceTarget::source(source.clone());
            target.chunk = Some(id.to_owned());
            target.page = page;
            target.section = passage.chunk.locator.section.last().cloned();
            (source, quote, target)
        }
        None => {
            let source = args
                .source
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .ok_or_else(|| Error::new("learn_point: pass a `chunk`, or a `source` with the `page` and `quote` you mean"))?;
            let quote = args
                .quote
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .ok_or_else(|| {
                    Error::new("learn_point: pass `quote`, the words on the page you are pointing at, so the viewer can mark them")
                })?;
            let mut target = SourceTarget::source(source);
            target.page = args.page.filter(|page| *page > 0);
            if target.page.is_none() {
                return Err(Error::new(
                    "learn_point: pass `page`, the 1-based PDF page the passage is on",
                ));
            }
            (source.to_owned(), quote.to_owned(), target)
        }
    };
    if quote.trim().is_empty() {
        return Err(Error::new("learn_point: the passage has no text to mark"));
    }
    let mut annotation = Annotation::new(AnnotationKind::Highlight, Author::Tutor, source.clone(), &target)
        .with_quote(&quote)
        .with_note(note);
    if let Some(subskill) = args.subskill.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
        annotation = annotation.with_subskill(subskill);
    }
    subject
        .append_annotation(&annotation)
        .map_err(|e| Error::tool("learn_point", e))?;
    let link = annotation.target.clone();
    let mut reply = json!({
        "id": annotation.id,
        "link": link,
        "locator": annotation.locator(),
        "page": annotation.page,
        "quote": annotation.quote,
        "note": note,
    });
    reply["markdown"] = json!(format!("[{}]({})", annotation.locator(), annotation.target));
    Ok(Reply::json(reply))
}

/// One annotation as the tutor reads it: the link, where it is, what it says.
///
/// A drawing comes back as `kind: "ink"` with its box and how many strokes it has, never its points:
/// the tutor reads what was drawn where, and the picture itself is one Ask Larry away in the app.
fn annotation_json(item: &Annotation) -> Value {
    if item.is_ink() {
        return json!({
            "id": item.id,
            "source": item.source,
            "link": item.target,
            "locator": item.locator(),
            "page": item.page,
            "kind": item.kind.as_str(),
            "author": item.author.as_str(),
            "bbox": item.ink_bounds(0.0),
            "strokes": item.stroke_count(),
            "note": item.note,
            "subskill": item.subskill,
            "created": item.created,
        });
    }
    json!({
        "id": item.id,
        "source": item.source,
        "link": item.target,
        "locator": item.locator(),
        "page": item.page,
        "kind": item.kind.as_str(),
        "author": item.author.as_str(),
        "quote": item.quote,
        "note": item.note,
        "subskill": item.subskill,
        "session": item.session,
        "created": item.created,
    })
}
