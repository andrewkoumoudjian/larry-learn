//! The plain data the knowledge base passes around. No behaviour beyond small accessors.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// What kind of file a source is. PDF and the text kinds (Markdown, plain text, LaTeX, HTML) are
/// ingested; EPUB is carried as-is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// A PDF textbook, lecture deck or handout.
    Pdf,
    /// An EPUB (not implemented in the spike; the chunker and store take its pages as-is).
    Epub,
    /// A Markdown file.
    Markdown,
    /// Plain text.
    Text,
    /// A LaTeX source.
    Latex,
    /// An HTML page saved to disk.
    Html,
}

impl SourceKind {
    /// The kind for a path, by extension.
    pub fn of_path(path: &std::path::Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "pdf" => Some(Self::Pdf),
            "epub" => Some(Self::Epub),
            "md" | "markdown" => Some(Self::Markdown),
            "txt" => Some(Self::Text),
            "tex" | "latex" => Some(Self::Latex),
            "html" | "htm" => Some(Self::Html),
            _ => None,
        }
    }

    /// Whether the file is read as text rather than parsed as a PDF: one page, headings from the
    /// source's own Markdown, no math regions and no figure crops.
    pub fn is_text(self) -> bool {
        matches!(self, Self::Markdown | Self::Text | Self::Latex | Self::Html)
    }

    /// The stored spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Epub => "epub",
            Self::Markdown => "markdown",
            Self::Text => "text",
            Self::Latex => "latex",
            Self::Html => "html",
        }
    }
}

/// One row of `sources`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceMeta {
    /// Stable short id: the file stem, slugified (`calculus-vol1`).
    pub id: String,
    /// The book's own title when the file carries one, else the file stem.
    pub title: String,
    /// Short title for citations (`Calculus Vol 1`).
    pub short: String,
    /// File kind.
    pub kind: SourceKind,
    /// Path relative to `<subject>/sources/`.
    pub path: PathBuf,
    /// BLAKE3 of the file, for incremental re-index.
    pub sha256: String,
    /// File size in bytes.
    pub bytes: u64,
    /// Page count (1 for Markdown and text files).
    pub pages: u32,
    /// Licence, when known (`CC BY 4.0`, `unknown`).
    pub license: String,
    /// RFC 3339 time of the last successful index.
    pub indexed_at: String,
}

/// One page of extracted text, already Markdown.
#[derive(Debug, Clone, Default)]
pub struct PageText {
    /// 1-based PDF page.
    pub page: u32,
    /// Markdown for the page, formulas already replaced.
    pub markdown: String,
    /// The extractor's own verdict: this page's text is unreliable.
    pub needs_ocr: bool,
}

/// A PDF outline (bookmark) entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    /// 1 for top-level chapters.
    pub level: u32,
    /// The bookmark title as written.
    pub title: String,
    /// 1-based PDF page the bookmark points at, when it resolves.
    pub page: Option<u32>,
}

/// A section of the book, as recovered from headings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    /// Heading level (1 = chapter title, 2 = numbered section, 3 = subsection).
    pub level: u8,
    /// The heading text without Markdown marks.
    pub title: String,
    /// `3.6`, `3`, or empty for an unnumbered heading.
    pub number: String,
    /// 1-based PDF page the heading starts on.
    pub page: u32,
    /// Ancestor titles, outermost first, including this one.
    pub path: Vec<String>,
}

/// A figure with its caption.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Figure {
    /// `<source>-f<number>` or `<source>-p<page>-<n>`.
    pub id: String,
    /// Source id.
    pub source: String,
    /// 1-based PDF page.
    pub page: u32,
    /// The book's own number (`3.12`), when the caption carries one.
    pub number: Option<String>,
    /// Caption text with the number stripped from the front.
    pub caption: String,
    /// Crop path relative to `.index/`, once rendered.
    pub path: Option<PathBuf>,
    /// Crop box in PDF points, top-left origin: `[x1, y1, x2, y2]`.
    pub bbox: [f32; 4],
}

/// A textbook exercise, with the book's own answer when one can be recovered.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Exercise {
    /// `<source>-e<number>` (book numbering is per chapter, kept in `chapter`).
    pub id: String,
    /// Source id.
    pub source: String,
    /// Chapter the exercise belongs to (`3`).
    pub chapter: String,
    /// The book's exercise number (`389`).
    pub number: String,
    /// The statement, formulas as LaTeX.
    pub statement: String,
    /// The book's answer, when the answer key was recovered.
    pub answer: Option<String>,
    /// `book`, `book-image`, or `none`.
    pub answer_source: String,
    /// 1-based PDF page of the statement.
    pub page: u32,
    /// Section path the exercise sits in.
    pub section: Vec<String>,
}

/// Where a chunk sits in the book. Everything an agent needs to open the original.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Locator {
    /// Source id.
    pub source: String,
    /// Printed pages (folio), when the book's numbering was recovered.
    pub pages: Vec<u32>,
    /// 1-based PDF pages, always present.
    pub pdf_pages: Vec<u32>,
    /// Section path, outermost first (`["3", "3.6 The Chain Rule", "Deriving the Chain Rule"]`).
    pub section: Vec<String>,
}

impl Locator {
    /// The page to show a person: the printed folio, else the PDF page.
    pub fn display_page(&self) -> Option<u32> {
        self.pages.first().copied().or_else(|| self.pdf_pages.first().copied())
    }
}

/// A retrievable unit of the book.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chunk {
    /// `ch_` + 16 hex of BLAKE3 over source, locator and text.
    pub id: String,
    /// Source id.
    pub source: String,
    /// Position within the source.
    pub ordinal: u32,
    /// Where it came from.
    pub locator: Locator,
    /// `prose`, `example`, `exercise`, `formula`, or `table`.
    pub kind: String,
    /// The Markdown, with `$…$` / `$$…$$` for formulas.
    pub text: String,
    /// Estimated tokens (words × 1.3 plus formulas).
    pub tokens: u32,
}

impl Chunk {
    /// The citation a tutor shows: `Calculus Vol 1 §3.6, p. 278`.
    pub fn cite(&self, short: &str, folio: impl Fn(u32) -> u32) -> String {
        let section = self
            .locator
            .section
            .iter()
            .find(|s| is_numbered(s))
            .or_else(|| self.locator.section.last())
            .cloned()
            .unwrap_or_else(|| "n.p.".to_string());
        let first = section.split_whitespace().next().unwrap_or("");
        let label = if first.chars().all(|c| c.is_ascii_digit() || c == '.')
            && first.chars().any(|c| c.is_ascii_digit())
        {
            first.trim_end_matches('.').to_string()
        } else {
            section.clone()
        };
        let page = self
            .locator
            .pdf_pages
            .first()
            .map(|p| folio(*p))
            .unwrap_or_default();
        format!("{short} §{label}, p. {page}")
    }
}

/// A numbered section like `3.6 The Chain Rule`.
fn is_numbered(title: &str) -> bool {
    let first = title.split_whitespace().next().unwrap_or("");
    first.contains('.') && first.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// One retrieval hit.
#[derive(Debug, Clone)]
pub struct Hit {
    /// The chunk's id.
    pub chunk_id: String,
    /// Fused score (RRF; higher is better).
    pub score: f32,
    /// Where the chunk sits.
    pub locator: Locator,
    /// Ready-made citation.
    pub cite: String,
    /// First 240 characters of the chunk.
    pub preview: String,
}

/// How a citation should read.
#[derive(Debug, Clone)]
pub struct Cite {
    /// `Calculus Vol 1 §3.6, p. 278`.
    pub text: String,
    /// The source id.
    pub source: String,
    /// Printed pages.
    pub pages: Vec<u32>,
    /// PDF pages.
    pub pdf_pages: Vec<u32>,
}

/// What one ingest did.
#[derive(Debug, Clone, Default)]
pub struct IngestReport {
    /// Source id.
    pub source: String,
    /// `true` when the file's hash matched the index and nothing was redone.
    pub unchanged: bool,
    /// Vectors written for a source that was indexed earlier without the model, once it loaded.
    pub vectors_backfilled: u32,
    /// Pages extracted.
    pub pages: u32,
    /// Math regions replaced with LaTeX.
    pub formulas: u32,
    /// Math regions pdf-inspector's own gate refused.
    pub formulas_rejected: u32,
    /// Math regions whose LaTeX failed the span-quality gate.
    pub formulas_bad_latex: u32,
    /// Math regions whose run could not be found in the page Markdown.
    pub formulas_unmatched: u32,
    /// `$…$` and `$$…$$` spans in the chunks as stored: what a learner can be shown.
    pub formulas_in_chunks: u32,
    /// Of those, the spans [`crate::math::quality`] refuses. Must be 0.
    pub formulas_in_chunks_bad: u32,
    /// Why regions were refused, most common first: `(reason, count)`.
    pub math_reasons: Vec<(String, usize)>,
    /// Up to ten refused regions: `(reason, raw glyphs, latex)`.
    pub math_samples: Vec<(String, String, String)>,
    /// Figure captions found.
    pub figures: u32,
    /// Figure crops written.
    pub crops: u32,
    /// Exercises found.
    pub exercises: u32,
    /// Exercises with a book answer.
    pub answered: u32,
    /// Chunks written.
    pub chunks: u32,
    /// Milliseconds spent extracting text.
    pub ms_extract: u128,
    /// Milliseconds spent on math regions.
    pub ms_math: u128,
    /// Milliseconds spent embedding.
    pub ms_embed: u128,
    /// Milliseconds spent writing the store.
    pub ms_store: u128,
    /// Bytes of the store file after the write.
    pub db_bytes: u64,
    /// `folio - pdf_page` used for citations.
    pub folio_offset: i32,
    /// The margin-number vote behind it, best first.
    pub folio_votes: Vec<(i32, usize)>,
}

/// Whether an anchor is a proposal or the agent's confirmed judgement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorStatus {
    /// Proposed by embeddings or the book's own objective numbering; not yet checked.
    Proposed,
    /// The `source-indexer` agent opened the locator and agreed.
    Confirmed,
    /// The agent opened it and disagreed; suppressed on the next proposal.
    Rejected,
    /// The index changed under the anchor.
    Stale,
}

impl AnchorStatus {
    /// The stored spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Confirmed => "confirmed",
            Self::Rejected => "rejected",
            Self::Stale => "stale",
        }
    }

    /// Parse the stored spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "proposed" => Some(Self::Proposed),
            "confirmed" => Some(Self::Confirmed),
            "rejected" => Some(Self::Rejected),
            "stale" => Some(Self::Stale),
            _ => None,
        }
    }
}

/// One chunk attached to one curriculum target.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Anchor {
    /// The chunk.
    pub chunk: String,
    /// Where it sits, copied so `anchors.json` reads without the database.
    pub locator: Locator,
    /// Retrieval score that proposed it.
    pub score: f32,
    /// Proposal or judgement.
    pub status: AnchorStatus,
    /// `embed`, `book-objective`, or `source-indexer`.
    pub by: String,
    /// A short quote from the chunk that justifies the anchor.
    pub quote: String,
    /// Why the agent confirmed or rejected it.
    pub reason: String,
    /// RFC 3339 time of the last change.
    pub updated: String,
}

/// A curriculum unit or objective subskill with everything anchored to it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnchorTarget {
    /// `unit` or `subskill`.
    pub kind: String,
    /// The id from `curriculum-map.md` or `skill-map.json`.
    pub id: String,
    /// The human name.
    pub name: String,
    /// What the target needs evidence of, used as the proposal query.
    pub outcome: String,
    /// Anchors, confirmed first.
    pub anchors: Vec<Anchor>,
}
