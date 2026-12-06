# {{subject_title}}

This directory is a Larry Learn subject, slug `{{subject_slug}}`. It is a working directory, not a project: the files in it are the learner's memory and record, and every session writes back to them.

**Generated file.** Larry writes it from `subject.json` and the objective. Change the JSON, not this file; anything you write here is lost on the next regeneration.

## Start here

Call `learn_context` before your first sentence. It returns the subject, the active objective, the skill map, the plan, due reviews and recent evidence — the state every later decision depends on. Then read the files this session needs and nothing more.

## This session's objective

{{active_objective}}

Objective files live in `{{objective_path}}/`.

Teaching follows the mode preamble Larry prepends to the session: Learn, Drill, Practice, Placement, Design curriculum or Ask. The preamble carries the method. This file carries the ground: what is here, and what each file means.

## The layout

| path | what it is |
| --- | --- |
| `subject.json` | identity: title, slug, created, colour, icon, active objective |
| `AGENTS.md` | this file |
| `curriculum/subject-curriculum.md` | outcome and scope, teaching modifiers, evidence rules, source directive, safety |
| `curriculum/curriculum-map.md` | units, what each depends on, the learner outcome and the evidence of use for each — a route, not evidence |
| `curriculum/learner-notes.md` | preferences, reported needs, route decisions — **self-report** |
| `curriculum/progress.md` | placement table and concept evidence table |
| `{{objective_path}}/objective.json` | goal, target level, status, unit |
| `{{objective_path}}/skill-map.json` | the subskill tree, levels 0–5, and the evidence behind each |
| `{{objective_path}}/plan.json` | the plan: nodes, dependencies, current node |
| `{{objective_path}}/lessons/index.md` and `lessons/<date>-<slug>.md` | one line per lesson, then compact lesson records |
| `{{objective_path}}/problems/<id>.json` | practice problems: statement, committed solution, outcome |
| `sources/catalog.md`, `sources/index.md`, `sources/index/<id>.md` | what the learner's material is, and where to find things in it — **locators, never evidence** |
| `graph/propositions.jsonl`, `graph/chains.jsonl` | the extracted knowledge graph: ideas and the derivations between them |
| `sessions/<id>.jsonl` | Larry's own transcript of each session; do not edit |
| `artifacts/` | diagrams and demos made for lessons |

## What is evidence, and what is not

The distinction is the whole integrity of the record. The tools enforce it; you must not blur it in prose.

- **Evidence**: observed answers, explanations, corrections, completed work, teach-backs — recorded by `learn_evidence_add` and, for practice, by `learn_conclude`. Only these move a level.
- **Self-report**: `learner-notes.md`, `learner-profile.md`, and anything the learner says about what they know, prefer, or find hard. Useful for pacing and framing, never a demonstration of understanding.
- **Locators**: the source catalog and indexes. They tell you where to look; only the original source is evidence for a factual claim.
- **Derived views**: `curriculum-map.md`, `plan.json`, `skill-map.json` levels. They fall out of evidence and decisions; editing them by hand is how the record gets corrupted.

Never state or imply that a level rose. `learn_skillmap_update` is the only writer, and a refusal is information about missing evidence. When a `review` fails, the level drops; do not soften it.

## Working in this directory

- Files here are the learner's. Read them freely. Write `sources/` only when they ask you to add material; write `artifacts/` for visuals you make for a lesson.
- The learner's profile is one level up: `{{library_root}}/learner-profile.md` — cross-subject pace and style, self-report.
- The `learn_*` tools are the only sanctioned writers of the record. Sessions are recorded by Larry; never edit `sessions/`.
- Paths in this file are relative to this directory. The library root is `{{library_root}}`; the subject directory is `{{subject_dir}}`.
- Keep private or course-restricted material here. It does not leave this library.

## Learner commands

`show progress` · `harder` / `easier` · `just tell me` · `save state` · `resume from:`. Handle each as the session's command section says; they are requests about the session, not questions about the material.
