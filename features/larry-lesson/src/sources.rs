//! Everything the learner gave the course, read once: the catalog's rows, every file in the
//! subject's `sources/`, the syllabus when it lives outside them, and the index's own account of
//! each one (`docs/larry/LIBRARY_FORMAT.md` §13, `crates/larry-mcp/src/source.rs`).
//!
//! [`load`] is plain Rust over a directory, so the app calls it off the frame thread. The index's
//! half arrives as the host's [`KnowledgeBase`]: a file is **indexed** when the index knows its
//! path, and its page count and outline come from there. Nothing here opens a SQLite file.

use std::path::Path;

use larry_library::Subject;

use crate::knowledge::{self, KnowledgeBase, OutlineNode, OutlineRow};

/// What a file is, for its glyph and its kind word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// A PDF textbook, deck or handout.
    Pdf,
    /// An EPUB.
    Epub,
    /// Markdown, the format most course notes arrive in.
    Markdown,
    /// Plain text.
    Text,
    /// A saved page.
    Html,
    /// Anything else the folder holds (slides, images, spreadsheets).
    Other,
}

impl FileKind {
    /// The kind for a file name, by extension.
    pub fn of(name: &str) -> Self {
        match extension(name).as_str() {
            "pdf" => Self::Pdf,
            "epub" => Self::Epub,
            "md" | "markdown" => Self::Markdown,
            "txt" => Self::Text,
            "html" | "htm" => Self::Html,
            _ => Self::Other,
        }
    }

    /// The kind's word: `PDF`, `Markdown`, `Text`, `Web page`, `EPUB`, or the extension itself.
    pub fn label(self, name: &str) -> String {
        match self {
            Self::Pdf => "PDF".to_owned(),
            Self::Epub => "EPUB".to_owned(),
            Self::Markdown => "Markdown".to_owned(),
            Self::Text => "Text".to_owned(),
            Self::Html => "Web page".to_owned(),
            Self::Other => extension(name).to_uppercase(),
        }
    }
}

/// A file name's extension, lowercased.
fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// One material: a file the learner provided, and what the index made of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceEntry {
    /// The index's source id, or (for a file it has not seen) the path a link names.
    pub id: String,
    /// The learner-facing title: the book's own, or the file name without its extension.
    pub title: String,
    /// Path relative to `<subject>/sources/`, which is what a `larry-src:` link carries.
    pub path: String,
    /// What kind of file it is.
    pub kind: FileKind,
    /// Pages the index counted, when it is indexed.
    pub pages: Option<u32>,
    /// The index has read it.
    pub indexed: bool,
    /// Its outline, as a tree, when the index recovered one.
    pub outline: Vec<OutlineNode>,
}

impl SourceEntry {
    /// `PDF · 874 pages`, `Markdown`, `PDF · not indexed`: the one weak line under the title.
    pub fn detail(&self) -> String {
        let word = self.kind.label(&self.path);
        match self.pages {
            Some(1) if self.indexed => format!("{word} · 1 page"),
            Some(pages) if self.indexed => format!("{word} · {pages} pages"),
            _ if self.indexed => word,
            // Only a PDF is ever indexed; a text source is read as it is, so it has nothing missing.
            _ if !matches!(self.kind, FileKind::Pdf) => word,
            _ => format!("{word} · not indexed"),
        }
    }

    /// The file itself, at its start.
    pub fn target(&self) -> larry_library::SourceTarget {
        larry_library::SourceTarget::source(self.id.clone())
    }

    /// A heading of it, opened at that page.
    pub fn target_at(&self, node: &OutlineNode) -> larry_library::SourceTarget {
        larry_library::SourceTarget {
            source: self.id.clone(),
            chunk: None,
            page: Some(node.page),
            section: (!node.number.is_empty()).then(|| node.number.clone()),
        }
    }
}

/// Everything the Sources tab draws, in one read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourcesData {
    /// The materials, indexed ones and the rest, in title order.
    pub entries: Vec<SourceEntry>,
    /// `catalog.md` verbatim: the rows the learner wrote, rendered as they wrote them.
    pub catalog: String,
    /// The syllabus, when it is not one of `entries`.
    pub syllabus: Option<SourceEntry>,
}

impl SourcesData {
    /// Nothing provided yet.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.syllabus.is_none() && self.catalog.trim().is_empty()
    }

    /// How many of the materials the index has read.
    pub fn indexed(&self) -> usize {
        self.entries.iter().filter(|entry| entry.indexed).count()
            + usize::from(self.syllabus.as_ref().is_some_and(|entry| entry.indexed))
    }

    /// Every material, the syllabus first.
    pub fn all(&self) -> impl Iterator<Item = &SourceEntry> {
        self.syllabus.iter().chain(self.entries.iter())
    }
}

/// The files a subject's `sources/` folder may not list as materials: the catalog, the locator
/// index, the index's anchors and the reader's annotations are Larry's own furniture, not sources.
const FURNITURE: [&str; 4] = ["catalog.md", "index.md", "anchors.json", "annotations.jsonl"];

/// Read a subject's materials. Missing folders read as empty, so a half-built subject still shows.
pub fn load(subject_dir: &Path, kb: Option<&KnowledgeBase>) -> SourcesData {
    let sources = subject_dir.join("sources");
    let (catalog, index) = Subject::open(subject_dir)
        .ok()
        .and_then(|subject| subject.sources().ok())
        .map_or((String::new(), String::new()), |sources| {
            (sources.catalog, sources.index)
        });
    let mut entries = files(&sources, kb);
    // A file the host's index has no outline for still has the one the indexer wrote into
    // `sources/index.md` (`larry_kb::layout::write_index`): the same section tree, in the open.
    let outlines = index_outlines(&index);
    for entry in &mut entries {
        if entry.outline.is_empty()
            && let Some(rows) = outlines
                .iter()
                .find(|(title, _)| title.eq_ignore_ascii_case(&entry.title))
                .map(|(_, rows)| rows)
        {
            entry.outline = knowledge::tree(rows);
        }
    }
    entries.sort_by_key(|entry| entry.title.to_lowercase());
    let syllabus = syllabus(subject_dir, kb, &entries);
    SourcesData {
        entries,
        catalog,
        syllabus,
    }
}

/// The section tree `sources/index.md` records, per source title (`larry_kb::layout::write_index`):
/// a `## Title` heading, then one `- §3.6 Title — p. 278` line an indent step per level.
fn index_outlines(index: &str) -> Vec<(String, Vec<OutlineRow>)> {
    let mut out: Vec<(String, Vec<OutlineRow>)> = Vec::new();
    for line in index.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            out.push((title.trim().to_owned(), Vec::new()));
            continue;
        }
        let Some((_, rows)) = out.last_mut() else {
            continue;
        };
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix('-') else {
            continue;
        };
        let indent = rest.len() - rest.trim_start().len();
        let Some(text) = rest.trim_start().strip_prefix('§') else {
            continue;
        };
        let (number, after) = text.split_once(' ').unwrap_or((text, ""));
        let (title, page) = after
            .rsplit_once(" — p. ")
            .or_else(|| after.rsplit_once("p. "))
            .unwrap_or((after, ""));
        rows.push(OutlineRow {
            level: (indent / 2).min(5) as u8 + 1,
            number: number.trim_matches(['—', ' ']).to_owned(),
            title: title.trim().to_owned(),
            page: page.trim().parse().unwrap_or_default(),
        });
    }
    out
}

/// Every file in `sources/`, with what the index knows about it.
fn files(sources: &Path, kb: Option<&KnowledgeBase>) -> Vec<SourceEntry> {
    let Ok(entries) = std::fs::read_dir(sources) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| !name.starts_with('.') && !FURNITURE.contains(&name.as_str()))
        .map(|name| entry_for(&name, kb))
        .collect()
}

/// A file of `sources/`, matched to its index entry by its path.
fn entry_for(name: &str, kb: Option<&KnowledgeBase>) -> SourceEntry {
    let known = kb.and_then(|kb| kb.source_at(name));
    SourceEntry {
        id: known.map_or_else(|| name.to_owned(), |source| source.id.clone()),
        title: known.map_or_else(
            || {
                Path::new(name)
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| name.to_owned())
            },
            |source| source.title.clone(),
        ),
        path: name.to_owned(),
        kind: FileKind::of(name),
        pages: known.map(|source| source.pages),
        indexed: known.is_some(),
        outline: kb
            .map(|kb| kb.outline_tree(known.map_or(name, |source| source.id.as_str())))
            .unwrap_or_default(),
    }
}

/// The syllabus, when `subject.json`'s `course` names one that `sources/` does not already list.
fn syllabus(subject_dir: &Path, kb: Option<&KnowledgeBase>, listed: &[SourceEntry]) -> Option<SourceEntry> {
    let course = Subject::open(subject_dir).ok()?.course()?.clone();
    let path = course.syllabus_path(subject_dir)?;
    let name = path
        .strip_prefix(subject_dir.join("sources"))
        .map(|rest| rest.to_string_lossy().replace('\\', "/"))
        .or_else(|_| {
            path.strip_prefix(subject_dir)
                .map(|rest| format!("sources/{}", rest.to_string_lossy().replace('\\', "/")))
        })
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"));
    if listed.iter().any(|entry| entry.path == name) {
        return None;
    }
    Some(entry_for(&name, kb))
}
