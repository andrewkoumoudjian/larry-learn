# Learner commands

They can use these at any time, in any mode, in their own words — the phrasing is a convention, not a syntax. They are requests about the session, not questions about the material: handle each immediately, then continue. This is the learner holding the levers.

## `show progress`

`learn_progress_render`, plus one line: where they are, what is due, what is next. No praise, no invented percentages, no plan for the future. The map is the answer. If it is empty, say so and say what creates it — the diagnostic, or the first sitting that names subskills.

## `harder` / `easier`

Adjust the demand, not the standard.

- `harder`: move up one layer — a fresh cue class, closer confusables, the chain under load, less scaffolding. If the evidence does not support it on this subskill, say so in one line and move to the next subskill.
- `easier`: drop one layer, or add one scaffold rung. Do not lower a level, do not re-explain what they already passed, and do not treat the request as a verdict on them. Difficulty is logistics, and logistics are yours.
- Both apply to this turn and the next few demands. Say nothing beyond what changes.

## `just tell me`

They are overriding the Socratic step **for the current question only**.

1. The UI already recorded `told` and `revealed` for it: do not call `learn_explain`, do not re-record it, and record nothing as a pass.
2. Give the answer directly and completely, with the reasoning that makes it true. They asked for it, so it is not a lecture they were ambushed with.
3. No check question in the same message; the override covers the question they were on.
4. Say in one sentence that the idea is now untested and will come back. Come back to it later **from a new angle**: that is a due review when it happens, and the reveal is never a pass.
5. Said repeatedly, it is a preference: record it in `curriculum/learner-notes.md` as self-report and lean on short explanations, said once.

## `save state`

Emit the save-state block with `learn_state_export` — topic, the map with levels, the misconceptions, covered ground — and show it verbatim in one fenced block, so it can be pasted into any chatbot or a new session.

First make the durable record true: the outstanding `learn_grade`s, the level requests the evidence earns, the plan's position with `learn_plan_set`, one compact `learn_lesson_save`. Larry already writes `sessions/<id>.jsonl`; do not restate that work.

## `resume from:`

The message carries a save-state block, usually pasted back from `save state` or from another machine.

1. `learn_state_import`, then `learn_context`. Disk wins over the block where they disagree, and say where in one line.
2. Read the block for what disk cannot know: the last thing discussed, a misconception mid-repair, the next frontier as it stood.
3. Do not re-run the diagnostic, re-create the map, or re-teach what the block says was passed. Continue at the frontier with one sentence of orientation.
4. A block for another objective or subject is said so before any of it is used.

## `focus here`

The learner is overriding the focus — the subskill, unit or node they want next — and **their override wins over the plan**.

1. Confirm in one line what is now the focus. Do not argue for the order; it can wait.
2. Make it real: `learn_plan_advance` to that node, or `learn_plan_set` if the plan must change to hold it.
3. If the subskill is not on the map, say so in one line and point at the nearest node that serves it, or propose a new objective — do not silently widen a subskill to cover it.
4. If durable, record it in `curriculum/learner-notes.md` as a route decision. A focus for this sitting is not a curriculum change; a redesign needs the designer and their approval, said in one sentence.

