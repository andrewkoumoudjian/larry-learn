//! The writers an import runs: the skill map, the plan, the lesson records, the problems, the graph
//! and the four curriculum files.
//!
//! Every one of them merges. A subskill that is already in the map keeps its level and only gains
//! evidence it does not already carry; a table only gains rows it does not have; a lesson record, a
//! problem file, a subject curriculum or a learner profile that is already there is kept as it is.
//! That is what makes Import progress safe to press twice, and on a subject the learner has been
//! working in for months.

use crate::date;
use crate::error::Result;
use crate::evidence;
use crate::evidence::Evidence;
use crate::lesson;
use crate::library::Library;
use crate::objective::Objective;
use crate::paths;
use crate::plan::Plan;
use crate::skillmap::Subskill;
use crate::subject::Subject;
use crate::templates;

use super::markdown;
use super::{Bundle, Concept, Detail, IMPORT_LEVEL_CAP, ImportReport, Source, counted};

/// The objective the import writes into: the one the subject is on, else its first, else a new one.
pub(super) fn target(subject: &mut Subject, bundle: &Bundle, report: &mut ImportReport) -> Result<Objective> {
    if let Some(objective) = subject.active_objective() {
        report.say(format!(
            "merged into the objective this subject is on (`{}`); nothing that was already recorded changed",
            objective.slug()
        ));
        return Ok(objective);
    }
    if let Some(objective) = subject.objectives()?.into_iter().next() {
        report.say(format!(
            "merged into this subject's objective `{}`; nothing that was already recorded changed",
            objective.slug()
        ));
        return Ok(objective);
    }
    // A record that names no subject of its own (LearnHarness has no curriculum layer) is named
    // after the subject it lands in, so the objective is the learner's course, not the importer.
    let title = if bundle.objective_title.trim().is_empty() {
        subject.title().to_owned()
    } else {
        bundle.objective_title.clone()
    };
    let dir = paths::unique_path(&subject.objectives_dir(), &paths::slugify(&title));
    let objective = Objective::create(&dir, &title, &bundle.goal, 4)?;
    subject.set_active_objective(objective.slug())?;
    report.say(format!(
        "created the objective `{}` and made it this subject's active one",
        objective.slug()
    ));
    Ok(objective)
}

/// Merge the concepts into the objective's skill map: new subskills at their starting level, existing
/// ones only gaining evidence they do not already have.
pub(super) fn merge_skill_map(
    objective: &Objective,
    bundle: &Bundle,
    source: Source,
    report: &mut ImportReport,
) -> Result<()> {
    let mut map = objective.skill_map()?;
    let today = date::today();
    let mut added = 0usize;
    let mut merged = 0usize;
    for concept in &bundle.concepts {
        let slug = paths::slugify(&concept.name);
        let id = if slug.is_empty() {
            "concept".to_owned()
        } else {
            slug
        };
        let entries = evidence_for(concept, source);
        if map.subskill(&id).is_some() {
            let mut fresh = 0usize;
            if let Some(existing) = map.subskill_mut(&id) {
                for entry in entries {
                    let seen = existing
                        .evidence
                        .iter()
                        .any(|known| known.at == entry.at && known.note == entry.note);
                    if !seen {
                        existing.evidence.push(entry);
                        fresh += 1;
                    }
                }
            }
            merged += fresh;
            continue;
        }
        let level = concept.level.min(IMPORT_LEVEL_CAP);
        let mut subskill = Subskill::new(id, concept.name.clone());
        subskill.level = level;
        subskill.last_reviewed = Some(concept.date.clone()).filter(|day| date::parse_ymd(day).is_some());
        subskill.next_review = evidence::next_review_date(level, &today);
        subskill.evidence = entries;
        map.subskills.push(subskill);
        added += 1;
    }
    if added > 0 || merged > 0 {
        objective.save_skill_map(&map)?;
    }
    report.note(
        added,
        "subskill",
        "subskills",
        "levels are starting estimates, capped at 3/5 and marked imported",
    );
    if merged > 0 {
        report.say(format!(
            "{merged} evidence entries added to subskills this subject already had (their levels were left alone)"
        ));
    }
    Ok(())
}

/// The evidence entries behind one concept, marked with where they came from.
fn evidence_for(concept: &Concept, source: Source) -> Vec<Evidence> {
    let fallback = Detail {
        at: format!("{}T00:00:00Z", valid_day(&concept.date)),
        note: concept.evidence_summary.clone(),
        session: None,
    };
    let details = if concept.detail.is_empty() {
        vec![fallback]
    } else {
        concept.detail.clone()
    };
    details
        .into_iter()
        .map(|detail| {
            let at = if date::parse_rfc3339_secs(&detail.at).is_some() {
                detail.at
            } else {
                format!("{}T00:00:00Z", valid_day(&concept.date))
            };
            let mut entry = Evidence::imported_at(&detail.note, &at).with_source(source.evidence_source());
            if let Some(session) = detail.session {
                entry = entry.with_session(session);
            }
            entry
        })
        .collect()
}

/// `day` when it is a date, today otherwise.
fn valid_day(day: &str) -> String {
    if date::parse_ymd(day).is_some() {
        day.to_owned()
    } else {
        date::today()
    }
}

/// Write the record's dependency structure into an objective that has no plan yet.
pub(super) fn merge_plan(objective: &Objective, bundle: &Bundle, report: &mut ImportReport) -> Result<()> {
    if bundle.plan.is_empty() {
        return Ok(());
    }
    let existing = objective.plan()?;
    if !existing.is_empty() {
        report.skip(
            "the dependency plan",
            "this objective already has a plan, and a plan is the tutor's to revise",
        );
        return Ok(());
    }
    let plan = Plan::new(bundle.plan.clone());
    match plan.validate() {
        Ok(()) => {
            objective.save_plan(&plan)?;
            report.note(
                plan.nodes.len(),
                "plan step",
                "plan steps",
                "the record's unit dependencies, as `plan.json`",
            );
        }
        Err(error) => report.skip("the dependency plan", format!("it would not form a valid DAG: {error}")),
    }
    Ok(())
}

/// Write the record's lesson records, keeping any file that is already there.
pub(super) fn write_lessons(
    objective: &Objective,
    bundle: &Bundle,
    source: Source,
    report: &mut ImportReport,
) -> Result<()> {
    if bundle.lessons.is_empty() {
        return Ok(());
    }
    let dir = objective.dir().join("lessons");
    paths::ensure_dir(&dir)?;
    let mut written = 0usize;
    let mut twice = 0usize;
    let mut kept = 0usize;
    for record in &bundle.lessons {
        let path = dir.join(record.file_name());
        if path.exists() {
            let existing = paths::read_or_empty(&path)?;
            if existing.contains(source.credit()) {
                twice += 1;
            } else {
                kept += 1;
            }
            continue;
        }
        paths::write_atomic_str(&path, &record.render_markdown())?;
        written += 1;
    }
    if written > 0 {
        lesson::rewrite_index(&dir)?;
    }
    report.note(
        written,
        "lesson record",
        "lesson records",
        "`objectives/<objective>/lessons/`",
    );
    if twice > 0 {
        report.skip(counted(twice, "lesson record", "lesson records"), "they were imported already");
    }
    if kept > 0 {
        report.skip(
            counted(kept, "lesson record", "lesson records"),
            "a lesson record of that name is already there, so it was kept",
        );
    }
    Ok(())
}

/// Write the record's practice problems, keeping any file that is already there.
pub(super) fn write_problems(objective: &Objective, bundle: &Bundle, report: &mut ImportReport) -> Result<()> {
    if bundle.problems.is_empty() {
        return Ok(());
    }
    let mut written = 0usize;
    let mut kept = 0usize;
    for problem in &bundle.problems {
        if objective.dir().join("problems").join(format!("{}.json", problem.id)).exists() {
            kept += 1;
            continue;
        }
        objective.save_problem(problem)?;
        written += 1;
    }
    report.note(
        written,
        "practice problem",
        "practice problems",
        "`objectives/<objective>/problems/`, with their committed solutions",
    );
    if kept > 0 {
        report.skip(counted(kept, "practice problem", "practice problems"), "already there");
    }
    Ok(())
}

/// Append the record's propositions and chains to the subject's graph.
pub(super) fn write_graph(subject: &Subject, bundle: &Bundle, report: &mut ImportReport) -> Result<()> {
    if !bundle.propositions.is_empty() {
        let added = subject.append_propositions(&bundle.propositions)?;
        report.note(added, "proposition", "propositions", "`graph/propositions.jsonl`");
        let known = bundle.propositions.len().saturating_sub(added);
        if known > 0 {
            report.skip(counted(known, "proposition", "propositions"), "already in this subject's graph");
        }
    }
    if !bundle.chains.is_empty() {
        let added = subject.append_chains(&bundle.chains)?;
        report.note(added, "reasoning chain", "reasoning chains", "`graph/chains.jsonl`");
        let known = bundle.chains.len().saturating_sub(added);
        if known > 0 {
            report.skip(
                counted(known, "reasoning chain", "reasoning chains"),
                "already in this subject's graph",
            );
        }
    }
    Ok(())
}

/// Add the record's curriculum map rows, subject curriculum and learner notes.
pub(super) fn merge_curriculum(
    subject: &Subject,
    bundle: &Bundle,
    source: Source,
    report: &mut ImportReport,
) -> Result<()> {
    let dir = subject.curriculum_dir();
    let current = subject.curriculum()?;
    if !bundle.map_rows.is_empty() {
        let known: Vec<String> = current
            .map_rows
            .iter()
            .map(|row| row.unit.trim().to_ascii_lowercase())
            .collect();
        let mut rows = Vec::new();
        let mut twice = 0usize;
        for row in &bundle.map_rows {
            if known.contains(&row[0].trim().to_ascii_lowercase()) {
                twice += 1;
                continue;
            }
            rows.push(markdown::row(&[
                markdown::cell(&row[0], 60),
                markdown::cell(&row[1], 60),
                markdown::cell(&row[2], 120),
                markdown::cell(&row[3], 120),
            ]));
        }
        let base = if current.map.trim().is_empty() {
            templates::curriculum_map(subject.title())
        } else {
            current.map.clone()
        };
        let (text, added) = markdown::append_rows(
            &base,
            &["Unit", "Depends on", "Learner outcome", "Evidence of use"],
            &rows,
        );
        // A run that adds no row leaves the file's bytes — and the page's fingerprint — alone.
        if text != base {
            paths::write_atomic_str(&dir.join("curriculum-map.md"), &text)?;
        }
        report.note(
            added,
            "curriculum unit",
            "curriculum units",
            "`curriculum/curriculum-map.md`",
        );
        if twice > 0 {
            report.skip(counted(twice, "curriculum unit", "curriculum units"), "already in the map");
        }
    }
    if let Some(imported) = &bundle.subject_curriculum {
        let pristine = current.subject.trim() == templates::subject_curriculum(subject.title()).trim();
        if pristine && !imported.trim().is_empty() {
            paths::write_atomic_str(&dir.join("subject-curriculum.md"), imported)?;
            report.note(
                1,
                "subject curriculum",
                "subject curricula",
                "the record's own `subject-curriculum.md`, written over the blank template",
            );
        } else if !imported.trim().is_empty() {
            report.skip(
                "the subject curriculum",
                "this subject's `subject-curriculum.md` has been written already",
            );
        }
    }
    if let Some(notes) = &bundle.learner_notes {
        let body = demote(notes);
        if !body.trim().is_empty() {
            let marker = source.marker();
            let block = format!("{marker}\n## Imported from {}\n\n{body}", source.label());
            let path = dir.join("learner-notes.md");
            let text = paths::read_or_empty(&path)?;
            let text = if text.trim().is_empty() {
                templates::learner_notes(subject.title())
            } else {
                text
            };
            let (text, added) = markdown::insert_after_title(&text, &marker, &block);
            if added {
                paths::write_atomic_str(&path, &text)?;
                report.say(
                    "the record's learner notes are appended to `curriculum/learner-notes.md` (self-reports, not evidence)"
                        .to_owned(),
                );
            } else {
                report.skip("the learner notes", "they were imported already");
            }
        }
    }
    Ok(())
}

/// Push every `##` heading one level down, so an appended note keeps the file's own outline.
fn demote(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        if line.trim_start().starts_with("## ") {
            out.push_str(&line.replacen("## ", "### ", 1));
        } else if line.trim_start().starts_with("# ") {
            out.push_str(&line.replacen("# ", "## ", 1));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out.trim_end().to_owned()
}

/// Take the record's learner profile, but only over a profile still blank.
pub(super) fn write_learner_profile(library: &Library, bundle: &Bundle, report: &mut ImportReport) -> Result<()> {
    let Some(profile) = &bundle.learner_profile else {
        return Ok(());
    };
    if profile.trim().is_empty() {
        return Ok(());
    }
    let current = library.learner_profile()?;
    if current.trim() == templates::LEARNER_PROFILE.trim() {
        library.save_learner_profile(profile)?;
        report.note(
            1,
            "learner profile",
            "learner profiles",
            "`learner-profile.md` was still the blank template",
        );
    } else {
        report.skip(
            "the learner profile",
            "`learner-profile.md` already has this learner's answers",
        );
    }
    Ok(())
}

/// Record the concepts in `progress.md`, and say there that an imported level is a claim to verify.
pub(super) fn write_progress(
    subject: &Subject,
    bundle: &Bundle,
    source: Source,
    report: &mut ImportReport,
) -> Result<()> {
    if bundle.concepts.is_empty() {
        report.skip("progress rows", "the record names no concepts to place");
        return Ok(());
    }
    let path = subject.curriculum_dir().join("progress.md");
    let text = paths::read_or_empty(&path)?;
    let base = if text.trim().is_empty() {
        templates::progress(subject.title())
    } else {
        text
    };
    let known: Vec<String> = markdown::rows(&base, "Concept")
        .into_iter()
        .filter_map(|row| row.first().cloned())
        .map(|name| name.trim().to_ascii_lowercase())
        .collect();
    let mut rows = Vec::new();
    let mut twice = 0usize;
    for concept in &bundle.concepts {
        if known.contains(&concept.name.trim().to_ascii_lowercase()) {
            twice += 1;
            continue;
        }
        rows.push(markdown::row(&[
            markdown::cell(&concept.name, 60),
            markdown::cell(&concept.status, 40),
            markdown::cell(&concept.evidence_summary, 120),
            markdown::cell(&concept.date, 12),
            markdown::cell(&concept.next, 80),
        ]));
    }
    let (text, added) = markdown::append_rows(
        &base,
        &["Concept", "Status", "Observed evidence", "Date", "Next action"],
        &rows,
    );
    let marker = source.marker();
    let block = format!(
        "{marker}\n## Imported mastery is unverified\n\n\
         Read on {today} from {origin}. The levels below came from {label}, not from Larry's own \
         questions: they are a **starting estimate the tutor re-checks** (SOCRATIC.md §3.2 — a level \
         is earned, never granted). Every entry the import recorded is `imported` and marked \
         `{evidence}`, so none of it can earn a raise; the first diagnostic or check is what moves a \
         level here. Nothing that was already in this subject was overwritten.",
        today = date::today(),
        origin = bundle.origin,
        label = source.label(),
        evidence = source.evidence_source(),
    );
    let (text, said) = markdown::insert_after_title(&text, &marker, &block);
    // A run that adds nothing leaves the file's bytes — and the page's fingerprint — alone.
    if text != base {
        paths::write_atomic_str(&path, &text)?;
    }
    if added > 0 {
        report.note(
            added,
            "progress row",
            "progress rows",
            "the concept evidence table, marked as imported and unverified",
        );
    }
    if twice > 0 {
        report.skip(counted(twice, "progress row", "progress rows"), "the concept is already in `progress.md`");
    }
    if !said {
        report.skip(
            "the note about imported levels",
            "the note is already in `progress.md`",
        );
    }
    Ok(())
}
