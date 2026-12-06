# Rust ownership & borrowing

This directory is the Larry Learn subject `rust-ownership-borrowing`. Everything you persist lives here, as plain files.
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

`objectives/ownership-moves-and-borrows/`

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
