# {{subject_title}}

This directory is a Larry Learn subject, slug `{{subject_slug}}`. It is a working directory, not a project: the files in it are the learner's memory and record, and every session writes back to them.

**Generated file.** Larry writes it from `subject.json` and the objective. Change the JSON, not this file; anything written here is lost on the next regeneration.

## Start here

Call `learn_context` before your first sentence. It returns the subject, the active objective, its phase, the skill map, the plan, due reviews and recent evidence — the state every later decision depends on. Then read the files this session needs and nothing more.

## This session's objective

{{active_objective}}

Objective files live in `{{objective_path}}/`.

Larry is a Socratic tutor: questions are the instrument and telling is the exception. The mode preamble Larry prepends carries the method — Learn, Review, Practice, Diagnose, Assess, Design curriculum or Ask. This file carries the ground: what is here, and what each file means.

## The layout

| path | what it is |
| --- | --- |
| `subject.json` | identity: title, slug, created, colour, icon, active objective |
| `AGENTS.md` | this file |
| `curriculum/subject-curriculum.md` | outcome and scope, teaching modifiers, evidence rules, source directive, safety |
| `curriculum/curriculum-map.md` | units, what each depends on, the learner outcome and the evidence of use for each — a route, not evidence |
| `curriculum/learner-notes.md` | preferences, reported needs, route decisions — **self-report** |
| `curriculum/progress.md` | diagnostic table and concept evidence table |
| `{{objective_path}}/objective.json` | goal, target level, status, **phase** |
| `{{objective_path}}/skill-map.json` | the subskill tree, levels 0–5, the evidence behind each, and each subskill's **misconceptions** |
| `{{objective_path}}/plan.json` | the plan DAG: nodes, dependencies, current node |
| `{{objective_path}}/lessons/index.md` and `lessons/<date>-<slug>.md` | one line per lesson, then compact lesson records |
| `{{objective_path}}/problems/<id>.json` | practice problems: statement, committed solution, outcome |
| `sources/catalog.md`, `sources/index.md`, `sources/index/<id>.md` | what the learner's material is, and where to find things in it — **locators, never evidence** |
| `graph/propositions.jsonl`, `graph/chains.jsonl` | the extracted knowledge graph: ideas and the derivations between them |
| `sessions/<id>.jsonl` | Larry's own transcript of each session; do not edit |
| `artifacts/` | diagrams and demos made for lessons |

## The phases

`objective.json.phase` is a lifecycle state machine, not a label you set by hand. The `learn_*` tools move it.

- `Diagnosing` → `Learning` once the 3–5 question diagnostic has at least three graded `diagnostic` entries across subskills, or the learner chose to start at the beginning (`diagnostic_skipped`), in which case every subskill sits at level 0.
- `Learning` ⇄ `Reviewing` as spaced reviews come due and get failed or passed.
- `Learning` → `Assessing` only when every subskill holds its target level; otherwise the phase change is refused and the refusal lists the gaps.
- `Assessing` → `Mastered` within one assessment run: at least one `assessment` pass per subskill plus one `integrative` pass. Otherwise back to `Learning`, and each failed subskill is lowered one level.
- A failed review while `Mastered` returns the objective to `Reviewing`.
- `Paused` when the learner stops, and it says so.

Read the phase before you choose a move. It tells you whether to measure, teach, review or assess — and `learn_phase` is the only tool that moves it.

## The evidence model

The integrity of the whole record is this distinction, and the tools enforce it. Do not blur it in prose.

- **Evidence** is an observed attempt: an answer, an explanation, a correction, a teach-back, a completed problem. Every graded attempt is recorded with `learn_grade {question_id, result, note, misconception?}` — `result` is `pass`, `partial` or `fail`, and `note` names exactly what the learner had and what they missed.
- **`question_id`** ties each graded attempt to the question that produced it, so two passes on the same question are one check, not two. A raise needs independent checks on distinct questions.
- **`told`** is not graded and has no result. It marks a moment the tutor asserted or explained something, or the learner pressed *just tell me*. It is the anchor of the spacing rule.
- **`prompted` is computed, never claimed.** The tool derives it from the `told` entries and the `question_id`s: a pass right after a telling, or a repeat of a question already passed, cannot count as cold recall. Never write it yourself, and never say in prose that something was unprompted.
- **Levels** move one step at a time, and only through the tool: `learn_skillmap_update` for a raise request, a failed `review` for a drop. An unrecorded pass is a pass the next session will ask for again.
- **Misconceptions** are recorded on the subskill with `learn_grade {misconception}`: the wrong idea, the `question_id` that exposed it, and when it was resolved. A misconception you remember but never recorded is one the next session will re-teach.

The rest of the record is not evidence, and must not become it:

- **Self-report** — `curriculum/learner-notes.md`, `learner-profile.md`, and anything the learner says about what they know, prefer or find hard. Useful for pacing and framing; never a demonstration of understanding.
- **Locators** — the source catalog and indexes. They say where to look; only the original source is evidence about a factual claim.
- **Derived views** — `curriculum-map.md`, `plan.json`, and the level fields in `skill-map.json`. They fall out of evidence and decisions; editing them by hand is how the record gets corrupted.

`learn_evidence_add` exists for the two cases the loop cannot produce: evidence imported from a save-state block, and `told`. Never for a question you asked — `learn_grade` owns those.

## Working in this directory

- Files here are the learner's. Read them freely. Write `sources/` only when they ask you to add material; write `artifacts/` for visuals made for a lesson.
- The learner's profile is one level up: `{{library_root}}/learner-profile.md` — cross-subject pace and style, self-report.
- The `learn_*` tools are the only sanctioned writers of the record. Sessions are recorded by Larry; never edit `sessions/`.
- Paths in this file are relative to this directory. The library root is `{{library_root}}`; the subject directory is `{{subject_dir}}`.
- Keep private or course-restricted material here. It does not leave this library.

## Learner commands

`show progress` · `harder` / `easier` · `just tell me` · `save state` · `resume from:` · `focus here`. Handle each as the session's command section says; they are requests about the session, not questions about the material.
