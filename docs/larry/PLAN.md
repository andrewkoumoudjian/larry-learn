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

## 1. Architecture (decided, revised: ACP)

```
┌──────────────────────── Larry Learn desktop (Rust, Rune) ────────────────────────┐
│ opencode-rune interface, copied wholesale, then modified freely and rebranded    │
│   session timeline · composer · question/permission docks · panels · settings    │
│ + Larry views: Library home · Subject dashboard · Lesson panel · Skill map ·     │
│   Curriculum map · Knowledge graph · learn-tool renderers · mode picker          │
├──────────────────────────────────────────────────────────────────────────────────┤
│ Backend seam: the opencode-server client is replaced or abstracted by an ACP backend │
│ crates/larry-acp       ACP client on the official `agent-client-protocol` SDK    │
│ crates/larry-mcp       in-app MCP server on `rmcp` (learn_* tools, learn_ask)     │
│ crates/larry-pedagogy  embedded doctrine + per-mode prompts + AGENTS.md template  │
│ crates/larry-library   the §3 files on disk: read model and atomic writers        │
└──────────────┬───────────────────────────────────────────────────────────────────┘
               │ ACP (stdio): initialize · session/new{cwd, mcpServers:[larry]} · session/prompt
┌──────────────▼──────────── any ACP agent = "agent provider" (like t3code) ───────┐
│ opencode (`opencode acp`) · Claude Code (claude-code-acp) · Codex (codex-acp) ·   │
│ Gemini CLI (--experimental-acp) · Mistral Vibe · … ; cwd = the subject directory  │
└───────────────────────────────────────────────────────────────────────────────────┘
```

* **Agent providers via ACP.** Larry is an ACP *client*, the same model t3code uses. opencode is one
  provider among several. The user picks a provider and model per session. Providers bring their own
  auth, models, file tools, compaction and subagents.
* **The pedagogy is Larry's, not the provider's.** It is injected three ways, each provider-agnostic:
  (1) the generated `AGENTS.md` in the subject dir (most agents read it); (2) a mode preamble
  (Learn/Drill/Practice/Placement/Design/Ask) prepended to the first prompt of each session, from
  `larry-pedagogy`; (3) the `larry` MCP server, passed in `session/new.mcpServers`, whose `learn_*` tools
  carry the rules. The strict level rules live in the tool, so they hold under any model.
* **Questions to the learner** use `learn_ask`, an MCP tool served by the app. The call blocks until the
  learner answers in Larry's question dock (multiple choice, free recall, confidence, thinking field), which
  is LearnHarness's question mechanic. ACP `session/request_permission` stays for tool permissions.
* **Persistence is plain files in the subject dir** (§3). Larry also stores each session transcript
  (ACP updates) under `<subject>/sessions/<id>.jsonl` so sessions survive provider restarts. It uses ACP
  `session/load` when the agent supports it, and replays the transcript into context when it doesn't.
* **UI:** keep opencode-rune's components (timeline, composer, docks, panels, settings, design system,
  motion) and repoint their data source at the ACP backend. Opencode-only surfaces (terminal, review, office,
  browser engine, worktrees) are hidden first and pruned later.
* **Use the official SDKs, never hand-rolled protocols:** `agent-client-protocol` (the Rust SDK Zed uses;
  model the integration on zed `crates/agent_servers` and `crates/acp_thread`) and `rmcp` (the official MCP
  Rust SDK). Both are async; each runs on its own background thread with its own executor, behind a sync,
  channel-based facade, so Rune UI code never touches async.
* opencode-rune conventions still apply: no automated tests, ≤800-line files, explicit state machines
  (AGENTS.md), and verification by building and rendering headless.

## 2. Pedagogy: the Larry method is Socratic by construction

**Binding spec: [`SOCRATIC.md`](SOCRATIC.md).** Larry is a Socratic tutor. Questions are the instrument and telling is
the exception, enforced in the tools and data, not only in prompts. LearnHarness (predict-before-teach,
reasoning-step granularity, the thinking field, plan DAG, knowledge graph) and codex-learn (persistent curriculum,
learner profile, lesson records, explanation only for underivable material) serve that method. Modes: Learn (default) ·
Review · Practice · Diagnose · Assess · Design curriculum · Ask (the guard). The table below is the phase overview;
where it differs from SOCRATIC.md, SOCRATIC.md wins.

| Phase | Source | What happens | Persisted to |
| --- | --- | --- | --- |
| Setup | codex-learn | Short learner-profile setup if blank | `<library>/learner-profile.md` |
| Measure | LearnHarness prober + socratic diagnostic | Break the objective into 4–10 subskills (two-level tree if broad). Run a 3–5 question diagnostic, or a 6–10 question placement for a curriculum with an unknown start. No teaching yet | `skill-map.json` (levels 0–5), `progress.md` placement table |
| Plan | LearnHarness planner | Dependency DAG from the current state to the goal; the learner can see and override it | `plan.json` (+ mermaid) |
| Teach | LearnHarness teacher + codex-learn + socratic | Genuinely new material gets a *short* explanation (explanation-first, codex-learn), then question-driven building (predict → explain → check). One question at a time. Wrong → a narrower question exposing the contradiction; explain directly only after 2–3 misses, then re-test from a new angle. Devil's advocate on right answers | evidence entries, lesson record |
| Evaluate | socratic (strict) | Levels are earned: raise only after 2+ independent checks, one of them unprompted recall. Level 5 needs an edge case plus teach-back. No flattery. **Enforced by the `learn_skillmap_update` MCP tool**, not just prompt doctrine | `skill-map.json` evidence |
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

## 3. Library on disk (contract shared by `larry-mcp` tools and `larry-library`)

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
    sessions/<id>.jsonl               Larry-side transcript of ACP updates per session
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
5 can teach it / handle edge cases. Raising a level goes one step at a time (starting levels come from placement through skill-map init) and requires at least 2 `pass` evidence entries
recorded *after* the last level change, with at least one `prompted:false` (unprompted recall).
Level 5 also requires a `teachback` pass and an edge-case pass. A `fail` on `review` lowers the level by 1.
Spaced review intervals by level: 1d, 2d, 4d, 7d, 14d, 30d.

## 4. Work breakdown (swarm, parallel)

| Worker | Owns | Deliverable |
| --- | --- | --- |
| A seam | docs/larry/BACKEND_SEAM.md (read-only otherwise) | Every touchpoint of the opencode server client and the proposed `Backend` seam for ACP |
| B acp | crates/larry-acp | ACP client, provider registry, a live example against `opencode acp` |
| C mcp | crates/larry-mcp | In-app MCP server (streamable HTTP on loopback) with the learn_* tools and a blocking learn_ask |
| D library | crates/larry-library | §3 read model and writers, evidence rules, ASCII skill map |
| E pedagogy | crates/larry-pedagogy | Doctrine, mode prompts, subagent briefs and the AGENTS.md template, embedded |
| F brand | apps/, crates/opencode-i18n, assets, docs/larry/BUILDING.md | Rebrand to Larry Learn, neutralise upstream updater and telemetry, Linux build plus headless screenshots |

Next wave: the ACP backend behind the seam, the Library home, the Subject dashboard, the lesson panel, the
question dock for learn_ask, learn_* tool renderers, the provider and mode picker, then the graph view and pruning.

## 5. Rules for every worker

* Shared checkout at `/home/drewclaw/larry-learn`. **Do not** commit, branch, push or reset git. Touch
  only the paths your task owns. The orchestrator commits.
* Disk is tight (about 24 GB free) and the machine has 4 cores and 15 GB RAM. Only the worker that owns the
  desktop build (F) builds `opencode-desktop`. The others check only their own crate, with
  `CARGO_TARGET_DIR=/home/drewclaw/larry-learn/target/<crate>`. Never use /tmp (a full tmpfs).
* The four `crates/larry-*` crates are already registered in the root Cargo.toml. Do not edit the root
  Cargo.toml; add dependencies only in your own crate's Cargo.toml, preferring versions already in Cargo.lock.
* Licensing: Larry Learn is AGPL-3.0 (derived from LearnHarness). Keep MIT notices for opencode-rune,
  Rune, codex-learn and janestreet/agent_skills in `THIRD_PARTY_NOTICES.md`.
* Never guess silently. When something is genuinely ambiguous, pick the option most consistent with this
  plan, and list it under "Decisions I made" in your final report.
* Final report: files created or changed, how you verified, what is unverified, and open questions.
