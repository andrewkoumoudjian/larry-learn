//! Curriculum alignment and the exercise bank.
//!
//! Stage 1 proposes: embedding + BM25 hits for a unit or subskill become anchors with
//! `status: "proposed"`. Stage 2 is the agent's: `source-indexer` opens each locator and confirms or
//! rejects. Only a confirmed anchor lets a lesson claim "the book covers this here".

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::chunk;
use crate::embed::Embedder;
use crate::error::{Error, Result};
use crate::store::Store;
use crate::types::{Anchor, AnchorStatus, AnchorTarget, Exercise, Figure, Locator};

/// The `sources/anchors.json` document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnchorsFile {
    /// Format version.
    pub version: u32,
    /// Index fingerprint the anchors were proposed against.
    pub source_hash: String,
    /// When it was last written.
    pub updated: String,
    /// Every target with its anchors.
    pub targets: Vec<AnchorTarget>,
}

/// Parse `curriculum/curriculum-map.md`: `| Unit | Depends on | Learner outcome | Evidence of use |`.
pub fn parse_curriculum_map(markdown: &str) -> Vec<AnchorTarget> {
    let mut targets = Vec::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') || !trimmed.ends_with('|') {
            continue;
        }
        let cells: Vec<String> = trimmed
            .trim_matches('|')
            .split('|')
            .map(|cell| cell.trim().to_string())
            .collect();
        if cells.len() < 3 {
            continue;
        }
        let name = cells[0].clone();
        if name.is_empty()
            || name.eq_ignore_ascii_case("unit")
            || name.chars().all(|c| c == '-' || c == ':')
        {
            continue;
        }
        targets.push(AnchorTarget {
            kind: "unit".to_string(),
            id: slug(&name),
            name,
            outcome: cells[2].clone(),
            anchors: Vec::new(),
        });
    }
    targets
}

/// Stage 1: propose anchors for every target from the index.
pub fn propose(
    store: &Store,
    embedder: &Embedder,
    targets: &mut [AnchorTarget],
    now: &str,
    per_target: usize,
) -> Result<()> {
    for target in targets.iter_mut() {
        let query = format!("{} {}", target.name, target.outcome);
        let vector = embedder.embed_one(&query);
        let hits = store.search(&query, Some(&vector), per_target, crate::store::SearchMode::Hybrid)?;
        let mut anchors: Vec<Anchor> = Vec::new();
        for hit in hits {
            anchors.push(Anchor {
                chunk: hit.chunk_id.clone(),
                locator: hit.locator.clone(),
                score: hit.score,
                status: AnchorStatus::Proposed,
                by: "embed".to_string(),
                quote: hit.preview,
                reason: String::new(),
                updated: now.to_string(),
            });
        }
        // A confirmed anchor from an earlier run outranks a fresh proposal for the same chunk.
        for existing in &target.anchors {
            if existing.status == AnchorStatus::Confirmed
                && !anchors.iter().any(|a| a.chunk == existing.chunk)
            {
                anchors.push(existing.clone());
            }
        }
        target.anchors = anchors;
    }
    Ok(())
}

/// Stage 2: the agent's verdict on one anchor.
pub fn judge(
    target: &mut AnchorTarget,
    chunk_id: &str,
    status: AnchorStatus,
    reason: &str,
    now: &str,
) -> bool {
    for anchor in target.anchors.iter_mut() {
        if anchor.chunk == chunk_id {
            anchor.status = status;
            anchor.by = "source-indexer".to_string();
            anchor.reason = reason.to_string();
            anchor.updated = now.to_string();
            return true;
        }
    }
    false
}

/// Write `anchors.json` atomically.
pub fn write_file(path: &Path, file: &AnchorsFile) -> Result<()> {
    let body = serde_json::to_string_pretty(file).map_err(|error| Error::json(path, error))?;
    atomic_write(path, body.as_bytes())
}

/// Read `anchors.json`.
pub fn read_file(path: &Path) -> Result<Option<AnchorsFile>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Error::io(path, error)),
    };
    let file = serde_json::from_str(&text).map_err(|error| Error::json(path, error))?;
    Ok(Some(file))
}

/// One practice problem written for an objective, in `larry-library`'s `Problem` shape plus source.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProblemFile {
    /// `version: 1`.
    pub version: u32,
    /// `ex-<source>-<chapter>-<number>`.
    pub id: String,
    /// The exercise as written, formulas as LaTeX.
    pub statement: String,
    /// The committed solution: the book's answer.
    pub solution: String,
    /// `book` when the answer is the book's own, `book-image` when only a crop exists.
    pub answer_source: String,
    /// Where to find it.
    pub source: Locator,
    /// `proposed` until a subskill anchor confirms the exercise's topic.
    pub subskills: Vec<String>,
    /// `pending` until the learner attempts it.
    pub outcome: String,
    /// When it was imported.
    pub created: String,
}

/// Write the book's answered exercises as practice problems for one objective.
pub fn write_problems(
    directory: &Path,
    source: &Locator,
    exercises: &[Exercise],
    subskills: &[String],
    created: &str,
) -> Result<usize> {
    std::fs::create_dir_all(directory).map_err(|error| Error::io(directory, error))?;
    let mut written = 0usize;
    for exercise in exercises {
        let Some(answer) = &exercise.answer else {
            continue;
        };
        let id = format!("ex-{}", exercise.id.trim_start_matches(&format!("{}-", exercise.source)));
        let locator = Locator {
            source: source.source.clone(),
            pages: source.pages.clone(),
            pdf_pages: vec![exercise.page],
            section: exercise.section.clone(),
        };
        let problem = ProblemFile {
            version: 1,
            id: id.clone(),
            statement: exercise.statement.clone(),
            solution: answer.clone(),
            answer_source: exercise.answer_source.clone(),
            source: locator,
            subskills: subskills.to_vec(),
            outcome: "pending".to_string(),
            created: created.to_string(),
        };
        let body = serde_json::to_string_pretty(&problem)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        atomic_write(&directory.join(format!("{id}.json")), body.as_bytes())?;
        written += 1;
    }
    Ok(written)
}

/// Attach figure crops to the chunks that discuss them: a figure belongs to a chunk whose page range
/// contains the figure's page. Runs before ids are stamped, so a linked chunk gets its own id.
pub fn link_figures(chunks: &mut [crate::types::Chunk], figures: &[Figure], media_prefix: &str) {
    for figure in figures {
        let Some(path) = &figure.path else {
            continue;
        };
        let Some(chunk) = chunks
            .iter_mut()
            .find(|chunk| chunk.locator.pdf_pages.contains(&figure.page))
        else {
            continue;
        };
        let label = match &figure.number {
            Some(number) if !figure.caption.is_empty() => {
                format!("Figure {number}: {}", figure.caption)
            }
            Some(number) => format!("Figure {number}"),
            None => figure.caption.clone(),
        };
        let link = format!("![{label}]({media_prefix}/{})", path.display());
        let placeholder = figure
            .number
            .as_ref()
            .map(|number| format!("![Figure {number}](figure:{number})"));
        if let Some(placeholder) = placeholder
            && chunk.text.contains(&placeholder)
        {
            chunk.text = chunk.text.replace(&placeholder, &link);
            continue;
        }
        if !chunk.text.contains(&link) {
            chunk.text.push_str("\n\n");
            chunk.text.push_str(&link);
        }
    }
}

fn slug(text: &str) -> String {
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

/// Write a file through a sibling temporary, so a crash cannot leave half a file.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let staging = path.with_extension(format!(
        "{}.part",
        path.extension().and_then(|e| e.to_str()).unwrap_or("tmp")
    ));
    std::fs::write(&staging, bytes).map_err(|error| Error::io(&staging, error))?;
    std::fs::rename(&staging, path).map_err(|error| Error::io(path, error))
}

/// The chunk id of an exercise's section, for traceability.
pub fn section_chunk(chunks: &[crate::types::Chunk], section: &[String]) -> Option<String> {
    chunks
        .iter()
        .find(|chunk| chunk.locator.section == section)
        .map(|chunk| chunk.id.clone())
}

/// A stable fingerprint of the index state, used to mark anchors stale.
pub fn fingerprint(store: &Store) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    for source in store.sources()? {
        hasher.update(source.id.as_bytes());
        hasher.update(source.sha256.as_bytes());
    }
    Ok(hasher.finalize().to_hex().to_string()[..16].to_string())
}

/// `chunk_id` for anchors that point at a section rather than a chunk (kept explicit for clarity).
///
/// Ordinal 0: an anchor names no position within the section, so it is the section's first slot.
pub fn anchor_key(source: &str, locator: &Locator, text: &str) -> String {
    chunk::chunk_id(source, locator, text, 0)
}
