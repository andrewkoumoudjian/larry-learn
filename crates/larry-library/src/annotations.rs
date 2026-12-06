//! `sources/annotations.jsonl`: what the learner marked in a source, and what the tutor pointed at
//! (`LIBRARY_FORMAT.md` §13.1).
//!
//! The file is append-only (§19), one JSON object per line, and holds every annotation of every
//! source in the subject. An edit appends a newer record with the *same* `id`; a delete appends
//! `{"id":"an_…","deleted":true}`. [`Annotations::read`] folds the lines to the current set, so a
//! record is never rewritten and a bad line costs one row instead of the file.
//!
//! A record is a place in a source ([`SourceTarget`], the `larry-src:` link the tutor cites), the
//! quoted text, and where the quote sat — PDF points for a page, a heading and a line range for
//! Markdown. `prefix`/`suffix` re-anchor a quote whose page changed under a re-index.
//!
//! The file is not hidden, so `Subject::state_paths` already feeds it to the fingerprint
//! (`fingerprint.rs` collects `sources/` to four levels and skips only dotfiles): writing one wakes
//! the UI with no extra wiring.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::date;
use crate::error::{Error, Result};
use crate::paths;
use crate::source_link::SourceTarget;

/// The annotations file's name under `sources/`.
pub const FILE: &str = "annotations.jsonl";

/// The longest quote a record keeps, in characters (§13.1): a selection, clipped.
pub const QUOTE_LIMIT: usize = 500;

/// The longest `prefix`/`suffix` a record keeps, in characters: enough to re-anchor a quote.
pub const CONTEXT_LIMIT: usize = 32;

/// What an annotation is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnnotationKind {
    /// A marked passage, with no words of the learner's own.
    #[default]
    Highlight,
    /// A marked passage with a note on it.
    Note,
    /// A passage the learner asked Larry about.
    Question,
    /// Ink drawn on the page: strokes, not words (`strokes`).
    Ink,
}

impl AnnotationKind {
    /// The word the file and the tools use.
    pub fn as_str(self) -> &'static str {
        match self {
            AnnotationKind::Highlight => "highlight",
            AnnotationKind::Note => "note",
            AnnotationKind::Question => "question",
            AnnotationKind::Ink => "ink",
        }
    }

    /// [`Self::as_str`] read back; anything else is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "highlight" => Some(AnnotationKind::Highlight),
            "note" => Some(AnnotationKind::Note),
            "question" | "ask" => Some(AnnotationKind::Question),
            "ink" | "drawing" => Some(AnnotationKind::Ink),
            _ => None,
        }
    }
}

/// Who wrote an annotation: the learner, or the tutor pointing at a passage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    #[default]
    Learner,
    Tutor,
}

impl Author {
    /// The word the file and the tools use.
    pub fn as_str(self) -> &'static str {
        match self {
            Author::Learner => "learner",
            Author::Tutor => "tutor",
        }
    }

    /// [`Self::as_str`] read back; anything else is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "learner" => Some(Author::Learner),
            "tutor" => Some(Author::Tutor),
            _ => None,
        }
    }
}

/// The ink a pen draws with: four named inks, never a free colour.
///
/// The record stores the name, so a theme change re-inks every drawing; the view maps each one to a
/// palette token (`annotate::ink::ink_color`): graphite to the text ink, and the other three to the
/// theme's accent, red and green — DESIGN.md §2 keeps hue off the glass except where the learner put
/// it there deliberately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InkColor {
    /// The page's own ink: the text colour, as a pencil.
    #[default]
    Graphite,
    /// The theme's accent.
    Accent,
    /// The theme's red.
    Red,
    /// The theme's green.
    Green,
}

impl InkColor {
    /// The four inks, in the order a palette shows them.
    pub const ALL: [InkColor; 4] = [InkColor::Graphite, InkColor::Accent, InkColor::Red, InkColor::Green];

    /// The word the file and the tools use.
    pub fn as_str(self) -> &'static str {
        match self {
            InkColor::Graphite => "graphite",
            InkColor::Accent => "accent",
            InkColor::Red => "red",
            InkColor::Green => "green",
        }
    }

    /// [`Self::as_str`] read back; anything else is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "graphite" | "ink" => Some(InkColor::Graphite),
            "accent" => Some(InkColor::Accent),
            "red" => Some(InkColor::Red),
            "green" => Some(InkColor::Green),
            _ => None,
        }
    }
}

/// One pen stroke, in **page fractions**, so ink scales with the zoom (§13.1).
///
/// A point is `[x, y, pressure]`: the position as a fraction of the page box (`0.0..=1.0`, x right,
/// y down, top-left origin) and the pen's pressure there (`0.0..=1.0`; a mouse is `1.0`). `width` is
/// a fraction of the page's width, so a line drawn thin stays thin at every zoom.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    /// The points the pen passed through, in order.
    #[serde(default)]
    pub points: Vec<[f32; 3]>,
    /// The nib's width, as a fraction of the page's width.
    #[serde(default)]
    pub width: f32,
    /// Which ink.
    #[serde(default)]
    pub color: InkColor,
}

impl Stroke {
    /// A stroke of `width` in `color`, over `points`.
    pub fn new(points: impl IntoIterator<Item = [f32; 3]>, width: f32, color: InkColor) -> Self {
        Self { points: points.into_iter().collect(), width, color }
    }

    /// The stroke's box, as page fractions: `[x0, y0, x1, y1]`.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let first = self.points.first()?;
        let mut bounds = [first[0], first[1], first[0], first[1]];
        for point in &self.points {
            bounds[0] = bounds[0].min(point[0]);
            bounds[1] = bounds[1].min(point[1]);
            bounds[2] = bounds[2].max(point[0]);
            bounds[3] = bounds[3].max(point[1]);
        }
        Some(bounds)
    }
}

/// One annotation: a place in a source, the text there, and what was said about it.
///
/// Every field past `author` is optional in the file, so a record written by an older or simpler
/// writer still reads back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    /// Stable id, `an_` and 12 hex.
    pub id: String,
    /// The knowledge base's source id, or its path under `sources/`.
    pub source: String,
    /// The place, as its `larry-src:` link (`SourceTarget::to_link`).
    pub target: String,
    /// A 1-based PDF page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// The marked boxes on that page, in PDF points: `[x0, y0, x1, y1]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rects: Vec<[f32; 4]>,
    /// Ink drawn on the page, in page fractions (`kind: ink`). Empty for every other kind.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<Stroke>,
    /// The heading a Markdown source's quote sits under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// The Markdown line range the quote covers, 1-based and inclusive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<[u32; 2]>,
    /// The selected text, at most [`QUOTE_LIMIT`] characters.
    pub quote: String,
    /// Up to [`CONTEXT_LIMIT`] characters before the quote, to re-anchor it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Up to [`CONTEXT_LIMIT`] characters after the quote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
    /// Highlight, note or question.
    pub kind: AnnotationKind,
    /// The learner's note, or the tutor's words on a point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Who wrote it.
    pub author: Author,
    /// The session it was made in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The subskill it was made about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subskill: Option<String>,
    /// When it was recorded, RFC 3339.
    #[serde(default = "date::now_rfc3339")]
    pub created: String,
}

/// `a`, but no longer than `limit` characters, trimmed at both ends.
fn clip(text: &str, limit: usize) -> String {
    text.trim().chars().take(limit).collect::<String>()
}

impl Annotation {
    /// A learner annotation at `target`, stamped now, with a fresh id.
    ///
    /// `target`'s page becomes the record's `page`, so the two can never disagree: the link is what
    /// the viewer opens and what the tutor cites.
    pub fn new(kind: AnnotationKind, author: Author, source: impl Into<String>, target: &SourceTarget) -> Self {
        let source = source.into();
        let created = date::now_rfc3339();
        let id = new_id(&format!("{source}|{}|{created}|{}", target.to_link(), salt()));
        Self {
            id,
            source,
            target: target.to_link(),
            page: target.page,
            rects: Vec::new(),
            strokes: Vec::new(),
            heading: None,
            lines: None,
            quote: String::new(),
            prefix: None,
            suffix: None,
            kind,
            note: None,
            author,
            session: None,
            subskill: None,
            created,
        }
    }

    /// The quote, clipped to [`QUOTE_LIMIT`].
    pub fn with_quote(mut self, quote: impl AsRef<str>) -> Self {
        self.quote = clip(quote.as_ref(), QUOTE_LIMIT);
        self
    }

    /// The marked boxes, in PDF points.
    pub fn with_rects(mut self, rects: impl IntoIterator<Item = [f32; 4]>) -> Self {
        self.rects = rects.into_iter().collect();
        self
    }

    /// Ink drawn on the page: one annotation per stroke group (§13.1).
    pub fn with_strokes(mut self, strokes: impl IntoIterator<Item = Stroke>) -> Self {
        self.strokes = strokes.into_iter().collect();
        self
    }

    /// Whether it is ink: a drawing has no quote and no words of its own.
    pub fn is_ink(&self) -> bool {
        self.kind == AnnotationKind::Ink
    }

    /// How many strokes the drawing has.
    pub fn stroke_count(&self) -> usize {
        self.strokes.len()
    }

    /// The drawing's box, as page fractions, padded by `pad` on every side (clipped to the page):
    /// what Ask Larry crops and what the Notes list shows instead of a quote.
    pub fn ink_bounds(&self, pad: f32) -> Option<[f32; 4]> {
        let mut bounds: Option<[f32; 4]> = None;
        for stroke in &self.strokes {
            let Some(box_) = stroke.bounds() else { continue };
            bounds = Some(match bounds {
                None => box_,
                Some(held) => [
                    held[0].min(box_[0]),
                    held[1].min(box_[1]),
                    held[2].max(box_[2]),
                    held[3].max(box_[3]),
                ],
            });
        }
        let bounds = bounds?;
        // A line has no width of its own: give it a band so the crop is not a hairline.
        let (wide, tall) = ((bounds[2] - bounds[0]).max(0.01), (bounds[3] - bounds[1]).max(0.01));
        let pad = pad.max(0.0);
        Some([
            (bounds[0] - wide * pad).clamp(0.0, 1.0),
            (bounds[1] - tall * pad).clamp(0.0, 1.0),
            (bounds[2] + wide * pad).clamp(0.0, 1.0),
            (bounds[3] + tall * pad).clamp(0.0, 1.0),
        ])
    }

    /// A Markdown source's heading and 1-based, inclusive line range, in place of boxes.
    pub fn with_lines(mut self, heading: impl Into<String>, lines: [u32; 2]) -> Self {
        self.heading = Some(heading.into());
        self.lines = Some([lines[0].min(lines[1]).max(1), lines[0].max(lines[1])]);
        self
    }

    /// The words around the quote, clipped to [`CONTEXT_LIMIT`] each.
    pub fn with_context(mut self, prefix: impl AsRef<str>, suffix: impl AsRef<str>) -> Self {
        self.prefix = Some(clip(prefix.as_ref(), CONTEXT_LIMIT)).filter(|text| !text.is_empty());
        self.suffix = Some(clip(suffix.as_ref(), CONTEXT_LIMIT)).filter(|text| !text.is_empty());
        self
    }

    /// The learner's note, or the tutor's words on a point.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into()).filter(|text| !text.trim().is_empty());
        self
    }

    /// The session it was made in.
    pub fn with_session(mut self, session: impl Into<String>) -> Self {
        self.session = Some(session.into()).filter(|text| !text.is_empty());
        self
    }

    /// The subskill it was made about.
    pub fn with_subskill(mut self, subskill: impl Into<String>) -> Self {
        self.subskill = Some(subskill.into()).filter(|text| !text.is_empty());
        self
    }

    /// A pinned id, for a fixture or a caller that names its own.
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    /// The place it points at, read back from [`Self::target`].
    pub fn place(&self) -> SourceTarget {
        SourceTarget::parse(&self.target).unwrap_or_else(|| SourceTarget::source(self.source.clone()))
    }

    /// Whether it is on `page`.
    pub fn on_page(&self, page: u32) -> bool {
        self.page == Some(page)
    }

    /// `"/sources/book.pdf#page=278"`, as the tutor reads it.
    pub fn locator(&self) -> String {
        match (self.heading.as_deref(), self.page) {
            (Some(heading), _) => format!("{} §{heading}", self.source),
            (None, Some(page)) => format!("{} p. {page}", self.source),
            (None, None) => self.source.clone(),
        }
    }
}

/// A fresh id: `an_` and 12 hex of a hash of `seed`.
///
/// Ids are opaque, so the hash is only a cheap way to make one that is unlikely to repeat; the salt
/// in [`Annotation::new`]'s seed keeps two identical annotations in the same second apart.
pub fn new_id(seed: &str) -> String {
    let hash = seed.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("an_{:012x}", hash & 0x0000_ffff_ffff_ffff)
}

/// A per-process counter: the part of an id that keeps two identical records distinct.
fn salt() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

/// A line of the file: an annotation, or a delete of one.
///
/// Written as one object either way, so the file stays one record per line and a `.jsonl` reader
/// that knows nothing of deletes still sees the whole history.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
enum Record<'a> {
    Annotation(&'a Annotation),
    Delete(Delete),
}

/// `{"id":"an_…","deleted":true}`: the delete of an earlier record (§19).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delete {
    /// The annotation it removes.
    pub id: String,
    /// Always true; the field is what marks the line as a delete.
    #[serde(default)]
    pub deleted: bool,
}

/// Every annotation in a subject's `sources/`, folded from the file's lines.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Annotations {
    /// The current set, oldest record first (a later record for the same id replaces it in place).
    pub items: Vec<Annotation>,
    /// Lines skipped because they were neither a record nor a delete.
    pub skipped: usize,
}

impl Annotations {
    /// Read `<sources>/annotations.jsonl`; a missing file is an empty set.
    pub fn read(sources: &Path) -> Result<Self> {
        read_file(&path(sources))
    }

    /// The set is empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// How many annotations the set holds.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// One annotation by id.
    pub fn get(&self, id: &str) -> Option<&Annotation> {
        self.items.iter().find(|item| item.id == id)
    }

    /// Everything on `source`, oldest first.
    pub fn for_source(&self, source: &str) -> Vec<&Annotation> {
        let wanted = source_key(source);
        self.items.iter().filter(|item| source_key(&item.source) == wanted).collect()
    }

    /// Everything on `source`, newest first: the order the side pane's Notes list shows.
    pub fn newest_first(&self, source: &str) -> Vec<&Annotation> {
        let mut items = self.for_source(source);
        items.reverse();
        items
    }

    /// Everything on `source` within `from..=to` (1-based pages, either way round).
    pub fn pages(&self, source: &str, from: u32, to: u32) -> Vec<&Annotation> {
        let (first, last) = (from.min(to), from.max(to));
        self.for_source(source)
            .into_iter()
            .filter(|item| item.page.is_some_and(|page| (first..=last).contains(&page)))
            .collect()
    }

    /// Every drawing on `source`'s `page`: the eraser's candidates and the ink layer's.
    pub fn ink_on(&self, source: &str, page: u32) -> Vec<&Annotation> {
        self.pages(source, page, page).into_iter().filter(|item| item.is_ink()).collect()
    }

    /// Everything marked about `subskill`, across sources.
    pub fn for_subskill(&self, subskill: &str) -> Vec<&Annotation> {
        self.items.iter().filter(|item| item.subskill.as_deref() == Some(subskill)).collect()
    }

    /// Everything the tutor pointed at, on `source`.
    pub fn points(&self, source: &str) -> Vec<&Annotation> {
        self.for_source(source).into_iter().filter(|item| item.author == Author::Tutor).collect()
    }
}

/// The file's path for a subject's `sources/` directory.
pub fn path(sources: &Path) -> PathBuf {
    sources.join(FILE)
}

/// Fold a file's lines to the current set: a record with a known id replaces it, a delete removes
/// it, and a line that will not parse is counted instead of hiding the rest.
fn read_file(file: &Path) -> Result<Annotations> {
    let Some(text) = paths::read_to_string_opt(file)? else {
        return Ok(Annotations::default());
    };
    let mut folded: BTreeMap<String, Annotation> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut skipped = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            skipped += 1;
            continue;
        };
        if value.get("deleted").and_then(serde_json::Value::as_bool) == Some(true) {
            match value.get("id").and_then(serde_json::Value::as_str) {
                Some(id) => {
                    folded.remove(id);
                    order.retain(|kept| kept != id);
                }
                None => skipped += 1,
            }
            continue;
        }
        match serde_json::from_value::<Annotation>(value) {
            Ok(annotation) if !annotation.id.is_empty() => {
                let id = annotation.id.clone();
                // A newer record for a known id keeps the spot its first record took.
                if folded.insert(id.clone(), annotation).is_none() {
                    order.push(id);
                }
            }
            Ok(_) | Err(_) => skipped += 1,
        }
    }
    let mut items = Vec::with_capacity(folded.len());
    for id in &order {
        if let Some(annotation) = folded.get(id) {
            items.push(annotation.clone());
        }
    }
    Ok(Annotations { items, skipped })
}

/// Append one annotation, creating the file when missing. An edit is the same call with the same id.
pub fn append(sources: &Path, annotation: &Annotation) -> Result<()> {
    if annotation.id.is_empty() {
        return Err(Error::Invalid("an annotation needs an id".to_owned()));
    }
    if annotation.source.trim().is_empty() {
        return Err(Error::Invalid(format!("annotation `{}` names no source", annotation.id)));
    }
    paths::append_json_line(&path(sources), &Record::Annotation(annotation))
}

/// Append a delete: `{"id":…,"deleted":true}`. Deleting something already gone is not an error.
pub fn delete(sources: &Path, id: &str) -> Result<()> {
    if id.trim().is_empty() {
        return Err(Error::Invalid("a delete needs the annotation's id".to_owned()));
    }
    paths::append_json_line(&path(sources), &Record::Delete(Delete { id: id.to_owned(), deleted: true }))
}

/// What a source id is compared on: its path under `sources/` with a leading `sources/` taken off,
/// so a link written either way finds the same records.
fn source_key(source: &str) -> String {
    let source = source.trim().trim_start_matches('/');
    source.strip_prefix("sources/").unwrap_or(source).to_owned()
}
