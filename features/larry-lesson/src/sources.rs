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
    /// Path relative to `<subject>/sources/` (or to the subject, for a syllabus at its root), which
    /// is what a `larry-src:` link carries.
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

/// What a row says in place of its kind and page count while something is happening to the file:
/// a copy landing, the indexer reading it, or the one sentence after it gave up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowStage {
    /// A press is being answered: the picker is open, or the files are being copied in.
    Preparing,
    /// The indexer is on it, with how far through it is (`42%`); empty before the first phase, for
    /// a file waiting its turn in the pass, and for one another indexer holds (`learn_source_ingest`
    /// reports to nobody here, so there is no figure to show).
    Indexing(String),
    /// It could not be read, and this is the line the row shows in the danger ink.
    Failed(String),
}

impl RowStage {
    /// The row's words, and whether they are the danger ink: `(Indexing… 42%, false)`.
    pub fn words(&self) -> (String, bool) {
        match self {
            Self::Preparing => ("Adding…".to_owned(), false),
            Self::Indexing(how) if how.is_empty() => ("Indexing…".to_owned(), false),
            Self::Indexing(how) => (format!("Indexing… {how}"), false),
            Self::Failed(message) => (message.clone(), true),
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
        // The level is the indent of the bullet, which is the whitespace *before* its `-`: the
        // spaces after it are the writer's, not the nesting's (`larry_kb::layout::write_index`).
        let indent = line.len() - line.trim_start().len();
        let Some(rest) = line.trim_start().strip_prefix('-') else {
            continue;
        };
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

/// How deep a material may sit under `sources/`: a course folder's own shape (`unit/chapter/…`)
/// rather than an arbitrarily long tree, which is also what keeps the walk finite.
const MAX_DEPTH: u8 = 6;

/// Every file under `sources/`, recursively, with what the index knows about it.
///
/// A learner who drops a course folder in keeps its shape (`unit/notes.md`), so the walk keeps it
/// too: the paths are relative to `sources/` with `/` separators, which is what a `larry-src:` link
/// carries. Hidden entries (`.index`, `.DS_Store`) are Larry's or the desktop's, never materials.
fn files(sources: &Path, kb: Option<&KnowledgeBase>) -> Vec<SourceEntry> {
    let mut paths: Vec<String> = Vec::new();
    walk(sources, sources, 0, &mut paths);
    paths.sort_by_key(|path| path.to_lowercase());
    paths
        .into_iter()
        .filter(|path| !is_furniture(path))
        .map(|path| entry_for(&path, kb))
        .collect()
}

/// Every file under `dir`, relative to `sources`, hidden entries skipped.
fn walk(sources: &Path, dir: &Path, depth: u8, out: &mut Vec<String>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    for name in names {
        let path = dir.join(&name);
        if path.is_dir() {
            walk(sources, &path, depth + 1, out);
        } else if path.is_file()
            && let Ok(rest) = path.strip_prefix(sources)
        {
            out.push(rest.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Whether a path is one of Larry's own files rather than a material: the catalog, the locator
/// index, the index's anchors and the reader's annotations, all in `sources/`'s own root.
fn is_furniture(path: &str) -> bool {
    !path.contains('/') && FURNITURE.contains(&path)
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
///
/// Its path is what a chart's link carries: relative to `sources/` when it lives there, and
/// relative to the subject otherwise — a syllabus kept at the subject's own root is `syllabus.pdf`,
/// never `sources/syllabus.pdf`, which names a file that does not exist.
fn syllabus(subject_dir: &Path, kb: Option<&KnowledgeBase>, listed: &[SourceEntry]) -> Option<SourceEntry> {
    let course = Subject::open(subject_dir).ok()?.course()?.clone();
    let path = course.syllabus_path(subject_dir)?;
    let name = path
        .strip_prefix(subject_dir.join("sources"))
        .or_else(|_| path.strip_prefix(subject_dir))
        .map(|rest| rest.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"));
    if listed.iter().any(|entry| entry.path == name) {
        return None;
    }
    Some(entry_for(&name, kb))
}
