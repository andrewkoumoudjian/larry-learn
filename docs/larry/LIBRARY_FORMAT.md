# The Larry library on disk

The format spec for everything under a Larry library root, derived from the serde types in
`crates/larry-library` (not from PLAN.md prose, which describes the older v1). Every shape below is
shown from the checked-in sample at `fixtures/larry/library`, which
`crates/larry-library/examples/sample_library.rs` regenerates through the writers.

Read this as: *the crate is the only writer*. The UI reads these files, `larry-mcp` writes them
through the crate, an ACP agent reads `AGENTS.md` and the curriculum, and a human can edit any
markdown file and most JSON by hand. Nothing here is a cache except `sources/.index/` and the
`memory` block.

---

## 1. The tree

```
<root>/                               default ~/LarryLearn (setting: larry.libraryRoot)
  learner-profile.md                  global pace / explanation / check / feedback prefs (codex-learn)
  library.json                        ordering only: { version, subjects: [slug, ...] }
  <subject-slug>/                     one subject = one ACP project directory
    subject.json                      title, slug, colour, icon, active objective, course block
    AGENTS.md                         GENERATED from subject.json; points at the files below
    curriculum/
      subject-curriculum.md           outcome and scope, modifiers, evidence rules, sources, safety
      curriculum-map.md               the | Unit | Depends on | Learner outcome | Evidence | table
      learner-notes.md                preferences and self-reports (NOT evidence)
      progress.md                     placement table + concept evidence table
      course-method.json              route and notation per subskill (VISION P3; not in PLAN §3)
    objectives/<objective-slug>/
      objective.json                  goal, target level, status, phase
      skill-map.json                  the subskills, their levels and the whole evidence trail
      plan.json                       the dependency DAG
      lessons/index.md                one line per lesson record, newest first, regenerated
      lessons/<YYYY-MM-DD>-<slug>.md  one compact lesson record
      problems/<id>.json              practice problems with the committed solution
    sources/                          learner materials
      catalog.md                      the materials, as a table
      index.md                        locators only (section, page), never source text
      .index/                         rebuildable cache (chunk ids, embeddings); ignored by git
    graph/
      propositions.jsonl              append-only: { id, text, sources, created }
      chains.jsonl                    append-only: { id, premises, conclusion, sources }
    sessions/
      <id>.jsonl                      one session, written by the backend store (header line first)
      sittings.jsonl                  the sitting index (VISION P1)
    artifacts/                        visuals and demos made for the learner (created on demand)
```

Directory names are slugs (`paths::slugify`: lowercase ASCII, digits, single `-` between words), and
file ids are `paths::safe_id`: ASCII alphanumerics plus `-`, `_`, `.`, with leading dots removed, so
no id can escape its directory or hide a file.

## 2. Conventions

| Rule | Where it comes from |
| --- | --- |
| Every write is atomic: a temporary sibling file, `sync_all`, then a rename over the target. A reader never sees half a file. | `paths::write_atomic` |
| Every JSON file is pretty-printed with a trailing newline, so it diffs and edits well. | `paths::write_json` |
| Every JSON writer sorts object keys, recursively, before it serialises; arrays keep their order. The bytes are then the same whether or not the build turned on `serde_json/preserve_order`, so a fixture, a diff and a byte-for-byte comparison stay stable. | `paths::to_json_line`, `paths::to_json_pretty` (`append_json_line`, `write_json`) |
| A missing file is never an error: it reads as an empty value or a default, so a half-built library still opens. | `paths::read_json_opt`, `Objective::skill_map` |
| `version` is `1` in every envelope today. | each `default_version` |
| Timestamps are RFC 3339 UTC (`2026-11-03T19:04:00Z`); days are `YYYY-MM-DD` (`2026-11-03`). Deadlines are days, not instants. | `date` |
| Every writer that stamps an instant takes it as a parameter: `record_grade_at(…, now)`, `record_told_at`, `raise_at`, `place_at`, `save_skill_map_at`, `save_plan_at`, `step_at`, `create_subject_at`, `create_objective_at`, `conclude_problem_at`, `save_course_methods_at`. The unsuffixed method passes `date::now_rfc3339()`; a fixture, a replay or an import passes its own clock. Session files are the exception: their stamps come from `larry-backend`'s store, which the library only reads (§15). | `*_at` |
| Every field added after PLAN §3.1 is `#[serde(default)]` and skipped when absent, so a v1 file parses unchanged and a v2 file that a v1 reader sees loses nothing but the new fields. | §10 below |

## 3. `<root>/learner-profile.md`

Free markdown, from codex-learn's template (`templates::LEARNER_PROFILE`): a `**Setup status:**`
line and seven `- **Name:** value` lines. The crate does not parse it — it is read whole and written
whole, so the wording is the learner's. `Library::open` creates it once and never overwrites an
existing one; `Library::save_learner_profile` replaces it.

```markdown
# Learner profile

**Setup status:** COMPLETE.

- **Default pace:** one 40-minute sitting per subject per day; two when a deadline is inside two
  weeks.
- **Explanation and example preferences:** derive it from an example and a counter-example before
  anything is named.
…
```

## 4. `<root>/library.json`

Ordering only: the sidebar's subject order. Everything else about a subject lives in its directory,
so a `library.json` that lost an entry is repaired by reading the directories (`Library::subjects`
appends any directory with a `subject.json` that the file does not list).

```json
{
  "version": 1,
  "subjects": [
    "linear-algebra",
    "rust-ownership-borrowing"
  ]
}
```

`Library::create_subject` appends; `reorder_subjects` writes an explicit order; `archive_subject`
moves the directory into `<root>/.archive/<slug>-<stamp>/` and drops the entry (nothing is deleted).

## 5. `<subject>/subject.json`

```json
{
  "version": 1,
  "title": "Linear Algebra",
  "slug": "linear-algebra",
  "created": "2026-11-01T09:00:00Z",
  "color": "blue",
  "icon": "sigma",
  "active_objective": "span-independence-and-basis",
  "course": { "…": "see below" }
}
```

| Field | Type | Default · notes |
| --- | --- | --- |
| `version` | u32 | `1` |
| `title` | string | required; the learner-facing name |
| `slug` | string | required; the directory name, and never changed by a rename (sessions, recents and ACP working directories all point at the path) |
| `created` | RFC 3339 | stamped on create |
| `color` | string | `teal`; one of `COLORS` = `teal`, `blue`, `violet`, `amber`, `rose`, `green` |
| `icon` | string | `book`; one of `ICONS` = `book`, `code`, `compass`, `sigma`, `globe` |
| `active_objective` | string? | absent until an objective is chosen; the directory name of the objective the subject opens on |
| `course` | object? | absent in a pre-course file; see §5.1 |

### 5.1 `course` (VISION P3, worker K)

```json
"course": {
  "syllabus": "math221-syllabus.md",
  "exams": [
    { "title": "Midterm 1", "date": "2026-12-16", "kind": "exam",
      "scope": ["span-independence-and-basis"] },
    { "title": "Final", "date": "2027-01-20", "kind": "exam" }
  ],
  "weekly_minutes": 150,
  "profile": {
    "quiz_style": "adaptive",
    "language": "en",
    "notation": "column vectors; det A, never |A|",
    "code_mode": "alongside",
    "models": {
      "tutor":    { "provider": "opencode",    "model": "claude-sonnet-5-5" },
      "examiner": { "provider": "claude-code", "model": "opus-5-5" }
    }
  }
}
```

- `syllabus` is a string, not an object: a path relative to the subject directory or to `sources/`,
  or free text naming where the course comes from. `Course::syllabus_path` tries both spellings and
  reports `None` for a reference.
- `exams[]` is a `Deadline`: `title`, `date` (`YYYY-MM-DD`, validated), `kind`
  (`exam`, `assignment`, `quiz`, `other`), `scope` (objective slugs or curriculum unit ids; empty =
  the whole course, which is what a final covers).
- `weekly_minutes` absent means `DEFAULT_WEEKLY_MINUTES` (120) when feasibility is computed, not
  "unlimited". `0` is refused by `Course::validate`.
- `profile.quiz_style`: `adaptive` (choices below level 3, recall above), `recall_first`,
  `choice_first`. `profile.code_mode`: `alongside`, `only`, `off`. `profile.models` is per role:
  `tutor`, `examiner` (VISION P7's independent grader), `indexer`.
- Feasibility is **computed, never stored** (`course::feasibility`, `Subject::feasibility`), so a
  stale plan line cannot contradict the map.

## 6. `<subject>/AGENTS.md`

Generated from `subject.json` by `templates::agents_md` and rewritten whenever the title or the
active objective changes (`Subject::rewrite_agents_md`). It is context for the ACP agent, not state:
it names every file above and the four rules that are not negotiable. Editing it by hand is
pointless — the next `set_title`/`set_active_objective` overwrites it.

## 7. `<subject>/curriculum/`

Four markdown files, written by the curriculum designer and the learner. The crate reads them back
verbatim **and** lifts their tables out (`curriculum::read_curriculum`):

| File | Parsed as |
| --- | --- |
| `subject-curriculum.md` | text only |
| `curriculum-map.md` | the table whose first header cell is `Unit` → `CurriculumRow { unit, depends_on, learner_outcome, evidence_of_use }` |
| `learner-notes.md` | text only |
| `progress.md` | the table whose first header cell is `Dependency / concept` → `PlacementRow`, and the one whose first header cell is `Concept` → `ConceptRow` |

```markdown
| Unit | Depends on | Learner outcome | Evidence of use |
| --- | --- | --- | --- |
| Unit 2 — Vector spaces | — | Decide spanning, independence and basis with a reason | A redundancy argument, given cold |
```

A table is a run of lines starting with `|`; the `| --- | ---` separator is dropped; cells are
trimmed and a `|` inside a cell is not escaped (write `span{v1, v2}` instead).

`course-method.json` (not in PLAN §3) is the one JSON file here:

```json
{
  "version": 1,
  "methods": [
    { "subskill": "basis",
      "route": "spanning set first, then strip it to a minimal one",
      "notation": "column vectors, spans as span{v1, v2}",
      "source": "math221-syllabus.md §2.3" }
  ],
  "updated": "2026-11-22T17:40:00Z"
}
```

`{ subskill, route, notation?, source? }` per subskill; a bare JSON array of those rows is read too,
because it is easier to write by hand. `save_course_methods` dedupes on `subskill` and keeps the
last row, so a caller can patch one entry and hand the whole list back.

## 8. `<subject>/objectives/<slug>/objective.json`

```json
{
  "version": 1,
  "title": "Span, independence, and basis",
  "slug": "span-independence-and-basis",
  "goal": "Decide whether a set spans, is independent, or is a basis, and say why.",
  "target_level": 4,
  "status": "active",
  "created": "2026-11-01T09:20:00Z",
  "unit": "Unit 2 — Vector spaces",
  "phase": { "state": "learning" }
}
```

| Field | Type | Default · notes |
| --- | --- | --- |
| `version` | u32 | `1` |
| `title`, `slug` | string | required; `slug` is the directory name |
| `goal` | string | `""`; what the learner wants to be able to do |
| `target_level` | u8 | `4`, clamped to 0–5 |
| `status` | `active` \| `mastered` \| `paused` | `active` |
| `created` | RFC 3339 | stamped on create |
| `unit` | string? | the curriculum unit the curriculum map names; written by `Objective::set_unit` (`ObjectiveMeta::set_unit` sets it without the write) |
| `phase` | object? | the lifecycle state machine, below |
| `diagnostic_skipped` | bool | written only when `true` ("start me at the beginning") |

### 8.1 `phase`

The lifecycle is one explicit state machine (`phase::step`): `Diagnosing → Learning ⇄ Reviewing →
Assessing → Mastered`, plus `Paused { previous }`. It is persisted as a tagged enum, so no two
booleans can disagree:

```json
"phase": { "state": "learning" }
"phase": { "state": "assessing", "run_id": "run_2026-12-03",
           "started_at": "2026-12-03T18:00:00Z" }
"phase": { "state": "paused", "previous": { "state": "learning" } }
```

| Token | Meaning | Transition in |
| --- | --- | --- |
| `diagnosing` | placement only, nothing taught | `FinishDiagnostic` needs ≥3 graded `diagnostic` entries across subskills; or `SkipDiagnostic` |
| `learning` | the Socratic loop | — |
| `reviewing` | an unannounced review sitting | `ReviewStarted` from `Learning` or `Mastered`, or a failed review while `Mastered` |
| `assessing` | the final mixed assessment, inside the run window | `StartAssessment { run_id }`, refused while any subskill is below target |
| `mastered` | every subskill passed an `assessment` inside the run **and** an `integrative` pass | `FinishAssessment` |
| `paused` | set aside; `previous` is where *Resume* goes | `Pause`; an absent `phase` on disk is resolved on open: `learning` if any graded evidence, else `diagnosing` (and not written back) |

A failed `FinishAssessment` returns `AssessmentFailed { missing, integrative }` plus one
`LowerLevel` per failed subskill, and the phase goes back to `learning`.

## 9. `skill-map.json` — the spine

Everything hangs off a subskill id: evidence, memory, plan nodes, problems, graph rows, sources.

```json
{
  "version": 1,
  "topic": "Span, independence, and basis",
  "target_level": 4,
  "subskills": [
    {
      "id": "span",
      "name": "Span",
      "level": 4,
      "evidence": [
        {
          "at": "2026-11-02T18:30:00Z",
          "kind": "diagnostic",
          "result": "pass",
          "prompted": false,
          "note": "read span{(1,0),(0,1)} as the plane without being shown a combination",
          "session": "ses_01j8v01lad1ag",
          "question_id": "q_0001",
          "seq": 1,
          "move": "diagnostic"
        }
      ],
      "last_reviewed": "2026-11-03",
      "next_review": "2026-11-07",
      "last_level_change": "2026-11-15T18:56:00Z",
      "last_level_change_seq": 31,
      "misconceptions": [],
      "memory": {
        "stability": 4.35,
        "difficulty": 5.27,
        "last_review": "2026-11-03T18:50:00Z",
        "due": "2026-11-07T18:50:00Z",
        "reps": 2,
        "lapses": 0,
        "state": "review"
      }
    }
  ],
  "ask_seq": 39,
  "updated": "2026-12-05T04:48:00Z"
}
```

| Field | Type | Default · notes |
| --- | --- | --- |
| `version` | u32 | `1`; `save_skill_map` forces it |
| `topic` | string | shown in the map header |
| `target_level` | u8 | `4`, clamped 0–5 |
| `subskills[]` | array | display order; §9.1 |
| `ask_seq` | u64 | the last question number handed out (`SkillMap::next_seq`); absent means 0 |
| `updated` | RFC 3339 | `save_skill_map` stamps it on every write |

`save_skill_map` clamps every `level` to 5 and stamps `updated`, but it never re-derives `level`:
levels move only through `raise` (which enforces §9.3) or a failed review.

### 9.1 `subskills[]`

| Field | Type | Default · notes |
| --- | --- | --- |
| `id` | string | stable; the key every other file uses |
| `name` | string | the learner-facing label |
| `parent` | string? | for a two-level tree; rejected on `add_subskill` if the parent is not in the map |
| `level` | u8 | 0–5: unaware · heard of it · can follow along · can do with help · can do independently · can teach it / handle edge cases |
| `evidence` | array | oldest first; §9.2 |
| `last_reviewed` | `YYYY-MM-DD`? | a projection of `memory`, not an independent schedule |
| `next_review` | `YYYY-MM-DD`? | the same; the legacy 1/2/4/7/14/30-day fallback fills it until a first graded check |
| `last_level_change` | RFC 3339? | **added after PLAN §3.1**: without it "evidence since the last level change" cannot mean anything. The fallback window edge for a file that predates `last_level_change_seq` |
| `last_level_change_seq` | u64? | **added after PLAN §3.1**: the `ask_seq` the level change happened at, and the window edge when present. RFC 3339 is whole seconds, so a pass graded in the same second as the change would compare equal to `last_level_change` and still earn the next level; a `seq` has no such tie. Written by every level change (`place`, `raise`, a failed `review`, and a failed assessment run's lowering); a file without it falls back to the timestamp |
| `misconceptions` | array | §9.4 |
| `memory` | object? | §9.5; absent until something is graded |

### 9.2 `evidence[]`

| Field | Type | Notes |
| --- | --- | --- |
| `at` | RFC 3339 | when the question was asked |
| `kind` | enum | `diagnostic`, `check`, `recall`, `review`, `practice`, `assessment`, `teachback`, `integrative`, `told`, `imported` |
| `result` | `pass` \| `partial` \| `fail`? | absent on `told` and `imported`: a telling is not graded |
| `prompted` | bool | see §9.2.1; kept for v1 files, computed for v2 ones |
| `note` | string? | the tutor's note on the answer |
| `session` | string? | the ACP session it came from, i.e. `sessions/<id>.jsonl` |
| `source` | string? | the origin of an entry another tool recorded (`learnharness-import`, `codex-learn-import`); such an entry is `kind: imported`, never graded, so it can never count toward a raise ([`IMPORT.md`](IMPORT.md)) |
| `tags` | string[] | `edge_case`, `challenge_defended`, `integrative`, `revealed` |
| `question_id` | string? | set by `learn_ask` / by the writer |
| `seq` | u64? | the position in the objective's question stream (`skill_map.ask_seq`); 0 is written as absent |
| `move` | enum? | `diagnostic`, `predict`, `explain_why`, `find_flaw`, `apply`, `connect`, `challenge`, `recall`, `review`, `teachback`, `assessment`, `integrative` |
| `reason` | enum? | on a `told` entry: `underivable`, `after_attempts`, `learner_requested` |

`kind` and `move` are not independent: `learn_grade` derives the kind from the move — `recall`,
`review`, `teachback`, `assessment`, `integrative` and `diagnostic` map to themselves, and `predict`,
`explain_why`, `find_flaw`, `apply`, `connect`, `challenge` all record `check`.

#### 9.2.1 `prompted` is computed, never claimed

For an entry with a `seq`, `evidence::is_spaced` decides: a pass is **spaced** (so `prompted: false`)
when it is not tagged `revealed`, and either no `told` entry on that subskill exists, or it came at
least three questions later (`pass.seq >= told.seq + 3`), or it happened in a later session than the
last telling. Every other pass is `prompted: true`. An entry without a `seq` (a v1 file, imported
evidence) falls back to its stored flag.

### 9.3 The level rules (`evidence::can_raise`)

A raise from L to L+1 — always one step, never two — requires, among worth-passing evidence **after
the last level change**: with `last_level_change_seq` present, an entry counts only when its own `seq`
is strictly greater (so the same-second tie cannot let a pass through), and an entry with no `seq` is
outside the window; without it, an entry at or after `last_level_change` counts:

1. at least two `pass` entries with **distinct `question_id`s** (the same question asked twice is one
   check);
2. at least one of them **spaced** per §9.2.1;
3. for level 5 only: a `teachback` pass **and** a pass tagged `edge_case` or `challenge_defended`.

A `fail` on a `review` lowers the level by one and sets `last_level_change` to that entry, and logs
the misconception the writer passed. `raise` refuses with a `Refusal` whose text is shown to the
learner verbatim (`Needs 2 passes since the last level change, has 1`, `levels rise one step at a
time`, `level 5 needs a teachback pass…`, …). The sample library is built to make four of those
refusals visible; see the example's summary.

### 9.4 `misconceptions[]`

```json
{ "text": "the vector that was 'new' supplies a coordinate of its own, even when its third entry is 0",
  "exposed_by": "q_0034",
  "at": "2026-12-05T04:42:00Z",
  "resolved_at": "2026-12-05T04:50:00Z",
  "resolved_by": "q_0039" }
```

`text` and `at` are required; `exposed_by` is the question that exposed it; `resolved_at` and
`resolved_by` are set by `SkillMap::resolve_misconception(subskill, exposed_by, by_question, now)`
when a later check shows it gone — `resolved_at` when, `resolved_by` which answer dissolved it. A
reader must treat a missing `resolved_at` as "still stands"; a file that predates `resolved_by` has
the day but not the question.

### 9.5 `memory` (VISION P2, FSRS-5)

`stability` (days before recall falls to `0.9`), `difficulty` (1–10), `last_review`, `due`, `reps`,
`lapses`, `state` (`new`, `learning`, `review`, `relearning`). Every field has a default, so a
partial object still parses.

The block is a **cache of `memory::replay(&evidence)`**: the evidence trail is the authority, the
memory is recomputed after every write, and a hand-edited or stale object heals on the next graded
answer. The fold applies at most one step per sitting (session) and skips a `predict` that opens the
trail; a graded `pass` is `Good` (`Easy` when tagged `edge_case`/`challenge_defended` and unprompted,
`Hard` when prompted), `partial` is `Hard`, `fail` is `Again`, a `told` entry is ignored unless it is
tagged `revealed` (then `Again`), and a non-pass `diagnostic` is not a memory event at all.
`last_reviewed` and `next_review` above are then its date projection.

## 10. `plan.json`

```json
{
  "version": 1,
  "nodes": [
    { "id": "n1", "label": "Span: every linear combination", "subskill": "span",
      "deps": [], "state": "done" },
    { "id": "n2", "label": "Independence: the zero-combination test",
      "subskill": "independence", "deps": ["n1"], "state": "current" }
  ],
  "updated": "2026-12-05T04:30:00Z"
}
```

`PlanNode { id, label, subskill?, deps: [], state }` with `state` ∈ `todo`, `current`, `done`.
`save_plan` validates first: unique ids, every dep present, and no cycle — a cycle is reported with
the loop (`plan has a cycle: a -> b -> a`), not by hanging.

## 11. `lessons/`

One compact record per lesson, written by `Objective::save_lesson`, plus a regenerated index. The
record is markdown with a fixed header and four sections, and it is *parsed back* by
`LessonRecord::parse_markdown`, so the shape is a contract:

```markdown
# Span, planes, and the first basis

- date: 2026-11-03
- slug: span-planes-and-the-first-basis

## What was taught

- span as every linear combination, from a plane the learner had already drawn

## Evidence

- recall pass (unprompted): span{(1,0,1),(0,1,1)} as a plane through the origin

## Misconceptions

- (none recorded)

## Next

- basis: the minimality condition, asked cold next time
```

The file name is `<date>-<slug>.md`. A section with nothing in it contains `- (none recorded)`.
`parse_markdown` keeps only the four headings above: a bullet under any other heading is dropped
when the record is read back (and so is lost on the next save), which is the reason the shape is a
contract rather than a suggestion. `lessons/index.md` is rewritten from the records after every
save:

```
- [2026-11-22] Rank, nullity, and what a basis buys you — lessons/2026-11-22-rank-nullity-and-what-a-basis-buys.md. Next: coordinates: one cold check, then the change-of-basis matrix
```

## 12. `problems/<id>.json`

```json
{
  "id": "p_la_0007",
  "statement": "Take the basis f1 = (1,1), f2 = (1,-1) of R^2 …",
  "solution": "Solve a f1 + b f2 = (2,3): a + b = 2 and a - b = 3, so a = 5/2 and b = -1/2. …",
  "outcome": "pending",
  "created": "2026-11-29T19:00:00Z",
  "subskill": "coordinates"
}
```

`id`, `statement`, `solution` are required; `outcome` ∈ `pending` (default), `passed`, `partial`,
`failed`; `concluded` and `notes` appear when the problem is closed (`conclude_problem` sets both).
The order is the point: `solution` is written when the problem is set, `outcome` stays `pending`
until the learner has tried it, and the UI hides `solution` until then.

### 12.1 The posed question (`learn_ask`)

One question the dock asks, as `larry-library`'s `ask::Question` holds it and `learn_ask` writes it.
It is not a library file — the server keeps it while the learner works — but it is the record a
question's answer is graded against, so it is written down here beside the problem:

```json
{
  "question_id": "basis-q7",
  "seq": 7,
  "subskill": "linear-combination",
  "move": "predict",
  "kind": "free",
  "prompt": "Before I show you the dependence test: what would have to be true of the numbers for the
             second vector to add nothing new?",
  "reference_answer": "…committed before the learner sees the question…",
  "rubric": "…what earns a pass…",
  "refs": [
    { "label": "§2.1 Vectors, p. 34", "link": "larry-src:linear-algebra-vol1#page=34&sec=2.1" }
  ]
}
```

`question_id`, `seq`, `subskill`, `move`, `kind` and `prompt` are the posed question; `options` (a
choice), `correct`, `reference_answer`, `rubric` and `widget` are its optional commitments, hidden
from the learner until they answer. `refs` is optional too, and drawn as quiet chips under the
prompt: where in the subject's sources to read about this, `label` what the chip says and `link` the
`larry-src:` link it opens, the same scheme annotations use (§13.1); `learn_source_search` returns
one with every hit. A place is not the answer — pointing at where to read is allowed in every mode
(`SOCRATIC.md` §1) — and old records, and every question written before the field existed, parse
with no refs at all.

## 13. `sources/`

- `catalog.md` — the materials. Its first markdown table is lifted into rows (`Sources::rows`,
  header kept in `Sources::header`), so the dashboard can list them without re-parsing markdown.
- `index.md` — **locators only**: section, page, figure. Never paste source text into the lesson
  state; the knowledge base refers to it.
- the materials themselves (`math221-syllabus.md`, PDFs, slides).
- `.index/` — a hidden, rebuildable cache (chunk ids, embeddings, anchors). It is not state: delete
  it and it is rebuilt from the sources. The sample ships a `manifest.json` stub that says so.
  `paths::subdirs` and the fingerprint skip hidden entries, so its churn never wakes the UI.

### 13.1 `annotations.jsonl` — what the learner marked, and what the tutor pointed at

One append-only file for the whole subject (§19), not one per source: a source's annotations and a
cross-source view (everything marked about a subskill) are both one filter away, and a source that
is re-indexed or renamed loses nothing. A line that will not parse is skipped and counted, so one
bad write never hides the rest.

```json
{"id":"an_3f9c1a2b7d40","source":"lay-5e-ch4","target":"larry-src:lay-5e-ch4#page=278","page":278,"rects":[[72.1,204.4,318.9,219.8]],"quote":"A set is a basis when it spans the space and is linearly independent.","prefix":"Definition 4.3.","suffix":"Every basis has the same","kind":"highlight","note":"Why does independence need spanning too?","author":"learner","session":"ses_01j9m4q7b3k2c8xr5d6nvw0t","subskill":"basis-definition","created":"2026-12-05T08:04:11Z"}
{"id":"an_8b1d0c55e2f7","source":"notes/math221-syllabus.md","target":"larry-src:notes/math221-syllabus.md#sec=Grading","heading":"Grading","lines":[18,19],"quote":"The final is 40% of the grade and covers every unit.","kind":"question","author":"learner","created":"2026-12-05T08:09:40Z"}
{"id":"an_51c2a9de60b3","source":"lay-5e-ch4","target":"larry-src:lay-5e-ch4#page=203&chunk=ch_0123abcd","page":203,"rects":[[88.0,612.5,402.0,628.0]],"quote":"rank A = dim of the column space","kind":"highlight","note":"Look at what rank counts, then at what a basis of that space has to be.","author":"tutor","subskill":"rank","created":"2026-12-05T08:12:02Z"}
{"id":"an_3f9c1a2b7d40","deleted":true}
```

| Field | Required | Meaning |
| --- | --- | --- |
| `id` | yes | `an_` and 12 hex. Stable for the annotation's life: an edit appends a newer record with the same id |
| `source` | yes | The knowledge base's source id, or a path under `sources/` |
| `target` | yes | The place, as a `larry-src:` link (`source_link::SourceTarget`) — what the tutor cites and the viewer opens |
| `page` | PDF only | The 1-based page; `null`/absent for Markdown |
| `rects` | PDF only | The marked boxes on that page, in PDF points, `[x0, y0, x1, y1]`, top-left origin |
| `strokes` | ink only | The drawing: one entry per pen stroke (below) |
| `heading`, `lines` | Markdown only | The heading the quote sits under and its 1-based, inclusive line range |
| `quote` | yes | The selected text, at most 500 characters |
| `prefix`, `suffix` | no | At most 32 characters each, for re-anchoring a quote whose page moved under a re-index |
| `kind` | yes | `highlight` · `note` · `question` · `ink` |
| `note` | no | The learner's note, or the tutor's words on a point |
| `author` | yes | `learner` · `tutor` |
| `session`, `subskill` | no | The session it was made in, and the subskill it is about |
| `created` | yes | RFC 3339, UTC |

**Policy: append-only and never rewritten.** An edit appends the same `id` again; a delete appends
`{"id":"an_…","deleted":true}`. `Annotations::read` (`larry-library/src/annotations.rs`) folds the
lines to the current set — a later record for a known id replaces it in that id's original position,
a delete removes it — so a `git diff` of the file shows exactly what was marked, questioned and
taken back, and a merge conflict is line-level. The file is not hidden, so the subject fingerprint
already notices it (`fingerprint.rs` collects `sources/` four levels deep and skips only dotfiles
such as the `.index/` cache).

### Ink

A drawing is one record per **stroke group** — the strokes made before the pen paused for 1.2 s, or
the page changed — so a word written in four strokes is one line, one row in the Notes list and one
thing to erase. `quote` is empty and `rects` is absent: a drawing is its `strokes`.

```json
{"id":"an_77c0d1e4a9b2","source":"lay-5e-ch4","target":"larry-src:lay-5e-ch4#page=278","page":278,"kind":"ink","author":"learner","strokes":[{"points":[[0.312,0.421,1.0],[0.316,0.428,0.94],[0.325,0.431,0.81]],"width":0.0035,"color":"accent"},{"points":[[0.402,0.512,1.0],[0.409,0.505,0.88]],"width":0.0035,"color":"accent"}],"subskill":"basis-definition","created":"2026-12-05T08:21:37Z"}
```

| Stroke field | Meaning |
| --- | --- |
| `points` | `[x, y, pressure]`: the position as a fraction of the page box (`0.0..=1.0`, x right, y down, top-left origin) and the pen's pressure there (`0.0..=1.0`; a mouse reports `1.0`) |
| `width` | The nib, as a fraction of the page's **width**, so a line drawn thin stays thin at every zoom |
| `color` | `graphite` · `accent` · `red` · `green` — four named inks, mapped to palette tokens by the view, never a stored RGB |

Fractions rather than points are the one place this file departs from `rects`: a stroke has to survive
the zoom, the window and the render width, and a fraction survives all three while a PDF point would
have to be converted twice per stroke per frame. The record still names its `page`, so a crop for
"ask Larry about this drawing" is `ink_bounds(0.04)` of the page — the strokes' box, padded 4%.

Erasing a drawing appends `{id, deleted: true}` like any other: nothing rewrites a stroke.

The tutor points at a passage with `learn_point` (`author: tutor`, `kind: highlight`), and reads
what the learner marked with `learn_annotations`. A tutor point is a *locator plus what to look at*,
never the answer (SOCRATIC.md §3.3): the record is in the learner's own sources, so the same rule
that governs a question governs it.

## 14. `graph/*.jsonl`

Append-only JSON Lines. One object per line; a line that will not parse is skipped and counted
(`Graph::skipped`) instead of hiding the rest of the file; appends dedupe on `id`.

```json
{"id":"prop_basis_01","text":"A set is a basis of a space when it spans that space and is linearly independent.","sources":["lay-5e-ch4 §4.3, p. 203"],"created":"2026-12-05T08:00:00Z"}
{"id":"chain_basis_01","premises":["prop_basis_02","prop_basis_03"],"conclusion":"prop_basis_01","sources":[]}
```

A `Proposition` is `{ id, text, sources[], created }`; a `Chain` is
`{ id, premises[], conclusion, sources[] }`. **There is no tag field**, so the sample ties a row to
its subskill through the id (`prop_basis_01`, `chain_rank_01`) and the locator in `sources`; a graph
view that filters by subskill must use that convention or the format needs a field.

## 15. `sessions/<id>.jsonl`

The file belongs to `larry-backend`'s store (`crates/larry-backend/src/store/jsonl.rs`), which is the
writer of record: one header line, then one line per event and per store-side change. The header
carries what the dashboard needs to list a session without folding the transcript:

```json
{"type":"header","sessionId":"ses_01j9m4q7b3k2c8xr5d6nvw0t","cwd":"/home/learner/LarryLearn/linear-algebra","agent":"learn","model":"claude-sonnet-5-5","provider":"anthropic","created":1796511120000,"title":"Linear Algebra › Basis"}
{"type":"event","ty":"session.prompted","data":{"sessionID":"ses_01j9m4q7b3k2c8xr5d6nvw0t","text":"Basis sitting, I have about 40 minutes"},"at":1796511120000}
{"type":"event","ty":"session.tool.called","data":{"sessionID":"ses_01j9m4q7b3k2c8xr5d6nvw0t","id":"call_basis_41","name":"learn_ask","input":{"subskill":"basis","move":"predict"}},"at":1796511180000}
{"type":"rename","title":"Basis: the dependence test","at":1796511600000}
```

- Header fields: `sessionId` (also the file name), `cwd` (the subject directory the agent ran in),
  `agent` (Larry's mode, `learn`/`review`/`diagnose`/`assess`), `model`, `provider`, `created` (epoch
  milliseconds), `title`; `acpSessionId`, `parentID`, `subject` and `mode` appear only when they are
  known. The file is a session only because of this line.
- Event lines are the **emitted** opencode events of `docs/larry/BACKEND_SEAM.md` §3.4
  (`session.prompted`, `session.step.started`, `session.text.delta`, `session.tool.called`,
  `session.tool.success`, `session.tool.failed`, `session.execution.succeeded`, …), with their exact
  `data` and the millisecond `at` they were applied. Writing ACP variants instead would mean a second
  decoder in the UI.
- Store-side changes are their own lines — `rename`, `archive`, `unarchive`, `metadata`, `view`,
  `fork`, `acp` — each with an `at`; nothing is ever rewritten (§19).
- A session that is still blocked on `learn_ask` has no `session.step.ended` and no
  `session.execution.succeeded` — that is how a reader tells "running" from "finished".
- `AGENTS.md` tells the agent not to edit it.

`larry-library` is **read-only** here: it cannot depend on `larry-backend` (layering), so
`session.rs` mirrors these shapes as the smallest serde structs that read them, and cites
`store/jsonl.rs`. Two writers is how one transcript grew two formats; there is one writer now. A file
an older build wrote with a `{"type":"meta","id","title","updated"}` first line still lists: `meta`
reads as a header, `id` as `sessionId`, and the RFC 3339 `updated` it carried stands in for the
millisecond stamps it never had.

`session::read_session` reads one file into a `SessionInfo` (`id`, `title`, `created`, `updated`,
`agent`, `events`, `path`); `updated` is the newest `at`, `title` is the last `rename`, and the
RFC 3339 strings are the store's milliseconds converted (§2). `read_sessions` lists the directory,
most recently updated first, and answers `None` for a file whose first line is not a header.

## 16. `sessions/sittings.jsonl`

One line per closed sitting (VISION P1). The sidecar lives beside the transcripts because a sitting
*is* a session:

```json
{"id":"sit_ses_01j9w30lad4tx","session_id":"ses_01j9w30lad4tx","mode":"review","objective":"span-independence-and-basis","budget_min":30,"started":"2026-12-02T19:00:00Z","ended":"2026-12-02T19:44:00Z","outcome":"completed","next_time":"reopen the dependence test before anything new"}
```

`mode` ∈ `learn`, `review`, `practice`, `diagnose`, `assess`; `outcome` ∈ `completed` (closed with a
lesson record) or `abandoned` (Larry closed or crashed mid-sitting). Nothing is written while a
sitting runs; an abandoned one is never counted as completed.

`session::read_sessions` skips this file (and any `.jsonl` whose first line is not a header line, old
`meta` line included), so the index never appears as a phantom session; the sample's session list is
the transcripts only.

## 17. `artifacts/`

Visuals and demos the tutor made for the learner, referenced from lesson records. The directory is
created with the subject; it is empty in the sample (an empty directory does not survive git, and
nothing in the crate writes here yet).

## 18. v1 → v2 compatibility

Everything the Socratic method added is optional, defaulted, and skipped when absent, so a file
written to PLAN §3.1's shape still parses and still opens.

| Added | Where | Effect on a v1 file |
| --- | --- | --- |
| `evidence[].question_id`, `seq`, `move`, `reason` | skill-map | absent → the level rules fall back to the stored `prompted` flag; two entries are two checks |
| `evidence[].tags` | skill-map | absent → no edge case, no defended challenge, so level 5 is unreachable until new evidence arrives |
| `kind: told` and `kind: imported`, with no `result` | skill-map | a v1 reader that only knows graded results sees an entry it cannot count, which is the correct reading |
| `subskills[].last_level_change` | skill-map | absent → every entry counts as "since the last change", which is what a v1 file meant |
| `subskills[].misconceptions` | skill-map | absent → none |
| `subskills[].memory` | skill-map | absent → `next_review`/`last_reviewed` are the schedule, on the legacy 1/2/4/7/14/30-day table |
| `ask_seq` | skill-map | absent → 0; the next question takes seq 1 |
| `objective.json.phase` | objective | absent → resolved on open to `learning` when the map has graded evidence, else `diagnosing`, and not written back |
| `objective.json.diagnostic_skipped` | objective | absent → `false` |
| `subject.json.course` | subject | absent → no deadlines, no budget, no per-subject profile; `feasibility` answers `None` |
| `curriculum/course-method.json` | curriculum | absent → no per-subskill route |
| `sessions/sittings.jsonl` | sessions | absent → no sitting index |
| `refs` on a posed question | `learn_ask` | absent → the dock shows no reference chips, exactly as before |

There is no migration step: a v1 library is a v2 library that has not been graded since the upgrade.

## 19. Append-only, rewritten, rebuildable

| File | Policy |
| --- | --- |
| `graph/propositions.jsonl`, `graph/chains.jsonl` | **append-only**, deduped on `id`; lines are never rewritten, so a bad line costs one row |
| `sessions/<id>.jsonl` | **append-only** and store-written (`store/jsonl.rs`): a rename, archive or view is a new line; `larry-library` only reads it |
| `sessions/sittings.jsonl` | **append-only**, one line per closed sitting |
| `sources/annotations.jsonl` | **append-only**, folded on read; an edit is the same `id` again, a delete is `{id, deleted: true}` (§13.1) |
| `skill-map.json` | rewritten whole, atomically, on every graded answer and raise |
| `objective.json`, `subject.json`, `plan.json`, `problems/*.json` | rewritten atomically |
| `lessons/<date>-<slug>.md` | written once; editing one by hand is legitimate (it is prose) and `index.md` is regenerated from the files |
| `lessons/index.md` | **derived** — regenerated from the record files, never edited |
| `AGENTS.md` | **derived** — regenerated from `subject.json` |
| `library.json` | rewritten; recoverable from the directories if lost |
| `curriculum/*.md` | hand-authored (designer and learner), read verbatim |
| `sources/.index/**` | **rebuildable cache** — hidden, ignored by the fingerprint, safe to delete |
| `sources/catalog.md`, `index.md` | hand-authored |

## 20. Why this is Obsidian- and git-friendly (VISION P10)

- **Plain files, one fact per file.** No database, no lock file, no binary blob. Anything that can
  open a markdown vault can open a subject directory; the markdown files are real notes with
  headings and tables, and the JSON is pretty-printed with a trailing newline.
- **Ids are stable, paths are boring.** A subskill id never moves; a lesson is one file; a session is
  one `.jsonl`; renaming a subject's *title* leaves its directory alone, so links and history hold.
- **Atomic writes and no locks.** Every write is a temp file plus a rename, so a `git status` in
  the middle of a lesson never catches a half-written "`skill-map.json`", and two readers never need
  to coordinate.
- **Append-only where history matters.** The graph and the transcripts grow by one line, so a diff
  shows exactly what a lesson established, and a merge conflict is line-level, not file-level.
- **Derived files are marked as derived.** `lessons/index.md`, `AGENTS.md` and `subject.json`'s
  ordering can be regenerated, so a bad merge there is recoverable rather than lost.
- **The cache is out of the way.** `sources/.index/` is hidden, excluded from the UI fingerprint and
  listed in `AGENTS.md`'s "do not edit" set, so `.gitignore`-ing it costs nothing.
- **No personal paths, no secrets.** Session ids are opaque; a library root is a setting; the sample
  fixture uses `/Users/demo` and nothing else.

## 21. What the writers could not express (gaps found building `fixtures/larry`)

Recorded here rather than worked around silently, because each one forced the sample example to
touch a file after the writer ran. Items 1–5 are closed; the example now regenerates the fixture
without re-stamping anything.

1. ~~**No timestamp parameter.**~~ Every stamping writer has an `_at` variant taking `now` (§2):
   `record_grade_at`, `record_told_at`, `raise_at`, `request_raise_at`, `place_at`,
   `apply_evidence_at`, `save_skill_map_at`, `save_plan_at`, `step_at` (the assessment run's
   `started_at`), `create_subject_at`, `create_objective_at`, `conclude_problem_at`,
   `save_course_methods_at`. `Evidence::new_at`, `told_at` and `imported_at` do the same for a
   hand-built entry, so nothing is re-stamped after a write. Session transcripts take their stamps
   from the store, which the library no longer writes (§15).
2. ~~**`ObjectiveMeta.unit` has no setter.**~~ `ObjectiveMeta::set_unit` (pure) and
   `Objective::set_unit` (persisting); the sample records the unit each objective sits in.
3. ~~**`edge_case` has no field on `record_grade`.**~~ `record_grade_at` takes a `Grading`
   (`result`, `note`, `misconception`, `edge_case`); the tags a move implies stay computed.
4. ~~**`Misconception::resolved_at` has no writer.**~~ `SkillMap::resolve_misconception` sets
   `resolved_at` and `resolved_by` from the exposing and the dissolving question ids.
5. ~~**The sitting index is read as a session.**~~ `read_sessions` skips `sittings.jsonl` and any
   `.jsonl` that does not open with a header line (§15–§16).
6. **Empty `artifacts/` does not survive git**, which is why the sample ships no file there. Still
   true, and still the only gap: nothing in the crate writes there yet.
