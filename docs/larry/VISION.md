# Larry Learn — what we fix about LearnHarness

Status: orchestrator proposal, 2026-12-05. Items marked *(spike)* wait on research in progress:
`research/CODEMODE.md` (R1) and `research/KNOWLEDGE_BASE.md` (R2).

## The diagnosis

LearnHarness teaches a single conversation well. Its weaknesses all come from being **chat-centric**:
the unit of everything is the chat, not the course. Its own issue tracker shows the pattern.

| Symptom | LearnHarness issues | Root cause |
| --- | --- | --- |
| Knowledge fragments across chats; the agent cannot merge it | #1000, #893, #1024 | The graph is extracted per chat, after the fact, and keyed to chats |
| The tutor ignores *my* course: its notation, route, scripts, past exams | #924, #789, #1101, #1113 | Files are attached by path and read on demand. Nothing is indexed, nothing is bound to plan nodes, and it is lost at compaction |
| Long lessons drown in context; compaction forgets what was taught | #839, #912, #500 | One ever-growing transcript per lesson |
| Flashcards teach the card, not the concept; card bloat | #806, #1162, #740 | Recall lives in a separate plugin with static cards, outside the learner model |
| No time, deadline or syllabus awareness | #858, #931, #923 | No course object: no exam dates, no study budget, no sittings |
| One global quiz style and model for every subject | #1056 | Settings are global, not per subject |
| Probing friction (stuck, can't skip, too long) | #941, #763, #774 | Placement is a gate in front of every lesson |
| Provider and model churn dominates the tracker | #1097, #995, #1083, #1041, #935, #891, #792, #864, #863, #791, #944 | A homegrown provider layer and bridges |
| Background work silently fails | #1082, #1069, #934 | A complex in-process job system for extraction |
| Other agents can't collaborate with the learning work | #859, #773 | No external protocol surface |
| Slow, heavy app | #866–#889 perf PRs | Electron plus Next.js plus React |

ACP and Rune already fix the last four rows. The rest need product design, which follows.

## The core idea: one concept spine per subject

Every learning object anchors to **subskill ids** inside a **curriculum unit**, inside a **subject**:

```
Subject (course: syllabus, exam dates, study budget, materials, per-subject profile)
 └─ Curriculum unit (curriculum-map.md row)
     └─ Objective (project) → Subskill  ← THE SPINE (skill-map.json id)
          ├─ level 0–5 + evidence trail          (socratic, strict, tool-enforced)
          ├─ memory state (FSRS stability/difficulty, due date)     ← replaces flashcards
          ├─ source anchors → textbook chunks, pages, figures       ← knowledge base (spike)
          ├─ course method: the route and notation the course uses  ← #924
          ├─ exercise bank items with committed solutions          ← textbook and past exams
          ├─ propositions and chains taught (graph), tagged with the subskill
          └─ misconceptions observed (with the question that exposed them)
```

Because everything hangs off the same ids, cross-chat fragmentation (#1000) cannot happen. The graph,
the reviews, the sources and the practice all point at the same node. A session is only an event log
that writes evidence onto the spine.

## Proposals (ranked by value ÷ cost)

### P1. Sittings, not endless chats (fixes #839, #931, #923, #912)
* A **sitting** is one ACP session with a time budget ("I have 40 min"), opened from the subject
  dashboard. It starts with a warm-up of due reviews and a recap from the last lesson record. It closes on
  time with `learn_lesson_save` and a "next time" line.
* **Unit cuts come free with ACP.** We can't edit a provider's context, but we don't need to: each
  sitting or unit is a *fresh* ACP session seeded from the files (lesson records, skill map, plan,
  anchors). Compaction largely disappears, and continuity lives in the files, not in a transcript.
* The time budget appears in the lesson panel. The doctrine paces to it and always ties up cleanly.

### P2. Memory model on the spine: agent-driven recall with FSRS (fixes #806, #1162, #740)
* Replace the fixed 1/2/4/7/14/30-day intervals with **FSRS** (the `fsrs` crate from
  open-spaced-repetition) per subskill, updated from evidence (pass → Good/Easy, partial → Hard,
  fail → Again). This is mastery level (what you can do) plus memory state (whether you'll still recall it).
* **No static cards.** When items are due, the tutor generates *varied* retrieval tasks (an edge case, an
  application, an interleaved scenario mixing 2–3 due subskills, per #806's comment) through `learn_ask`.
  A miss triggers a repair and a re-test.
* A **Today** queue on the Library home interleaves due reviews across all subjects, with a single
  "Start review sitting".

### P3. The course is a first-class object (fixes #858, #924, #1056)
* `subject.json` gains `course`: syllabus source, exam and deadline dates, available study time per week,
  and a per-subject profile (quiz style: adaptive MC→recall escalation by level; model per role: tutor,
  examiner, indexer; language and notation).
* **Deadline-aware planning:** the curriculum designer turns syllabus plus dates plus placement into a
  schedule of sittings per unit. It says when the scope is infeasible and proposes what to cut,
  instead of silently cramming.
* **Course method:** for each subskill, the route and notation from the learner's own materials, which the
  tutor must follow when it teaches and grades.

### P4. Subject knowledge base: your textbook, chunked, embedded, anchored *(spike R2)*
* Drop files in `<subject>/sources/` and they are ingested (PDF with outline and pages, EPUB, slides,
  notes). **PDFs go through [firecrawl/pdf-inspector](https://github.com/firecrawl/pdf-inspector)** (Rust, MIT):
  reading order, headings, tables, captions, image placeholders, and OCR only for the scanned pages that need it. A
  selective **formula → LaTeX** step renders only the math regions (via Darkline's engine) and runs a small ONNX formula
  recognizer. **Figures** are cropped to PNG and linked to their chunk and caption. Everything is then chunked by structure, and indexed with hybrid BM25 (SQLite FTS5) plus a tiny local embedding
  model (model2vec-class: tens of MB, CPU, milliseconds).
* **Anchoring:** chunks → curriculum units → subskills, proposed by similarity and confirmed by the
  agent, stored in `sources/anchors.json`. Each skill-map row links to its pages, and the tutor cites
  "Calc Vol 1 §3.6, p. 278".
* **Exercise bank:** textbook exercises and past exams become practice items tagged by subskill. The book's
  answer is the committed solution. Exam prep (#924) becomes a timed mock from past-exam items.
* Figures: crop a figure from a page and show it in the lesson (LearnHarness had this; we keep it).

### P5. Code mode for the learning API *(spike R1)*
* Present Larry's API (`larry.skillmap`, `larry.evidence`, `larry.plan`, `larry.kb`, `larry.graph`,
  `larry.exercises`, …) as a typed TypeScript surface behind one `larry_run(code)` tool, executed in a
  sandboxed **PsychoScript** VM, which Rune already ships. It is pure Rust with time and memory limits.
* Why: KB search returns dozens of chunks. The script filters and summarises *before* anything enters
  context, and it composes multi-step updates in one call. This attacks the context bloat behind #839.
* `learn_ask` stays a direct tool, because it blocks on the learner and the UI owns it. The strict level
  rules stay enforced in the host API, so code mode can't bypass them.

### P6. Native generative visuals and demos *(spike R1)*
* The same PsychoScript engine renders native Rune UI. The tutor can ship small **interactive widgets**
  (manipulable plots, step-through derivations, simulations) as modules rendered inline in the lesson,
  at GPU speed, in theme. This replaces LearnHarness's HTML demos checked through a browser service, and
  answers #962 (agent-generated interfaces) and #928 (the visual must arrive *with* the question:
  `learn_ask` takes an optional widget).

### P7. Independent examiner, committed rubrics (anti-sycophancy)
* Graders that grade their own teaching drift toward generosity. For level-5 checks, final assessments
  and mock exams, Larry runs a **second ACP session on a different provider** as the examiner, with the
  rubric committed before the learner answers.
* `learn_ask(recall)` already commits a reference answer. We add a rubric (key points, common wrong
  answers) so that judging is checkable later.

### P8. Placement that doesn't get in the way (fixes #941, #763, #774)
* Placement runs once per objective, can be skipped ("start me at the beginning" or "assume I know
  X"), and can be done *incrementally*: the tutor probes only the prerequisites of the next plan node, just
  in time.
* Skipped subskills start at level 0 with `prompted:false` evidence missing, so the strict rules still hold.

### P9. Projects as objectives, with evidence you can execute
* An objective can be a **project** with a deliverable ("build a tokenizer", "write the lab report").
  ACP agents can run code, so evidence can be **verified by execution** (tests pass, the program prints X),
  the socratic "check actual output, not the description".
* Larry's MCP server can also be offered, scoped per subject and with permission, to the learner's
  *other* agents (#859, #773). Their coding agent then sees what they're learning and where they struggle.

### P10. Portable, legible library (fixes #954, #834, #764, #996)
* The library is a plain folder the learner chooses. Markdown is Obsidian-friendly (lesson records,
  notes per subskill, `[[links]]`), JSON is small and diffable, and git or Syncthing gives multi-device for
  free. The index (`sources/.index/`) is rebuildable and git-ignored.
* "Revision notes" per subskill are generated from lesson records and anchors (#996).

## Explicitly not doing (yet)
* Rebuilding LearnHarness's plugin marketplace and API v1: the Psychoscript plugin system from
  opencode-rune already exists.
* Its homegrown multi-provider runtime, subscription bridges and pricing tables: ACP providers own those.
* Post-hoc graph extraction as a heavy background pipeline. Propositions are written *during* teaching via
  the API (tagged to subskills), with an optional cheap consolidation pass.

## Impact on PLAN.md (to apply once the spikes land)
1. §3: `subject.json.course`, `skill-map.json` subskill `memory` (FSRS state), `misconceptions`,
   `course_method`, `sources/anchors.json`, `exercises/` bank, `sessions` = sittings (with `budget_min`).
2. §2: review intervals come from FSRS; placement can be incremental or skipped; examiner role.
3. Crates: `larry-kb` (ingest, index, anchors), `larry-codemode` (VM plus API plus .d.ts), `fsrs` dependency in
   `larry-library`.
4. UI: a Today queue on the home, a sitting timer in the lesson panel, source anchors in skill-map rows,
   an inline widget surface in the timeline and in the question dock.
