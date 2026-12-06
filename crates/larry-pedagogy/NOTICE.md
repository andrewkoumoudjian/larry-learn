# Larry Learn — pedagogy provenance

The text in `prompts/` is Larry's own. Its doctrine is derived from three projects: their material
was read, ported and merged into one method rather than copied, and the sentences were rewritten for
a single register and a single tool vocabulary. Line-by-line provenance is therefore not meaningful;
the sources that shaped each file are listed below. This crate is `AGPL-3.0-only`, like the rest of
Larry Learn.

## LearnHarness — AGPL-3.0

<https://github.com/amosblomqvist/learnharness> · GNU Affero General Public License v3.0

The largest source. Its prompt fragments and theory informed `prompts/doctrine.md`,
`prompts/modes/{learn,review,practice,diagnose,ask}.md`, `prompts/commands.md` and
`prompts/subagents/graph_extractor.md`:

- `src/agent/prompts/**` — the shared fragments (voice, accuracy, mental model, question tools,
  confidence, learner files, formatting), the prober, the teacher's method, planning, teaching,
  predictions and question principles, practice, and the side-chat base and style;
- `src/agent/system-prompt.md` and `docs/teaching-methodology.md` — the method, the two knowledge
  states, the click, and the minimal tree;
- `src/agent/subagents/` — the extraction doctrine for propositions and reasoning chains.

Larry Learn's own crates are `AGPL-3.0-only`, so the derived text stays under the same terms as
LearnHarness. The full licence text of each is at the repository root: `LICENSE-AGPL` holds the GNU
Affero General Public License v3.0, verbatim as published, and `LICENSE` holds the MIT licence that
covers the code this fork started from (see the root `NOTICE` for which files are which).

## codex-learn — MIT

<https://github.com/carterj-c/codex-learn> · MIT License, Copyright (c) 2026 carterj-c

The curriculum and record layer. Its skills, subagents and templates informed
`prompts/agents_md.md`, `prompts/modes/{diagnose,design_curriculum}.md`,
`prompts/subagents/{lesson_researcher,source_indexer,curriculum_designer}.md`, `prompts/commands.md`
and the evidence/self-report split in the doctrine:

- `.agents/skills/{teach,curriculum,curriculum-designer,curriculum-sources}/**` — explanation-first
  teaching, the placement rules, the approval-gated designer, and the source catalog and index;
- `.claude/agents/*.md` — the researcher, indexer and designer briefs;
- `learner-profile.md` — the learner-profile setup and what belongs in it;
- `lessons/README.md` and `curricula/README.md` — the lesson record and the curriculum file shapes.

## janestreet/agent_skills (socratic-tutor) — MIT

<https://github.com/janestreet/agent_skills/blob/master/socratic-tutor/SKILL.md> · MIT License

The method itself: its skill is the frame of the doctrine, and informed
`prompts/doctrine.md`, `prompts/modes/{learn,review,assess,ask}.md` and `prompts/commands.md`:

- the skill map at levels 0–5 and its ASCII rendering;
- one question at a time, strict evaluation, and no flattery;
- spaced review, mastery and the final mixed assessment;
- the learner commands (`show progress`, `harder` / `easier`, `just tell me`, `save state`,
  `resume from:`);
- the guard against starting a tutoring loop for a one-off question.

## Provider names

Claude Code, Codex, opencode, Gemini CLI and Mistral Vibe are named in the documentation only, as
examples of ACP agent providers. No code or text is taken from them, and each name belongs to its
owner.
