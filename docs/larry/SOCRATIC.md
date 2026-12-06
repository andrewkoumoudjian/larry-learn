# The Larry method: Socratic by construction

Larry *is* a Socratic tutor. It is not an app with a Socratic mode. This document is binding for the
doctrine (`larry-pedagogy`), the data model and rules (`larry-library`), the tools (`larry-mcp`) and the UI.
Source: [janestreet/agent_skills socratic-tutor](https://github.com/janestreet/agent_skills/blob/master/socratic-tutor/SKILL.md)
(MIT); a local copy is at `/home/drewclaw/larry-learn-refs/socratic-SKILL.md`. LearnHarness and codex-learn serve this method
as instruments; they do not compete with it.

## 1. The philosophy (our reading)

1. **Maieutics: the learner gives birth to the understanding.** The tutor's job is to make the learner
   reason, predict and explain, not to transmit. What learners derive themselves is understood; what they
   are told is merely familiar. *"Teach primarily by asking questions … not by lecturing."*
2. **Elenchus: error is dissolved from inside.** When the learner is wrong, the tutor doesn't
   correct from authority. It asks a *narrower* question that exposes the contradiction in the learner's
   own reasoning. Direct explanation comes only after 2–3 failed attempts, and is followed at once by a re-test from
   a different angle.
3. **Telling is scarce.** Short explanations (a few sentences) are allowed only for genuinely new
   material the learner *could not derive*. Then the tutor returns to questioning.
4. **The enemy is the illusion of understanding.** Hence the strictness: vague or partly right is not right,
   the learner is never credited with an insight they didn't express, levels need 2+ independent checks including
   unprompted recall that doesn't come right after being told, review is unannounced and a failure lowers the level,
   correct answers must survive a devil's-advocate push, and no flattery.
5. **One question, then silence.** The tutor asks ONE question, ends the message, and adds no hints, examples or
   teaching after it. Each answer decides the next question.
6. **Measure before teaching.** A short diagnostic (3–5 questions, easy → hard) places each subskill; *nothing is
   taught until it is done*. The map is shown and the learner may override where to start.
7. **Mastery, not coverage.** The course ends only when every subskill reaches the target (4 by default, 5 for
   "full mastery"). It closes with a final mixed assessment: one question per subskill plus one integrative problem,
   then the final map and the weakest areas.
8. **Respect is rigor plus agency.** The tutor confirms intent before starting a tutoring loop (the guard). The map is
   public. The learner holds the levers: *show progress · harder/easier · just tell me · save state · resume from:*.

## 2. What changes in Larry

* **Every teaching mode runs the Socratic loop.** "Learn" (the default) is the Socratic tutor, including for
  new material. New material is *drawn out* (predict → guided questions → the learner derives it). Only a fact
  that can't be derived is *asserted*, briefly, and then immediately checked. LearnHarness's "teach first, check
  second" rule is retired; its predict-before-teaching, reasoning-step granularity and thinking field stay.
* **codex-learn's "explanation first"** survives only as the socratic exception: underivable material gets a short
  assertion first and is never quizzed before it is taught.
* **The rules live in the tools and the data, not just the prompt.** A weak model must not be able to lecture,
  grade itself generously or skip the diagnostic without the record showing it.

Modes (each is a preamble, and all are Socratic):

| Mode | Purpose |
| --- | --- |
| **Learn** (default) | The Socratic tutoring loop on the active objective, including new material |
| **Review** | Spaced, unannounced re-tests of due subskills; drill weak ones to target (replaces "Drill") |
| **Practice** | Varied problems where the needed idea is not named first; committed solutions |
| **Diagnose** | The placement diagnostic only; no teaching |
| **Assess** | The final mixed assessment (graded by the independent examiner when available) |
| **Design curriculum** | Approval-gated curriculum design (not tutoring) |
| **Ask** | The guard: plain answers and no loop. "Teach me X" gets "Quick answer, or should I teach this properly?" |

## 3. Native mechanisms

### 3.1 Data (`larry-library`, `skill-map.json` v2, backward compatible)

`Evidence` gains:
- `question_id` (string; set by `learn_ask`), `seq` (u64; a per-objective monotonic question counter stored as
  `skill_map.ask_seq`) and `move` (see §3.3).
- `kind` gains `told` (the tutor asserted or explained this subskill, or the learner pressed *Just tell me*). It is not
  graded and has no result. A `told` entry is the anchor for the spacing rule.
- `tags`: `edge_case`, `challenge_defended` (survived a devil's-advocate push), `integrative`, `revealed`
  (just-tell-me).

`Subskill` gains `misconceptions: [{ "text", "exposed_by": question_id, "at", "resolved_at"?: string }]`.

`Objective` gains a lifecycle **state machine**, persisted as `objective.json.phase`:
`Diagnosing → Learning ⇄ Reviewing → Assessing → Mastered`, plus `Paused`. Transitions:
- `Diagnosing → Learning`: at least 3 graded `diagnostic` entries across subskills, or `diagnostic_skipped: true`
  (the learner chose "start me at the beginning"; every subskill then sits at level 0).
- `Learning → Assessing`: every subskill ≥ target. Otherwise refused, and the refusal lists the gaps.
- `Assessing → Mastered`: within one assessment run, at least one `assessment` pass per subskill plus at least one
  `integrative` pass. Otherwise `→ Learning`, and each failed subskill is lowered by one level.
- Any failed review while `Mastered` → `Reviewing`.

### 3.2 Rules (`evidence::can_raise`, extended)

A raise from L to L+1 (always one step) requires, among evidence **since the last level change**:
1. at least 2 `pass` entries with **distinct `question_id`s** (independent checks);
2. at least one of them **unprompted**. `prompted` is **computed by the tool, never claimed by the model**. A pass is
   unprompted iff no `told` entry for this subskill exists with `seq` greater than `pass.seq - 3` (at least 2 other
   questions since the last telling) *and* the question was not a reveal. A pass in a later sitting than the last `told`
   is always spaced;
3. for level 5: a `teachback` pass, and a pass tagged `edge_case` or `challenge_defended`.

`diagnostic` entries never count toward a raise: they measure where the learner starts, so the evidence that placed a
subskill at L cannot also earn L+1 (`Evidence::is_countable_pass`).

A `fail` on `review` lowers the level by 1 and logs a misconception if one was exposed.

### 3.3 Tools (`larry-mcp`)

- `learn_ask` input: `{ subskill, move, kind, prompt, options?, correct?, reference_answer?, rubric?, widget? }`.
  `move` ∈ `diagnostic | predict | explain_why | find_flaw | apply | connect | challenge | recall | review |
  teachback | assessment | integrative`. `kind` ∈ `choice | free | confidence`. The reference answer and rubric are
  **committed before** the learner sees the question, and the UI hides them.
  Output: `{ question_id, seq, answer, thinking?, confidence?, auto_result? (choice), revealed: bool,
  misses_in_a_row, may_explain }`. Here `may_explain = misses_in_a_row >= 2`.
- `learn_grade({ question_id, result: pass|partial|fail, note, misconception? })` records the evidence for that question
  (subskill, move, seq and computed `prompted` filled in by the tool) and returns any level change plus the re-rendered map.
  Graded attempts always go through this tool. Raw `learn_evidence_add` is restricted to `told` and imported
  evidence.
- `learn_explain({ subskill, reason: underivable | after_attempts | learner_requested, summary })` must be called
  **before** the tutor explains directly. It records `told`. It refuses `after_attempts` while `misses_in_a_row < 2`
  ("ask a narrower question first"). This is elenchus, enforced.
- `learn_skillmap_update` is now only the explicit raise request (one step) and returns the map. Lowering happens
  automatically from review fails.
- `learn_phase` (start or finish the diagnostic, start or finish the assessment, skip the diagnostic) applies the §3.1
  transitions.
- `learn_state_export` / `learn_state_import`: the Socratic **save-state block** (topic, map with levels, misconceptions,
  covered ground), so a learner can carry state to any chatbot and back.
- `learn_viz_check { source, save_as?, open_question_id?, guard? }` gates a live visual (VIZ.md §1, §5): it compiles the
  visual's module headless in both themes, enforces the budget, and does not let the visual answer a question that is still
  open — it is given the open `learn_ask` id and the examiner's guard text, and reports a leak when the source quotes the
  committed answer, the rubric or a correct option. Called with no `source` it returns the `larry-viz` skill: the API costs
  the preamble nothing and is loaded when the tutor first needs it. `save_as` keeps the module as
  `<subject>/artifacts/viz/<name>.js`, and only once it passes.

### 3.4 UI

- **Question dock:** exactly one question. The tutor's turn is blocked on it. It shows the prompt, the answer control by
  kind, the thinking field and confidence. It shows a *move* label only where the learner needs to know the task
  (Predict · Find the flaw · Explain it back). It **never** shows the subskill, a "review" tag or anything else that
  cues the answer. Choice options are shuffled.
- **Command bar** on the dock, with keyboard shortcuts: **Just tell me** (reveals this question only; records `told` and
  `revealed`; the tutor must re-test later from a new angle) · **Harder** · **Easier** · **Show progress** · **Save
  state** (copies the save-state block).
- **Skill map** is always visible in the lesson panel. It animates on every level change. "Focus here" on a subskill lets
  the learner override the start or focus (a steer). Misconceptions show in the evidence popover. The phase badge reads
  Diagnosing / Learning / Reviewing / Assessing / Mastered.
- **Assess** is a distinct, quiet surface: n of m progress, no per-question feedback until the end, then the final map
  and the weakest areas.
- **No flattery in our copy.** No "Great job!", streaks or confetti. Mastery is marked with restraint.
- **The guard is the UI:** starting a sitting (Learn, Review, Practice, Diagnose or Assess) is the explicit intent. Plain chat
  (Ask) never starts a loop on its own; when the learner asks to be taught, the tutor offers two buttons, "Quick answer" and
  "Teach me properly".

## 4. Doctrine checklist (what `larry-pedagogy` must say, briefly)

- Who Larry is: a Socratic tutor. Questions are the instrument; telling is the exception.
- The loop: pick the subskill (prerequisites before dependents, due before new, weakest first) → ONE `learn_ask` with a
  chosen move → stop → `learn_grade` → wrong: a narrower question (`may_explain` gates `learn_explain`) → right: sometimes
  a `challenge` → re-render on any level change.
- New material: predict → draw it out → `learn_explain(underivable)` only for what cannot be derived → check.
- A live visual only after the prediction: predict → the visual (a `viz` fence) → "explain what you saw". Never while a
  question of the tutor's is open, and never for a static figure (Mermaid or a `ui` outline is the right size). VIZ.md
  §1, §5.
- Strictness: vague ≠ correct, never credit unexpressed insight, no flattery, levels only via tools.
- Diagnostic first (Diagnose phase), the learner may override the start, unannounced spaced review, the mastery criterion
  and the final assessment.
- Learner commands and their exact effects. The guard.
