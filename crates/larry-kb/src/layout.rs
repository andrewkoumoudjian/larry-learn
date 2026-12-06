//! On-disk layout of a subject's sources, and the two human-readable files codex-learn defines:
//! `catalog.md` and `index.md`.

use std::path::{Path, PathBuf};

use crate::align::atomic_write;
use crate::error::{Error, Result};
use crate::types::{Section, SourceMeta};

/// `<subject>/sources/` and everything under it.
#[derive(Debug, Clone)]
pub struct Layout {
    root: PathBuf,
}

impl Layout {
    /// The layout for a subject directory.
    pub fn new(subject: &Path) -> Self {
        Self {
            root: subject.join("sources"),
        }
    }

    /// The sources directory itself.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Make the directories an ingest needs.
    pub fn prepare(&self) -> Result<()> {
        for dir in [self.root.clone(), self.index_dir(), self.model_cache()] {
            std::fs::create_dir_all(&dir).map_err(|error| Error::io(&dir, error))?;
        }
        Ok(())
    }

    /// `.index/`.
    pub fn index_dir(&self) -> PathBuf {
        self.root.join(".index")
    }

    /// `.index/kb.sqlite`.
    pub fn db(&self) -> PathBuf {
        self.index_dir().join("kb.sqlite")
    }

    /// `.index/media/`.
    pub fn media_dir(&self) -> PathBuf {
        self.index_dir().join("media")
    }

    /// `.index/media/<source>/`.
    pub fn media_for(&self, source: &str) -> PathBuf {
        self.media_dir().join(source)
    }

    /// The path an agent sees for a crop: `media/<source>/<file>`.
    pub fn media_key(&self, source: &str, file: &str) -> String {
        format!("media/{source}/{file}")
    }

    /// `anchors.json`.
    pub fn anchors(&self) -> PathBuf {
        self.root.join("anchors.json")
    }

    /// `catalog.md`.
    pub fn catalog(&self) -> PathBuf {
        self.root.join("catalog.md")
    }

    /// `index.md`.
    pub fn index(&self) -> PathBuf {
        self.root.join("index.md")
    }

    /// `.index/source.json`, the extractor and model provenance of the last run.
    pub fn provenance(&self) -> PathBuf {
        self.index_dir().join("source.json")
    }

    /// Where models are cached: `<subject>/sources/.index/models`, so the library is portable.
    pub fn model_cache(&self) -> PathBuf {
        self.index_dir().join("models")
    }
}

/// Write `catalog.md`: one row per source, codex-learn's columns plus the index state.
///
/// The row is the index's, except for the two columns a person writes: `Authority and scope` and
/// `Relevant units` say what a source is good for and which units cite it, and a tutor or a learner
/// edits them by hand. Re-indexing regenerates the file, so those cells are read back from the
/// catalog on disk and kept for every source already in it. `|` is the column separator: a cell
/// cannot contain one.
pub fn write_catalog(layout: &Layout, sources: &[SourceMeta], model: &str) -> Result<()> {
    let kept = edited_columns(layout);
    let mut out = String::from("# Source catalog\n\n");
    out.push_str(
        "| ID | Source | Type | Authority and scope | Relevant units | Location | Notes |\n",
    );
    out.push_str("| --- | --- | --- | --- | --- | --- | --- |\n");
    for source in sources {
        let (authority, units) = kept
            .get(&source.id)
            .cloned()
            .unwrap_or_else(|| (COURSE_REFERENCE.to_string(), NO_UNITS.to_string()));
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | `{}` | {} pp; {}; indexed {} with {} |\n",
            source.id,
            source.title,
            source.kind.as_str(),
            authority,
            units,
            source.path.display(),
            source.pages,
            source.license,
            source.indexed_at,
            model
        ));
    }
    if sources.is_empty() {
        out.push_str("\n_No sources indexed yet. Drop a PDF in this directory and re-run the indexer._\n");
    }
    out.push_str(
        "\nCitations use the book's own section and page (\"Calculus Vol 1 §3.6, p. 278\"). \
         The index is a locator: open the page before making a claim about it.\n",
    );
    atomic_write(&layout.catalog(), out.as_bytes())
}

/// The `Authority and scope` cell a source gets before anyone edits it.
const COURSE_REFERENCE: &str = "course reference";
/// The `Relevant units` cell a source gets before anyone edits it.
const NO_UNITS: &str = "—";

/// The two edited cells of every row `catalog.md` already has, by source id.
///
/// Read from the file rather than the store on purpose: the catalog is the record, so a row a
/// person edited is the source of truth even when the SQLite index was rebuilt underneath it.
fn edited_columns(layout: &Layout) -> std::collections::HashMap<String, (String, String)> {
    let mut out = std::collections::HashMap::new();
    let Ok(text) = std::fs::read_to_string(layout.catalog()) else {
        return out;
    };
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        if cells.len() < 5 || cells[0] == "ID" || cells[0].starts_with("---") {
            continue;
        }
        let kept = |index: usize, fallback: &str| {
            let cell = cells[index];
            if cell.is_empty() {
                fallback.to_string()
            } else {
                cell.to_string()
            }
        };
        out.insert(
            cells[0].to_string(),
            (kept(3, COURSE_REFERENCE), kept(4, NO_UNITS)),
        );
    }
    out
}

/// Write `index.md`: per source, the section tree with page ranges (a locator, not a summary).
pub fn write_index(
    layout: &Layout,
    sources: &[SourceMeta],
    sections: &[(String, Vec<Section>)],
    model: &str,
) -> Result<()> {
    let mut out = String::from("# Source index\n\nSection map per source. Page numbers are the book's own.\n");
    for source in sources {
        out.push_str(&format!(
            "\n## {}\n\n`{}` · {} pages · {}\n\n",
            source.title,
            source.path.display(),
            source.pages,
            source.license
        ));
        if let Some((_, sections)) = sections.iter().find(|(id, _)| id == &source.id) {
            for section in sections.iter().filter(|s| s.level <= 2 && !s.number.is_empty()) {
                out.push_str(&format!(
                    "- {}§{} {} — p. {}\n",
                    "  ".repeat(usize::from(section.level.saturating_sub(1))),
                    if section.number.is_empty() {
                        "—".to_string()
                    } else {
                        section.number.clone()
                    },
                    section.title,
                    section.page
                ));
            }
        }
    }
    out.push_str(&format!("\n_Indexed with {model}. Re-index on change; this file is regenerated._\n"));
    atomic_write(&layout.index(), out.as_bytes())
}

/// A cheap change token for a subject's sources: hashes, sizes and mtimes.
pub fn fingerprint(layout: &Layout) -> Result<u64> {
    let mut hasher = blake3::Hasher::new();
    let entries = std::fs::read_dir(layout.root()).map_err(|error| Error::io(layout.root(), error))?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    for path in paths {
        if let Ok(meta) = std::fs::metadata(&path) {
            hasher.update(path.to_string_lossy().as_bytes());
            hasher.update(&meta.len().to_le_bytes());
            if let Ok(modified) = meta.modified()
                && let Ok(since) = modified.duration_since(std::time::UNIX_EPOCH)
            {
                hasher.update(&since.as_secs().to_le_bytes());
            }
        }
    }
    let bytes = hasher.finalize();
    Ok(u64::from_le_bytes(bytes.as_bytes()[..8].try_into().unwrap_or([0; 8])))
}

/// BLAKE3 of a file, as hex. The incremental test is hash equality, not mtime.
pub fn file_hash(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|error| Error::io(path, error))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

/// A slug for a file stem: `Calculus_Volume_1.pdf` → `calculus-volume-1`.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

/// A short title for citations: the first `words` words, or `max` characters at a word boundary.
pub fn short_title(title: &str, max: usize) -> String {
    if title.chars().count() <= max {
        return title.to_string();
    }
    let mut out = String::new();
    for word in title.split_whitespace() {
        if out.chars().count() + word.chars().count() + 1 > max {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.is_empty() {
        title.chars().take(max).collect()
    } else {
        out
    }
}
