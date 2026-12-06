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
/// It points at the files rather than restating the pedagogy, so the doctrine has one home
/// (`larry-pedagogy`) and this file cannot drift from it.
pub fn agents_md(subject: &Subject) -> String {
    let title = subject.title();
    let slug = subject.slug();
    let objective = subject
        .meta()
        .active_objective
        .as_deref()
        .map(|active| format!("`objectives/{active}/`"))
        .unwrap_or_else(|| "none chosen yet".to_owned());
    format!(
        "\
# {title}

This directory is the Larry Learn subject `{slug}`. Everything you persist lives here, as plain files.
Work in this directory; do not write outside it.

## Where the state is

- `curriculum/subject-curriculum.md` — outcome and scope, teaching modifiers, evidence rules, source directive, safety.
- `curriculum/curriculum-map.md` — units, what they depend on, the learner outcome, and the evidence of use.
- `curriculum/learner-notes.md` — preferences and learner-reported needs. These are not mastery evidence.
- `curriculum/progress.md` — placement table and concept evidence table.
- `objectives/<objective>/objective.json` — the goal and target level.
- `objectives/<objective>/skill-map.json` — subskills at levels 0-5 with their evidence and review dates.
- `objectives/<objective>/plan.json` — the dependency DAG from the current state to the goal.
- `objectives/<objective>/lessons/` — one compact record per lesson, and `index.md` over them.
- `objectives/<objective>/problems/` — practice problems with their committed solutions.
- `sources/` — learner materials and locator indexes. Never paste source text into the lesson state.
- `graph/propositions.jsonl`, `graph/chains.jsonl` — what the material established, and how.
- `sessions/` — Larry's own transcript. Do not edit it.
- `artifacts/` — visuals and demos made for the learner.

## Active objective

{objective}

## The rules that are not negotiable

- One question at a time, and always the learner's own reasoning first.
- A level is earned: 2+ independent passes since the last change, at least one unprompted. Level 5
  also needs a teach-back pass and an edge-case pass. A failed review lowers the level by one.
- Record every check through the `learn_*` MCP tools, never by editing the JSON by hand: they enforce
  the rules above and write the files atomically.
- Do not flatter, and do not attribute to the learner any insight they did not express.
- Short explanations only for genuinely new material, then straight back to questioning.

<!-- TODO(larry-pedagogy): the doctrine, mode preambles and subagent briefs are owned by
crates/larry-pedagogy; replace this skeleton's padding with its generated text. -->
"
    )
}
