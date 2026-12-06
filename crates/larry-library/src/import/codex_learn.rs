//! codex-learn: a workspace of `curricula/<subject>/` folders beside `lessons/<subject>/`.
//!
//! The shapes are codex-learn's own (`curricula/README.md`, `lessons/README.md` and
//! `.agents/skills/curriculum-designer/references/curriculum-files.md` in that checkout), and they
//! are the templates Larry's own `curriculum/` files were copied from — which is why most of this
//! import is a merge rather than a translation:
//!
//! | codex-learn | Larry |
//! | --- | --- |
//! | `curricula/<subject>/progress.md` concept evidence table | the same table, plus one subskill per row |
//! | `curricula/<subject>/curriculum-map.md` | the same table, plus the plan's unit DAG |
//! | `curricula/<subject>/subject-curriculum.md` | the subject's own, when it is still the template |
//! | `curricula/<subject>/learner-notes.md` | appended to `curriculum/learner-notes.md` |
//! | `learner-profile.md` | the library's, when it is still blank |
//! | `lessons/<subject>/<date>-<topic>.md` | `objectives/<objective>/lessons/<date>-<slug>.md` |
//!
//! A workspace can hold several curricula and a Larry subject holds one curriculum, so one import
//! reads one `curricula/<subject>`: the folder that was picked, or the only one there. The others
//! are named in the report.

use std::path::{Path, PathBuf};

use super::{Bundle, Concept, Detail, IMPORT_LEVEL_CAP, ImportReport, counted};
use crate::curriculum;
use crate::date;
use crate::error::Result;
use crate::lesson::LessonRecord;
use crate::paths;
use crate::plan::{NodeState, PlanNode};

use super::markdown;

/// The workspace folder `path` names, or the one a `curricula/<subject>` folder sits in.
pub(crate) fn root(path: &Path) -> Option<PathBuf> {
    if is_curriculum(path) {
        // A picked `curricula/<subject>` folder is still part of the workspace around it: the
        // learner profile and `lessons/<subject>/` sit above `curricula/`, not beside the folder.
        let above = path.parent().and_then(Path::parent);
        let named = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            == Some("curricula");
        return match above {
            Some(above) if named => Some(above.to_path_buf()),
            _ => path.parent().map(Path::to_path_buf),
        };
    }
    if !path.join("curricula").is_dir() {
        return None;
    }
    let workspace = path.join("learner-profile.md").is_file()
        || path.join("lessons").is_dir()
        || path.join(".agents").is_dir();
    workspace.then(|| path.to_path_buf())
}

/// Whether `dir` holds a curriculum's files.
fn is_curriculum(dir: &Path) -> bool {
    dir.join("subject-curriculum.md").is_file()
        || dir.join("curriculum-map.md").is_file()
        || dir.join("progress.md").is_file()
}

/// Read one curriculum into the bundle an import writes.
pub(crate) fn read(path: &Path, report: &mut ImportReport) -> Result<Option<Bundle>> {
    let Some(workspace) = root(path) else {
        report.refuse("it has no `curricula/` folder in it");
        report.skip(
            "the codex-learn workspace",
            "it has no `curricula/` folder in it",
        );
        return Ok(None);
    };
    let Some(curriculum) = pick(path, &workspace, report) else {
        return Ok(None);
    };
    let subject = read_text(&curriculum.join("subject-curriculum.md"))?;
    let name = subject_name(&subject, &curriculum);
    let mut bundle = Bundle::new(&curriculum, &name);
    bundle.goal = markdown::section(&subject, "Outcome and scope").unwrap_or_default();
    if !subject.trim().is_empty() {
        bundle.subject_curriculum = Some(subject);
    }
    let progress = read_text(&curriculum.join("progress.md"))?;
    let (concepts, unknown) = concepts(&progress);
    if unknown > 0 {
        // The concept is still imported — at 0 — so this is a note about a reading, not a skip.
        report.say(format!(
            "{} had a status that is neither a level nor one of codex-learn's own words: they start at 0/5, and the tutor's first diagnostic places them",
            counted(unknown, "concept", "concepts")
        ));
    }
    if concepts.is_empty() {
        report.skip(
            "the concept evidence",
            "`progress.md` has no `Concept | Status | Observed evidence | Date | Next action` rows",
        );
    }
    bundle.concepts = concepts;
    let map = read_text(&curriculum.join("curriculum-map.md"))?;
    let rows = curriculum::map_rows(&map);
    bundle.map_rows = rows
        .iter()
        .filter(|row| !row.unit.trim().is_empty())
        .map(|row| {
            [
                row.unit.clone(),
                row.depends_on.clone(),
                row.learner_outcome.clone(),
                row.evidence_of_use.clone(),
            ]
        })
        .collect();
    bundle.plan = plan(&rows, &bundle.concepts);
    let notes = read_text(&curriculum.join("learner-notes.md"))?;
    let notes = strip_title(&notes);
    if !notes.trim().is_empty() {
        bundle.learner_notes = Some(notes);
    }
    bundle.learner_profile = paths::read_to_string_opt(&workspace.join("learner-profile.md"))?;
    bundle.lessons = lessons(&workspace, &curriculum, report)?;
    Ok(Some(bundle))
}

/// The curriculum folder to read: the one picked, or the only one the workspace holds.
///
/// One Larry subject holds one curriculum, so a workspace with several is a question for the
/// learner: importing whichever sorts first would put the wrong subject's concepts into the
/// subject they are on. The report names them and asks for the folder instead.
fn pick(path: &Path, workspace: &Path, report: &mut ImportReport) -> Option<PathBuf> {
    if is_curriculum(path) {
        return Some(path.to_path_buf());
    }
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in paths::subdirs(&workspace.join("curricula")).unwrap_or_default() {
        if dir.is_dir() && dir.file_name().and_then(|name| name.to_str()) != Some("sources") {
            found.push(dir);
        }
    }
    found.sort();
    if found.is_empty() {
        report.refuse("`curricula/` holds no subject folder — run the curriculum designer in codex-learn first");
        report.skip(
            "the curriculum",
            "`curricula/` holds no subject folder — run the curriculum designer in codex-learn first",
        );
        return None;
    }
    if found.len() > 1 {
        let names: Vec<String> = found.iter().map(|dir| name_of(dir)).collect();
        report.refuse(format!(
            "this workspace holds {} curricula ({}) and one subject holds one of them — pick the `curricula/<subject>` folder to import",
            found.len(),
            names.join(", ")
        ));
        report.skip(
            "the curriculum",
            format!(
                "this workspace holds {} curricula ({}) and one subject holds one of them — pick the `curricula/<subject>` folder to import",
                found.len(),
                names.join(", ")
            ),
        );
        return None;
    }
    found.into_iter().next()
}

/// The curriculum's display name: the H1 of `subject-curriculum.md`, else the folder's words.
fn subject_name(subject: &str, dir: &Path) -> String {
    for line in subject.lines() {
        let Some(rest) = line.trim().strip_prefix("# ") else {
            continue;
        };
        let name = rest
            .trim()
            .strip_suffix(" curriculum")
            .unwrap_or(rest.trim())
            .trim();
        if !name.is_empty() {
            return name.to_owned();
        }
    }
    let name = name_of(dir).replace(['-', '_'], " ");
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Imported curriculum".to_owned(),
    }
}

/// The folder's own name.
fn name_of(dir: &Path) -> String {
    dir.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_owned()
}

/// The concept evidence rows, as concepts, and how many statuses were not readable as a level.
fn concepts(progress: &str) -> (Vec<Concept>, usize) {
    let mut out = Vec::new();
    let mut unknown = 0usize;
    let mut names: Vec<String> = Vec::new();
    for row in curriculum::concept_rows(progress) {
        let name = row.concept.trim();
        if name.is_empty() {
            continue;
        }
        let (level, understood) = level_of(&row.status);
        if !understood {
            unknown += 1;
        }
        let day = if date::parse_ymd(row.date.trim()).is_some() {
            row.date.trim().to_owned()
        } else {
            date::today()
        };
        let recorded = if row.status.trim().is_empty() {
            "no status".to_owned()
        } else {
            row.status.trim().to_owned()
        };
        let note = if row.evidence.trim().is_empty() {
            format!("codex-learn recorded `{recorded}` for this concept")
        } else {
            format!("codex-learn recorded `{recorded}`: {}", row.evidence.trim())
        };
        let mut unique = name.to_owned();
        let mut n = 2;
        while names.iter().any(|known| known.eq_ignore_ascii_case(&unique)) {
            unique = format!("{name} ({n})");
            n += 1;
        }
        names.push(unique.clone());
        let capped = level.min(IMPORT_LEVEL_CAP);
        out.push(Concept {
            name: unique,
            level: capped,
            // The row says what the map holds, and — when the cap lowered it — what the record
            // claimed, so the cap is visible in the learner's own file and not a silent round-down.
            status: if capped == level {
                format!("{level}/5 imported")
            } else {
                format!("{capped}/5 imported, from {level}/5")
            },
            evidence_summary: if row.evidence.trim().is_empty() {
                format!("recorded by codex-learn as `{recorded}`")
            } else {
                row.evidence.trim().to_owned()
            },
            date: day.clone(),
            next: "re-check with a Larry diagnostic".to_owned(),
            detail: vec![Detail {
                at: format!("{day}T00:00:00Z"),
                note,
                session: None,
            }],
        });
    }
    (out, unknown)
}

/// A status cell as a level 0–5, and whether it was understood at all.
///
/// codex-learn's own vocabulary is `n/5` (`4/5`) or a word: `secure` and `mastered`, `partial` and
/// `in progress`, `stale` and `revisit`, `unassessed`. Anything else starts at 0 and is reported.
fn level_of(status: &str) -> (u8, bool) {
    let lower = status.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return (0, false);
    }
    if let Some((head, _)) = lower.split_once('/')
        && let Ok(level) = head.trim().parse::<u8>()
    {
        return (level.min(5), true);
    }
    if let Some(first) = lower.chars().next()
        && first.is_ascii_digit()
        && let Ok(level) = lower
            .trim_matches(|ch: char| !ch.is_ascii_digit())
            .parse::<u8>()
    {
        return (level.min(5), true);
    }
    for (word, level) in [
        ("secure", 4),
        ("master", 4),
        ("solid", 3),
        ("independent", 4),
        ("partial", 2),
        ("progress", 2),
        ("stale", 1),
        ("revisit", 1),
        ("weak", 1),
        ("unassess", 0),
        ("not assess", 0),
        ("unknown", 0),
        ("new", 0),
        ("none", 0),
    ] {
        if lower.contains(word) {
            return (level, true);
        }
    }
    (0, false)
}

/// The curriculum map's units as plan nodes, with their `Depends on` cell as the DAG's edges.
///
/// One list feeds both passes: a row with a blank `Unit` cell makes no node, so it must also
/// contribute no dependency, and reading `rows` positionally in the second pass (which this did)
/// shifted every edge onto the row above it — each unit's `Depends on` landing on the previous
/// unit's node.
fn plan(rows: &[curriculum::CurriculumRow], concepts: &[Concept]) -> Vec<PlanNode> {
    let mut nodes: Vec<PlanNode> = Vec::new();
    let mut keys: Vec<(String, String)> = Vec::new();
    let mut keyed: Vec<(&curriculum::CurriculumRow, String)> = Vec::new();
    for row in rows {
        let label = row.unit.trim();
        if label.is_empty() {
            continue;
        }
        let base = paths::slugify(label);
        let base = if base.is_empty() { "unit".to_owned() } else { base };
        let mut id = base.clone();
        let mut n = 2;
        while nodes.iter().any(|node| node.id == id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        let mut node = PlanNode::new(id.clone(), label);
        node.state = if nodes.is_empty() {
            NodeState::Current
        } else {
            NodeState::Todo
        };
        let subskill = paths::slugify(label);
        if concepts.iter().any(|concept| paths::slugify(&concept.name) == subskill) {
            node = node.for_subskill(subskill);
        }
        nodes.push(node);
        keys.push((label.to_ascii_lowercase(), id.clone()));
        keyed.push((row, id));
    }
    for (row, id) in keyed {
        let deps = dependencies(&row.depends_on, &keys, &id);
        if let Some(node) = nodes.iter_mut().find(|node| node.id == id) {
            for dep in deps {
                if !node.deps.contains(&dep) {
                    node.deps.push(dep);
                }
            }
        }
    }
    nodes
}

/// The units a `Depends on` cell names, resolved against the map's own unit labels.
///
/// A cell is a list separated by `,` or `;`, and a part may name two units with " and " — but a
/// unit's own name can hold " and " too ("Ownership and moves"), so a part that names a known unit
/// is taken whole and only an unmatched part is split. Anything that names no unit is dropped: the
/// plan is a DAG of the map's own units, and a missing edge is not worth an invented node.
fn dependencies(cell: &str, keys: &[(String, String)], own: &str) -> Vec<String> {
    let look = |name: &str| -> Option<String> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") || trimmed == "—" || trimmed == "-" {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();
        let slug = paths::slugify(trimmed);
        keys.iter()
            .find(|(label, id)| id != own && (label == &lower || id == &slug))
            .map(|(_, id)| id.clone())
    };
    let mut out: Vec<String> = Vec::new();
    for part in cell.split([',', ';']) {
        let part = part.trim().trim_matches(|ch: char| ch == '*' || ch == '_' || ch == '`');
        let found: Vec<String> = match look(part) {
            Some(id) => vec![id],
            None => part.split(" and ").filter_map(look).collect(),
        };
        for id in found {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// The workspace's lesson records for this curriculum.
fn lessons(
    workspace: &Path,
    curriculum: &Path,
    report: &mut ImportReport,
) -> Result<Vec<LessonRecord>> {
    let dir = workspace.join("lessons").join(name_of(curriculum));
    let mut records: Vec<LessonRecord> = Vec::new();
    let mut undated = 0usize;
    for file in paths::read_dir_sorted(&dir).unwrap_or_default() {
        if file.extension().and_then(|ext| ext.to_str()) != Some("md") {
            continue;
        }
        let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name == "index.md" {
            continue;
        }
        let stem = name.trim_end_matches(".md");
        let day = stem.get(..10).unwrap_or_default();
        if date::parse_ymd(day).is_none() {
            undated += 1;
            continue;
        }
        let text = paths::read_or_empty(&file)?;
        let title = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("# "))
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| stem.get(11..).unwrap_or(stem).replace('-', " "));
        let mut taught = vec![format!(
            "Imported from codex-learn's lesson `lessons/{}/{name}`.",
            name_of(curriculum)
        )];
        for heading in ["Foundations established", "What I now understand"] {
            if let Some(body) = markdown::section(&text, heading) {
                taught.extend(markdown::bullets(&body));
            }
        }
        let evidence = markdown::section(&text, "Checks and corrections")
            .map(|body| markdown::bullets(&body))
            .unwrap_or_default();
        let next = markdown::section(&text, "Next frontier")
            .map(|body| markdown::bullets(&body))
            .unwrap_or_default();
        let slug = paths::slugify(stem.get(11..).unwrap_or(stem));
        records.push(LessonRecord {
            date: day.to_owned(),
            slug: if slug.is_empty() { paths::slugify(&title) } else { slug },
            title,
            taught,
            evidence,
            misconceptions: Vec::new(),
            next,
        });
    }
    if undated > 0 {
        report.skip(
            counted(undated, "lesson record", "lesson records"),
            "their file names carry no `YYYY-MM-DD` prefix, so they cannot be dated",
        );
    }
    Ok(records)
}

/// A curriculum file, or empty when it is not there.
fn read_text(path: &Path) -> Result<String> {
    paths::read_or_empty(path)
}

/// The file without its `# ` title line, trimmed.
fn strip_title(text: &str) -> String {
    let mut out = String::new();
    let mut dropped = false;
    for line in text.lines() {
        if !dropped && line.trim_start().starts_with("# ") {
            dropped = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_owned()
}
