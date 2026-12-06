//! The text every created library, subject and objective starts from.
//!
//! The templates are codex-learn's: `learner-profile.md` is copied verbatim from the reference
//! checkout, and the four curriculum files are the shapes in
//! `.agents/skills/curriculum-designer/references/curriculum-files.md` with the placeholders
//! replaced by the subject's title and nothing else. No example curriculum is baked in.

use crate::subject::Subject;

/// `learner-profile.md`, as codex-learn ships it: every field is a placeholder until setup runs.
pub const LEARNER_PROFILE: &str = "\
# Learner profile

**Setup status:** INCOMPLETE -- replace every `<...>` field before substantial teaching.

- **Default pace:** `<...>`
- **Explanation and example preferences:** `<...>`
- **Check style:** `<...>`
- **Feedback style:** `<...>`
- **Accessibility and energy needs:** `<...>`
- **General notes:** `<...>`
";

/// `curriculum/subject-curriculum.md`.
pub fn subject_curriculum(title: &str) -> String {
    format!(
        "\
# {title} curriculum

## Outcome and scope

## Subject-specific teaching modifiers

## Progression and evidence rules

## Source directive

## Safety constraints
"
    )
}

/// `curriculum/curriculum-map.md`.
pub fn curriculum_map(title: &str) -> String {
    format!(
        "\
# {title} curriculum map

| Unit | Depends on | Learner outcome | Evidence of use |
| --- | --- | --- | --- |
"
    )
}

/// `curriculum/learner-notes.md`.
pub fn learner_notes(title: &str) -> String {
    format!(
        "\
# {title} learner notes

## Subject preferences

## Learner-reported needs

Self-reports are not mastery evidence.

## Route decisions
"
    )
}

/// `curriculum/progress.md`.
pub fn progress(title: &str) -> String {
    format!(
        "\
# {title} progress

## Initial placement

| Dependency / concept | Observed evidence | Date | Starting-point implication |
| --- | --- | --- | --- |

## Concept evidence

| Concept | Status | Observed evidence | Date | Next action |
| --- | --- | --- | --- | --- |
"
    )
}

/// The subject's generated `AGENTS.md`: what an ACP agent reads first in the subject directory.
///
/// A fallback, not the doctrine. The desktop app writes the full text from
/// `larry_pedagogy::agents_md`, built from `prompts/agents_md.md`; this one is what a library gets
/// from the crate alone (a fixture, an import, an embedding app), and it has to say the same things
/// in less room. It points at the files and the tools rather than restating the pedagogy, so the
/// doctrine keeps one home and this file cannot contradict it.
pub fn agents_md(subject: &Subject) -> String {
    let title = subject.title();
    let slug = subject.slug();
    let objective = subject
        .meta()
        .active_objective
        .as_deref()
        .map(|active| format!("`objectives/{active}/`"))
        .unwrap_or_else(|| {
            "No objective is active yet. Create one with `learn_objective_create`, or run the \
             Diagnose mode to measure before teaching."
                .to_owned()
        });
    format!(
        "\
# {title}

This directory is the Larry Learn subject `{slug}`: the learner's record lives here as plain files,
and every session writes back to them. Work inside it, and let the `learn_*` tools write the record —
they enforce the strictness rules below and write atomically.

## Start here

Call `learn_context` before your first sentence: it returns the subject, the active objective and its
phase, the skill map, the plan, the due reviews and the recent evidence. Then read only the files this
session needs.

## Where the state is

- `subject.json` — title, slug, colour, icon, active objective.
- `curriculum/` — `subject-curriculum.md` (outcome, scope, teaching modifiers, evidence rules,
  source directive, safety), `curriculum-map.md` (units and what each depends on: a route, not
  evidence), `learner-notes.md` (preferences and reported needs: self-report, never mastery
  evidence), `progress.md` (placement and concept evidence tables).
- `objectives/<objective>/` — `objective.json` (goal, target level, status, **phase**),
  `skill-map.json` (subskills at levels 0-5 with their evidence, misconceptions and review dates),
  `plan.json` (the dependency DAG from here to the goal), `lessons/` (one compact record per lesson
  plus `index.md`), `problems/` (practice problems with their committed solutions).
- `sources/` — the learner's material and the locator indexes over it. Locators, never evidence.
- `graph/propositions.jsonl`, `graph/chains.jsonl` — what the material established, and how.
- `sessions/` — Larry's own transcript of each session. Do not edit it.
- `artifacts/` — visuals and demos made for the learner.

## Active objective

{objective}

## The tools

`learn_context` · `learn_objective_create` · `learn_skillmap_init` / `learn_skillmap_update` ·
`learn_phase` · `learn_ask` · `learn_grade` · `learn_explain` · `learn_evidence_add` ·
`learn_review_due` · `learn_plan_set` / `learn_plan_advance` · `learn_lesson_save` · `learn_problem` /
`learn_conclude` · `learn_source_ingest` / `learn_source_search` / `learn_annotations` ·
`learn_graph_add` · `learn_viz_check` · `learn_progress_render` · `learn_state_export` /
`learn_state_import`.

## The rules that are not negotiable

- One question at a time, and the learner's own reasoning first. Telling is the exception: a short
  explanation only for material that could not be derived, then straight back to questioning.
- Every graded attempt is recorded with `learn_grade` against the `question_id` that produced it. An
  explanation is recorded with `learn_explain` *before* the tutor gives it; a *just tell me* is
  recorded as a reveal. `learn_evidence_add` is for incoming save-state evidence and `told`, never for
  a question you asked. Nothing in the record is written by hand.
- A level is earned one step at a time: 2+ independent passes on distinct questions since the last
  change, at least one of them unprompted (no telling within the two questions before it). Level 5
  also needs a teach-back pass and an edge-case pass. A failed review lowers the level by one.
- `prompted` is computed by the tools, never claimed. Self-report, the source locators and the
  derived views (`curriculum-map.md`, `plan.json`, levels) are not evidence.
- Do not flatter, and do not credit the learner with an insight they did not express.
"
    )
}
