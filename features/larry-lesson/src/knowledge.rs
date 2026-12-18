//! The subject's knowledge base, as the panel reads it: plain data the host fills in.
//!
//! `larry-kb` is native-only (SQLite, a PDF engine, a static embedding model), so the panel never opens
//! an index: the host opens it read-only, off the frame thread, caches the read by the subject's
//! fingerprint, and hands it over in [`KnowledgeBase`]. These types mirror
//! `larry_kb::{SourceMeta, AnchorTarget, Anchor, Section}` field for field, so the host's mapping
//! is one line a field and this crate stays free of the index.
//!
//! Two readers use it: the Curriculum tab, for the anchors under a unit or subskill
//! ([`KnowledgeBase::references`]), and the Sources tab, for the catalog of indexed files and
//! their outlines ([`KnowledgeBase::outline`]).

use larry_library::SourceTarget;

/// What a curriculum target is: the curriculum map's unit, or a skill-map subskill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorKind {
    /// A row of `curriculum-map.md`, keyed by the slug of its `Unit` cell.
    Unit,
    /// A row of `skill-map.json`, keyed by its `id`.
    Subskill,
}

impl AnchorKind {
    /// The spelling `larry-kb` stores (`AnchorTarget::kind`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unit => "unit",
            Self::Subskill => "subskill",
        }
    }
}

/// Whether an anchor is a proposal or the indexer's judgement (`larry_kb::AnchorStatus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorState {
    /// Proposed by embeddings or the book's own numbering; not yet checked.
    Proposed,
    /// The indexer opened the locator and agreed.
    Confirmed,
    /// The indexer disagreed: the panel leaves it out.
    Rejected,
    /// The index changed under the anchor.
    Stale,
}

impl AnchorState {
    /// The state for a stored spelling, or `None` for one this build does not know.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "proposed" => Some(Self::Proposed),
            "confirmed" => Some(Self::Confirmed),
            "rejected" => Some(Self::Rejected),
            "stale" => Some(Self::Stale),
            _ => None,
        }
    }

    /// Whether the panel shows it: a rejection says where *not* to point.
    pub fn shown(self) -> bool {
        !matches!(self, Self::Rejected)
    }
}

/// One indexed file (`larry_kb::SourceMeta`), minus what the panel never draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KbSource {
    /// The stable id every `larry-src:` link names.
    pub id: String,
    /// The book's own title, else the file stem.
    pub title: String,
    /// The short title citations use (`Lay §3.6`).
    pub short: String,
    /// `pdf`, `markdown`, `text`, `html`, `epub` (`SourceKind::as_str`).
    pub kind: String,
    /// Path relative to `<subject>/sources/`.
    pub path: String,
    /// Pages the index found (1 for Markdown and text).
    pub pages: u32,
    /// The file's size when it was indexed, in bytes: a file of another size has changed since,
    /// and the indexer reads it again (`crate::indexing`).
    pub bytes: u64,
}

/// One place in a source (`larry_kb::Anchor`, minus the score and the quote).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KbAnchor {
    /// The knowledge-base chunk the viewer opens first.
    pub chunk: String,
    /// The source the chunk belongs to (`Locator::source`).
    pub source: String,
    /// A section number (`3.6`), when the index recovered one.
    pub section: Option<String>,
    /// A 1-based page to open on.
    pub page: Option<u32>,
    /// Proposal or judgement.
    pub state: AnchorState,
}

/// Everything anchored to one curriculum target (`larry_kb::AnchorTarget`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KbAnchorTarget {
    /// Unit or subskill.
    pub kind: AnchorKind,
    /// The id from `curriculum-map.md` or `skill-map.json`.
    pub id: String,
    /// Its anchors, confirmed first.
    pub anchors: Vec<KbAnchor>,
}

/// One outline entry (`larry_kb::Section`, flattened).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineRow {
    /// 1 for a chapter, 2 for a numbered section, 3 for a subsection.
    pub level: u8,
    /// `3.6`, or empty for an unnumbered heading.
    pub number: String,
    /// The heading text, without Markdown marks.
    pub title: String,
    /// 1-based page the heading starts on.
    pub page: u32,
}

/// One source's outline (`larry_kb::OutlineEntry` resolved to sections).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KbOutline {
    /// The source id.
    pub source: String,
    /// Entries in reading order, levels nesting inward.
    pub entries: Vec<OutlineRow>,
}

/// An outline entry and everything under it, ready to draw as a tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineNode {
    /// The heading's number (`3.6`), or empty.
    pub number: String,
    /// The heading text.
    pub title: String,
    /// 1-based page it starts on.
    pub page: u32,
    /// Its children, in reading order.
    pub children: Vec<OutlineNode>,
}

impl OutlineNode {
    /// `3.6 The Chain Rule`, or the title alone when the heading is unnumbered.
    pub fn label(&self) -> String {
        if self.number.is_empty() {
            self.title.clone()
        } else {
            format!("{} {}", self.number, self.title)
        }
    }
}

/// Whether an index's section name reads as a heading a learner would recognise. A book's running
/// header (`32 1. Basic Notions`, its page number then its chapter), a sentence the indexer caught
/// mid-line (`consider the…`) and the front matter are left off the chip, which then names the page.
fn heading_like(section: &str) -> bool {
    let section = section.trim();
    let Some(first) = section.chars().next() else { return false };
    if !(first.is_uppercase() || first.is_ascii_digit()) {
        return false;
    }
    if ["contents", "preface", "index"].contains(&section.to_lowercase().as_str()) {
        return false;
    }
    let mut words = section.split_whitespace();
    let running_header = matches!(
        (words.next(), words.next()),
        (Some(page), Some(next))
            if page.chars().all(|ch| ch.is_ascii_digit()) && next.starts_with(|ch: char| ch.is_ascii_digit())
    );
    !running_header
}

/// A place in a source the learner can open: the quiet chip's words, and its `larry-src:` target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    /// `Short title §3.6 · p. 278`, as the chip reads.
    pub label: String,
    /// What a press opens.
    pub target: SourceTarget,
}

impl Reference {
    /// A reference to `target`, labelled with what the reader sees.
    pub fn new(label: impl Into<String>, target: SourceTarget) -> Self {
        Self {
            label: label.into(),
            target,
        }
    }

    /// The chip for `short` at `section`, `page`, in the label's own order: `Short §3.6 · p. 278`.
    pub fn at(short: &str, section: Option<&str>, page: Option<u32>, target: SourceTarget) -> Self {
        let mut label = short.to_owned();
        if let Some(section) = section.filter(|section| heading_like(section)) {
            label.push_str(&format!(" §{}", section.trim()));
        }
        if let Some(page) = page {
            label.push_str(&format!(" · p. {page}"));
        }
        Self::new(label, target)
    }

    /// The chip for a course-method `source` (`math221-syllabus.md §2.3`), resolved against the
    /// index so the label reads with the short title the citations use.
    pub fn from_method(text: &str, kb: Option<&KnowledgeBase>) -> Option<Self> {
        let text = text.trim();
        let mut parts = text.splitn(2, char::is_whitespace);
        let file = parts.next()?.trim();
        if file.is_empty() {
            return None;
        }
        let rest = parts.next().unwrap_or_default();
        let section = rest
            .split_once('§')
            .map(|(_, after)| after.split_whitespace().next().unwrap_or_default())
            .map(|number| number.trim_end_matches([',', '.', ';']).to_owned())
            .filter(|number| !number.is_empty());
        let page = rest
            .split_once("p.")
            .and_then(|(_, after)| after.split_whitespace().next())
            .and_then(|page| page.trim_end_matches([',', '.', ';']).parse().ok());
        let target = SourceTarget {
            source: kb.map_or_else(|| file.to_owned(), |kb| kb.id_for_path(file)),
            chunk: None,
            page,
            section: section.clone(),
        };
        let short = kb.map_or_else(|| file.to_owned(), |kb| kb.short_title(&target.source));
        Some(Self::at(&short, section.as_deref(), page, target))
    }

    /// What a press on the chip opens.
    pub fn is_empty(&self) -> bool {
        self.target.source.is_empty()
    }
}

/// The index as the panel needs it: what is in it, how it is filed, and what it points at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeBase {
    /// Every indexed source.
    pub sources: Vec<KbSource>,
    /// The outlines, per source.
    pub outlines: Vec<KbOutline>,
    /// The anchors, per curriculum target.
    pub anchors: Vec<KbAnchorTarget>,
}

impl KnowledgeBase {
    /// The index of a subject with nothing in it.
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    /// One source, by id.
    pub fn source(&self, id: &str) -> Option<&KbSource> {
        self.sources.iter().find(|source| source.id == id)
    }

    /// The source whose file is at `path`, relative to `sources/`.
    pub fn source_at(&self, path: &str) -> Option<&KbSource> {
        self.sources.iter().find(|source| source.path == path)
    }

    /// The id of the source at `path`, else the path: a `larry-src:` link's source names the id
    /// when the index has seen the file, and the path when it has not (`crates/larry-library/src/
    /// source_link.rs`).
    pub fn id_for_path(&self, path: &str) -> String {
        self.source_at(path)
            .map_or_else(|| path.to_owned(), |source| source.id.clone())
    }

    /// The short title for a link's source: the citation's when indexed, else the file's name.
    pub fn short_title(&self, source: &str) -> String {
        self.source(source).map_or_else(
            || {
                std::path::Path::new(source)
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| source.to_owned())
            },
            |source| source.short.clone(),
        )
    }

    /// One source's outline, flat.
    pub fn outline(&self, source: &str) -> &[OutlineRow] {
        self.outlines
            .iter()
            .find(|outline| outline.source == source)
            .map_or(&[], |outline| outline.entries.as_slice())
    }

    /// One source's outline as a tree, so the Sources tab can nest what the index nested.
    pub fn outline_tree(&self, source: &str) -> Vec<OutlineNode> {
        tree(self.outline(source))
    }
}

/// Flat outline rows as a tree, one level deeper per heading level. Rows whose level jumps (a
/// book that skips from a chapter to a subsection) hang under the nearest heading above them.
pub fn tree(rows: &[OutlineRow]) -> Vec<OutlineNode> {
    let mut roots: Vec<OutlineNode> = Vec::new();
    let mut stack: Vec<(u8, OutlineNode)> = Vec::new();
    for row in rows {
        let node = OutlineNode {
            number: row.number.clone(),
            title: row.title.clone(),
            page: row.page,
            children: Vec::new(),
        };
        while stack.last().is_some_and(|(level, _)| *level >= row.level) {
            if let Some((_, done)) = stack.pop() {
                push_node(&mut roots, &mut stack, done);
            }
        }
        stack.push((row.level, node));
    }
    while let Some((_, done)) = stack.pop() {
        push_node(&mut roots, &mut stack, done);
    }
    roots
}

impl KnowledgeBase {
    /// The anchors of one target, in the order the index wrote them (confirmed first).
    fn anchors_of(&self, kind: AnchorKind, id: &str) -> &[KbAnchor] {
        self.anchors
            .iter()
            .find(|target| target.kind == kind && target.id == id)
            .map_or(&[], |target| target.anchors.as_slice())
    }

    /// A unit's or subskill's references, as chips: every anchor the index still stands behind.
    pub fn references(&self, kind: AnchorKind, id: &str) -> Vec<Reference> {
        self.anchors_of(kind, id)
            .iter()
            .filter(|anchor| anchor.state.shown())
            .map(|anchor| {
                let short = self.short_title(&anchor.source);
                let target = SourceTarget {
                    source: anchor.source.clone(),
                    chunk: Some(anchor.chunk.clone()),
                    page: anchor.page,
                    section: anchor.section.clone(),
                };
                Reference::at(&short, anchor.section.as_deref(), anchor.page, target)
            })
            .collect()
    }
}

/// Put a finished subtree where it belongs: under the entry still open above it, or at the root.
fn push_node(roots: &mut Vec<OutlineNode>, stack: &mut [(u8, OutlineNode)], done: OutlineNode) {
    match stack.last_mut() {
        Some((_, parent)) => parent.children.push(done),
        None => roots.push(done),
    }
}
