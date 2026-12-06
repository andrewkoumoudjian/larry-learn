# Larry Learn — master plan

Larry Learn is a fork of [LearnHarness](https://github.com/amosblomqvist/learnharness) reimplemented as a
native, GPU-rendered Rust desktop app on [Rune](https://github.com/anomalyco/rune). The application
shell is copied verbatim from [opencode-rune](https://github.com/anomalyco/opencode-rune) (imported at
`anomalyco/opencode-rune@a997e30`). It adds the curriculum layer and persistent learning files from
[codex-learn](https://github.com/carterj-c/codex-learn), and it builds the
[Jane Street socratic-tutor](https://github.com/janestreet/agent_skills/blob/master/socratic-tutor/SKILL.md)
doctrine into the app (skill map, strict evidence, spaced review, mastery).

Read-only reference checkouts live at `/home/drewclaw/larry-learn-refs/` (`learnharness`, `codex-learn`,
`opencode-rune`, `rune`, `rune.recipes`, `socratic-SKILL.md`).

## 1. Architecture (decided)

```
┌──────────────────────── Larry Learn desktop (Rust, Rune) ────────────────────────┐
│ opencode-rune shell (verbatim, rebranded)                                        │
│   session timeline · composer · question/permission docks · panels · settings    │
│ + Larry features: Library home · Subject dashboard · Lesson panel · Skill map    │
│   · Curriculum map · Knowledge graph · Learn-tool renderers · New-session modes  │
│ + crates/larry-library  (pure Rust: library/subject/objective files, read model) │
└───────────────┬──────────────────────────────────────────────────────────────────┘
                │ HTTP/SSE (existing opencode client, unchanged)
┌───────────────▼──────────────── opencode sidecar (spawned by the app) ───────────┐
│ OPENCODE_CONFIG_DIR = <app data>/pack/<version>   ← the Larry "learning pack"     │
│   agents: teacher (primary), prober, practitioner, socratic, curriculum-designer, │
│           lesson-researcher, source-indexer, graph-extractor                      │
│   skills: teach, socratic-tutor, curriculum, curriculum-designer,                 │
│           curriculum-sources, practice                                            │
│   commands: /teach /drill /practice /placement /design-curriculum /progress ...   │
│   plugin tools: learn_* (evidence-gated skill map, plan DAG, lessons, graph ...)  │
│   cwd = the subject directory (an opencode "project")                             │
└───────────────────────────────────────────────────────────────────────────────────┘
```

* **Agent runtime = opencode**, not a reimplementation of LearnHarness's Pi runtime. We get
  providers, tools, subagents, MCP, compaction, permissions and the built-in `question` tool for free.
  LearnHarness's quiz/probe/recall docks map onto opencode's `question` tool, which opencode-rune
  already renders and answers.
* **The pedagogy lives in the pack** (`pack/`, plain Markdown + one TypeScript opencode plugin). The
  desktop app embeds it and extracts it to `<app data>/pack/<version>/`, then spawns its own sidecar
  with `OPENCODE_CONFIG_DIR` pointing there. This keeps the user's normal opencode config untouched.
* **Persistent learning state is plain files in the subject directory** (see §3). The agents write them
  through the `learn_*` tools, and the app reads them through `crates/larry-library` and re-renders when
  they change. No database.
* **The UI is the opencode-rune shell plus Larry layers.** Follow opencode-rune's progressive disclosure:
  Psychoscript JS plugins in `plugins/` first, then Rust `features/larry-*` crates, with
  `crates/larry-library` underneath. Existing opencode-rune conventions apply: no automated tests,
  ≤800-line files, `scripts/guardrails.sh`, and no cross-feature dependencies.

## 2. Pedagogy (one doctrine, three sources)

| Phase | Source | What happens | Persisted to |
| --- | --- | --- | --- |
| Setup | codex-learn | Short learner-profile setup if blank | `<library>/learner-profile.md` |
| Measure | LearnHarness prober + socratic diagnostic | Break the objective into 4–10 subskills (two-level tree if broad). Run a 3–5 question diagnostic, or a 6–10 question placement for a curriculum with an unknown start. No teaching yet | `skill-map.json` (levels 0–5), `progress.md` placement table |
| Plan | LearnHarness planner | Dependency DAG from the current state to the goal; the learner can see and override it | `plan.json` (+ mermaid) |
| Teach | LearnHarness teacher + codex-learn + socratic | Genuinely new material gets a *short* explanation (explanation-first, codex-learn), then question-driven building (predict → explain → check). One question at a time. Wrong → a narrower question exposing the contradiction; explain directly only after 2–3 misses, then re-test from a new angle. Devil's advocate on right answers | evidence entries, lesson record |
| Evaluate | socratic (strict) | Levels are earned: raise only after 2+ independent checks, one of them unprompted recall. Level 5 needs an edge case plus teach-back. No flattery. **Enforced by the `learn_skillmap_update` tool**, not just prompt doctrine | `skill-map.json` evidence |
| Review | socratic | Spaced review: re-test earlier subskills unannounced; a failure lowers the level | `next_review` per subskill |
| Practice | LearnHarness practitioner | Varied problems where the needed idea is not named first. The solution is committed before the attempt (`learn_problem`) and revealed on `learn_conclude` | evidence, lesson record |
| Master | socratic | When every subskill reaches its target (default 4), a final mixed assessment with one question per subskill and one integrative problem | `progress.md`, final map |
| Carry forward | LearnHarness graph + codex-learn lessons | Propositions and reasoning chains are extracted after a lesson; compact lesson records go into a per-objective index | `graph/*.jsonl`, `lessons/` |

Learner commands available at any time (slash commands plus doctrine): `show progress`,
`harder`/`easier`, `just tell me`, `save state`, `resume from:`.

Modes (chosen when starting a session; each is an opencode agent or command):
**Learn** (teacher, default) · **Drill** (socratic, mastery) · **Practice** (practitioner) ·
**Placement** (prober) · **Design curriculum** (curriculum-designer, approval-gated) · **Ask**
(plain side questions, no tutoring loop: the socratic guard).

## 3. Library on disk (contract shared by the pack and `larry-library`)

```
<library root>/                       default ~/LarryLearn (setting: larry.libraryRoot)
  learner-profile.md                  global pace/explanation/check/feedback prefs (codex-learn)
  library.json                        { "version": 1, "subjects": ["<slug>", ...] }  (order only)
  <subject-slug>/                     ONE opencode project directory = one class/subject
    subject.json                      { "version":1, "title", "slug", "created", "color", "icon", "active_objective" }
    AGENTS.md                         generated subject context for opencode (points at the files below)
    curriculum/
      subject-curriculum.md           outcome/scope, teaching modifiers, evidence rules, source directive, safety
      curriculum-map.md               | Unit | Depends on | Learner outcome | Evidence of use |
      learner-notes.md                preferences, learner-reported needs (NOT evidence), route decisions
      progress.md                     placement table + concept evidence table
    objectives/<objective-slug>/      ONE learning objective / project inside the subject
      objective.json                  { "version":1, "title", "slug", "goal", "target_level":4, "status":"active|mastered|paused", "created", "unit" }
      skill-map.json                  see §3.1
      plan.json                       { "version":1, "nodes":[{"id","label","subskill","deps":[...],"state":"todo|current|done"}], "updated" }
      lessons/index.md                one line per lesson record
      lessons/<YYYY-MM-DD>-<slug>.md  compact lesson record (what was taught, evidence, misconceptions, next)
      problems/<id>.json              practice problems: statement, committed solution, outcome
    sources/                          learner materials + catalog.md + index.md (locators only)
    graph/propositions.jsonl          {"id","text","sources":[...],"created"}
    graph/chains.jsonl                {"id","premises":[ids],"conclusion":id,"sources":[...]}
    artifacts/                        visuals/demos the teacher made
```

### 3.1 `skill-map.json`

```json
{
  "version": 1,
  "topic": "Rust ownership",
  "target_level": 4,
  "subskills": [
    {
      "id": "moves", "name": "Move semantics", "parent": null, "level": 3,
      "evidence": [
        {"at": "2026-12-05T21:00:00Z", "kind": "diagnostic|check|recall|review|practice|assessment|teachback",
         "result": "pass|partial|fail", "prompted": true, "note": "…", "session": "ses_…"}
      ],
      "last_reviewed": "2026-12-05", "next_review": "2026-12-08"
    }
  ],
  "updated": "2026-12-05T21:00:00Z"
}
```

Levels: 0 unaware · 1 heard of it · 2 can follow along · 3 can do with help · 4 can do independently ·
5 can teach it / handle edge cases. Raising a level requires at least 2 `pass` evidence entries
recorded *after* the last level change, with at least one `prompted:false` (unprompted recall).
Level 5 also requires a `teachback` pass and an edge-case pass. A `fail` on `review` lowers the level by 1.
Spaced review intervals by level: 1d, 2d, 4d, 7d, 14d, 30d.

## 4. Work breakdown

Phase 1 runs in parallel:
* **W0 build** — toolchain 1.99.1, a Linux `dev-fast` build of the desktop, a headless render recipe,
  and `docs/larry/BUILDING.md`.
* **W1 pack** — `pack/` (agents, skills, commands, `plugin/larry.ts` with the `learn_*` tools,
  `PEDAGOGY.md`), verified against opencode 1.19.6.
* **W2 library** — `crates/larry-library` (the §3 contract: scaffold, read model, validation,
  embedded-pack installer).
* **W3 guide** — `docs/larry/EXTENSION_GUIDE.md`: exact extension points in the shell (views, features,
  plugins, tool-part rendering, sidecar env/spawn) and every branding, updater and telemetry touchpoint.

Phase 2 (after Phase 1 is reviewed): rebrand and neutralise the upstream updater and telemetry; spawn the
sidecar with the pack; Library home and Subject dashboard; Lesson panel (skill map and plan above the
composer); `learn_*` tool-part renderers; new-session mode picker; Curriculum map view.

Phase 3: knowledge-graph view, sources import, practice polish, packaging (AppImage), prune unused
upstream features (office, browser engine, egg …).

## 5. Rules for every worker

* Shared checkout at `/home/drewclaw/larry-learn`. **Do not** commit, branch, push or reset git. Touch
  only the paths your task owns. The orchestrator commits.
* Disk is tight (about 23 GB free) and the machine has 4 cores and 15 GB RAM. Only W0 or a task that says
  so builds `opencode-desktop`. Others build small crates with their own `CARGO_TARGET_DIR` as told.
* Licensing: Larry Learn is AGPL-3.0 (derived from LearnHarness). Keep MIT notices for opencode-rune,
  Rune, codex-learn and janestreet/agent_skills in `THIRD_PARTY_NOTICES.md`.
* Never guess silently. When something is genuinely ambiguous, pick the option most consistent with this
  plan, and list it under "Decisions I made" in your final report.
* Final report: files created or changed, how you verified, what is unverified, and open questions.
