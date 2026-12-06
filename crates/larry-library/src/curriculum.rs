//! `curriculum/`: the raw markdown and the tables inside it, parsed once for the UI.
//!
//! The files are written by the curriculum designer (and by the learner, in the notes file), so the
//! read side keeps the whole markdown and also lifts out the tables the dashboard draws: the
//! curriculum map, the placement table, and the concept evidence table.

use std::path::Path;

use crate::error::Result;
use crate::paths;

/// A row of `curriculum-map.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CurriculumRow {
    /// The unit's name.
    pub unit: String,
    /// What it depends on.
    pub depends_on: String,
    /// What the learner will be able to do.
    pub learner_outcome: String,
    /// How use of it shows.
    pub evidence_of_use: String,
}

/// A row of the placement table in `progress.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlacementRow {
    /// The dependency or concept probed.
    pub concept: String,
    /// What the learner showed.
    pub evidence: String,
    /// When.
    pub date: String,
    /// What that implies for the starting point.
    pub implication: String,
}

/// A row of the concept evidence table in `progress.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConceptRow {
    /// The concept.
    pub concept: String,
    /// Where it stands.
    pub status: String,
    /// What the learner showed.
    pub evidence: String,
    /// When.
    pub date: String,
    /// What to do next.
    pub next_action: String,
}

/// The subject's curriculum as the UI reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Curriculum {
    /// `subject-curriculum.md`, verbatim.
    pub subject: String,
    /// `curriculum-map.md`, verbatim.
    pub map: String,
    /// The curriculum map's data rows.
    pub map_rows: Vec<CurriculumRow>,
    /// `learner-notes.md`, verbatim.
    pub learner_notes: String,
    /// `progress.md`, verbatim.
    pub progress: String,
    /// The placement table's data rows.
    pub placement_rows: Vec<PlacementRow>,
    /// The concept evidence table's data rows.
    pub concept_rows: Vec<ConceptRow>,
}

/// Read every file in `curriculum/`; missing files read as empty strings.
pub fn read_curriculum(dir: &Path) -> Result<Curriculum> {
    let subject = paths::read_or_empty(&dir.join("subject-curriculum.md"))?;
    let map = paths::read_or_empty(&dir.join("curriculum-map.md"))?;
    let learner_notes = paths::read_or_empty(&dir.join("learner-notes.md"))?;
    let progress = paths::read_or_empty(&dir.join("progress.md"))?;
    Ok(Curriculum {
        map_rows: map_rows(&map),
        placement_rows: placement_rows(&progress),
        concept_rows: concept_rows(&progress),
        subject,
        map,
        learner_notes,
        progress,
    })
}

/// The curriculum map's rows.
pub fn map_rows(markdown: &str) -> Vec<CurriculumRow> {
    let Some(rows) = table_with_first_cell(markdown, "Unit") else {
        return Vec::new();
    };
    rows.iter()
        .map(|cells| CurriculumRow {
            unit: cell(cells, 0),
            depends_on: cell(cells, 1),
            learner_outcome: cell(cells, 2),
            evidence_of_use: cell(cells, 3),
        })
        .collect()
}

/// The placement table's rows.
pub fn placement_rows(markdown: &str) -> Vec<PlacementRow> {
    let Some(rows) = table_with_first_cell(markdown, "Dependency / concept") else {
        return Vec::new();
    };
    rows.iter()
        .map(|cells| PlacementRow {
            concept: cell(cells, 0),
            evidence: cell(cells, 1),
            date: cell(cells, 2),
            implication: cell(cells, 3),
        })
        .collect()
}

/// The concept evidence table's rows.
pub fn concept_rows(markdown: &str) -> Vec<ConceptRow> {
    let Some(rows) = table_with_first_cell(markdown, "Concept") else {
        return Vec::new();
    };
    rows.iter()
        .map(|cells| ConceptRow {
            concept: cell(cells, 0),
            status: cell(cells, 1),
            evidence: cell(cells, 2),
            date: cell(cells, 3),
            next_action: cell(cells, 4),
        })
        .collect()
}

/// Every markdown table in `markdown`, header row included.
///
/// A table is a run of lines starting with `|`; the separator row (`| --- | --- |`) is dropped. Cell
/// text is trimmed and inline `|` escapes are not interpreted, which matches how these files are
/// written by hand.
pub fn tables(markdown: &str) -> Vec<Vec<Vec<String>>> {
    let mut tables = Vec::new();
    let mut current: Vec<Vec<String>> = Vec::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            if !current.is_empty() {
                tables.push(std::mem::take(&mut current));
            }
            continue;
        }
        let cells: Vec<String> = trimmed
            .trim_matches('|')
            .split('|')
            .map(|cell| cell.trim().to_owned())
            .collect();
        if is_separator(&cells) {
            continue;
        }
        current.push(cells);
    }
    if !current.is_empty() {
        tables.push(current);
    }
    tables.retain(|table| table.len() > 1);
    tables
}

/// The data rows (header excluded) of the table whose first header cell is `first`.
pub fn table_with_first_cell(markdown: &str, first: &str) -> Option<Vec<Vec<String>>> {
    tables(markdown)
        .into_iter()
        .find(|table| {
            table
                .first()
                .is_some_and(|header| cell(header, 0).eq_ignore_ascii_case(first))
        })
        .map(|mut table| {
            if !table.is_empty() {
                table.remove(0);
            }
            table
        })
}

fn is_separator(cells: &[String]) -> bool {
    cells.iter().all(|cell| {
        let text = cell.trim();
        !text.is_empty() && text.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
    })
}

fn cell(cells: &[String], index: usize) -> String {
    cells.get(index).cloned().unwrap_or_default()
}
