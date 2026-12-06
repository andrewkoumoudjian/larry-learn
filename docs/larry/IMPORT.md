# Importing a learner's record from LearnHarness or codex-learn

Larry is derived from [LearnHarness](https://github.com/amosblomqvist/learnharness) and borrows
[codex-learn](https://github.com/carterj-c/codex-learn)'s curriculum layer, so people who used those
tools already have a learning record. **Import progress…** on a subject's dashboard brings it into a
Larry subject instead of starting from zero.

The importer is `crates/larry-library/src/import/` (`mod.rs` the flow and the report,
`learnharness.rs`, `codex_learn.rs`, `write.rs` the merging writers, `markdown.rs` the table
surgery). Public API:

```rust
larry_library::import::detect(path) -> Option<Source>
larry_library::import::import(&library, subject_slug, path) -> Result<ImportReport>
```

`ImportReport` lists every file it wrote, every merge, and every item it left alone with the reason;
`summary()` is the one line the toast shows, and `refused()` is the reason it leads with when the
folder could not be imported at all — a workspace holding two curricula, say — rather than merely
having nothing new in it.

## The doctrine it obeys

**Imported mastery is a claim to verify** ([`SOCRATIC.md`](SOCRATIC.md) §3.2: a level is earned,
never granted). So:

- every entry arrives as `kind: "imported"` with `source: "learnharness-import"` or
  `"codex-learn-import"` (`evidence[]`, `LIBRARY_FORMAT.md` §9.2). An imported entry is not graded,
  so `evidence::is_countable_pass` never counts one and no import can earn a raise;
- a level an import writes is a **starting estimate, capped at 3/5** (`IMPORT_LEVEL_CAP`). 4 and 5
  are Larry's own ("independently", "can teach it / handle edge cases") and no external record
  carries the unprompted recall, teach-back or edge case they need;
- `curriculum/progress.md` gains a section that says exactly this, once, above the tables;
- nothing already in the subject is overwritten: the skill map only gains subskills, an existing
  subskill only gains evidence it does not already carry, tables only gain rows, and a lesson
  record, problem file, subject curriculum or learner profile that is already there is kept.

Pressing Import progress twice writes nothing twice (the example below checks this).

## Where LearnHarness keeps learner state

The data folder is `<userData>/data` — macOS `~/Library/Application Support/LearnHarness/data`,
Windows `%APPDATA%\LearnHarness\data`, Linux `$XDG_CONFIG_HOME/LearnHarness/data` (or
`~/.config/LearnHarness/data`) — per `docs/getting-started.md` §"Data, privacy, and usage";
`config.ts` (`PATHS.data/chats/graph/jobs`) is where the app resolves it; `settings.json` is one of
its files, while the API-key file `auth.json` sits **beside** `data`, not in it.
`skills/learnharness/references/data-format.md` is the format reference; `src/store/chats.ts` and
`src/store/graph.ts` are the writers.

| Path | What it is |
| --- | --- |
| `chats/<chat id>.json` | one session: `id`, `title`, `createdAt`, `updatedAt`, `kind` (`teach`\|`practice`), `version` (1–2), `messages[]`, optional `tree`, `sideChats`, `imageSnapshots`, `turns`, `extractions`, `settings` |
| `chats/<id>.json` → `messages[]` | `role` `user` \| `assistant` \| `toolResult` \| `custom`; assistant content blocks `text`/`thinking`/`toolCall`; a result carries `toolCallId`, `toolName`, `details` |
| question calls | `ask_user_question`, `probe`, `quiz` (multiple choice) and `recall`, `explain` (free response); practice sessions use `problem` / `conclude` |
| `toolResult.details` | `kind` (`quiz`\|`ask`\|`explain`), `questionText`, `options`, `answers`, `text`, `other`, `dontKnow`, `dismissed`, `thinking`, `confidence` (0–100), `correct`, `correctIndices`, `committed`, `explanation`, `answeredAt` |
| `graph/nodes.jsonl` | propositions: `id`, `name`, `statement`, `aliases`, `createdAt`, `provenance: [{chatId, messageId}]` (append-only; ids repeat, the first line defines the node) |
| `graph/chains.jsonl` | reasoning chains: `id`, `premises[]`, `conclusion`, `createdAt`, `provenance[]` |
| `graph/sources.json`, `format.json`, `sessions.jsonl`, `coverage.jsonl`, `positions.json`, `render-settings.json` | imported-note metadata, the `{version:1}` stamp, extraction checkpoints, extraction fingerprints, canvas layout, presentation |
| `jobs/<id>.json` | background work (research briefs, demos, visuals, PDF reads) |
| `settings.json` (beside `data`) | model slots, providers, UI preferences |

**There is no mastery scale.** The graph "stores propositions and reasoning chains with source
provenance, not mastery scores" (`docs/getting-started.md`), and the readers "intentionally stop
short of analysis: no inferred mastery, scoring…" (`data-format.md` §"Reader limits"). The only
graded thing is a question's answer: `correct`/`correctIndices`, and the learner's `confidence`.

## Where codex-learn keeps learner state

A codex-learn workspace is a project folder (its `README.md`), not an application data folder:
`learner-profile.md`, `.agents/skills/{teach,curriculum,curriculum-designer,curriculum-sources}/`,
the adapters `.claude/` and `.codex/`, `curricula/`, `lessons/`. A curriculum is
`curricula/<subject>/`, created from
`.agents/skills/curriculum-designer/references/curriculum-files.md`:

| Path | Shape |
| --- | --- |
| `curricula/<subject>/subject-curriculum.md` | `# <Subject> curriculum`, then `## Outcome and scope`, `## Subject-specific teaching modifiers`, `## Progression and evidence rules`, `## Source directive`, `## Safety constraints` |
| `curricula/<subject>/curriculum-map.md` | `\| Unit \| Depends on \| Learner outcome \| Evidence of use \|` |
| `curricula/<subject>/progress.md` | `## Initial placement`: `\| Dependency / concept \| Observed evidence \| Date \| Starting-point implication \|`; `## Concept evidence`: `\| Concept \| Status \| Observed evidence \| Date \| Next action \|` |
| `curricula/<subject>/learner-notes.md` | `## Subject preferences`, `## Learner-reported needs`, `## Route decisions` — self-reports, "not mastery evidence" |
| `curricula/<subject>/sources/` | optional `catalog.md` + `index.md` locators over the learner's material |
| `lessons/<subject>/<yyyy-mm-dd>-<topic-slug>.md` | one compact record: `## Intended outcome`, `## Foundations established`, `## What I now understand`, `## Checks and corrections`, `## Next frontier`, `## Related artifacts`, `## Sources` (`lessons/README.md`) |
| `lessons/<subject>/index.md`, `lessons/<subject>/artifacts/…` | the retrieval index and rendered visuals |
| `learner-profile.md` (workspace root) | `Default pace`, `Explanation and example preferences`, `Check style`, `Feedback style`, `Accessibility and energy needs`, `General notes` |

`Status` is prose the teaching model writes per concept. The vocabulary is set out in
`docs/superpowers/specs/2026-09-07-subject-curriculum-design.md` ("secure, partial, stale,
unassessed, and revisit"), but **no schema, version stamp or example curriculum is checked in**
(`curricula/README.md`: "This directory intentionally contains no example curriculum"), so both
`4/5` and those words are read.

## The mapping

### LearnHarness → the subject

One session becomes one concept, because it is the only topic grouping the record has.

| LearnHarness | Larry |
| --- | --- |
| `chats/<id>.json` `title` | the subskill's name (id = its slug) and the lesson record's title; a repeated title gets ` (2)` so two sessions cannot share a subskill |
| `createdAt` | the subskill's `last_reviewed`, the lesson's date, the progress row's date |
| `kind`, `messages` count | the lesson record's "What was taught" line |
| a `probe`/`quiz`/`recall`/`explain` call and its `details` | one `evidence[]` entry: `kind: "imported"`, `source: "learnharness-import"`, `session: <chat id>`, `at: answeredAt`, `note` naming the tool, the outcome, the confidence and the question |
| graded answers (right / graded) | the subskill's `level`, 0–3 (rules below) |
| `problem` (statement, `modelSolution`) + `conclude` (`outcome`, `verdict`) | `objectives/<objective>/problems/<call id>.json`: `statement`, `solution`, `created`; `outcome` `solved`→`passed`, `solvedWithHints`/`movedOn`→`partial`, `surrendered`→`failed` (`dismissed` is dropped: no attempt happened); `notes` carries the verdict; one imported evidence entry on the session's concept |
| `graph/nodes.jsonl` `statement` (or `name`), `createdAt`, `provenance[].chatId` | `graph/propositions.jsonl`: `id` `prop_<id without n_>`, `text`, `created`, `sources` `["learnharness:<chatId>"]` |
| `graph/chains.jsonl` | `graph/chains.jsonl`: `id` `chain_<id without arg_>`, `premises`/`conclusion` remapped; a chain with a missing premise or conclusion is left out and reported |
| every session | one row in `curriculum/progress.md`'s concept evidence table (`Status` `3/5 imported`, next action "re-check…"), and the note at the top of the file |
| the objective | created and set active when the subject has none, titled after the subject (LearnHarness has no curriculum layer, so it names no goal); an existing objective is merged into |

### codex-learn → the subject

| codex-learn | Larry |
| --- | --- |
| `progress.md` concept evidence rows | one subskill per `Concept` + one row appended to `curriculum/progress.md` |
| `Status` | the subskill's level: `4/5` → 4, `partial` → 2, `unassessed` → 0; then capped at 3 (table below) |
| `Observed evidence` | the imported evidence entry's note and the row's evidence cell |
| `Date` | `last_reviewed` and the row's date |
| `Next action` | replaced with "re-check with a Larry diagnostic" — an imported level is a claim, not a plan |
| `curriculum-map.md` rows | `curriculum/curriculum-map.md` gains the rows, and `plan.json` gains one node per unit whose `Depends on` cell becomes the edges |
| `subject-curriculum.md` | written over `curriculum/subject-curriculum.md` **only while that file is still the blank template** |
| `learner-notes.md` | appended to `curriculum/learner-notes.md` under `## Imported from codex-learn` (self-reports, never evidence) |
| `learner-profile.md` | written over the library's `learner-profile.md` **only while it is still the blank template** |
| `lessons/<subject>/<date>-<slug>.md` | `objectives/<objective>/lessons/<date>-<slug>.md`: `Foundations established` + `What I now understand` → "What was taught", `Checks and corrections` → "Evidence", `Next frontier` → "Next" |
| `lessons/<subject>/index.md` | not copied: `lessons/index.md` is derived and Larry regenerates it |

One Larry subject holds one curriculum, so one import reads one `curricula/<subject>` folder: the
one that was picked, or the only one in the workspace. A workspace holding several is refused and
they are all named — importing whichever sorts first would put another subject's concepts into the
subject the learner is on. A picked `curricula/<subject>` folder still brings the workspace's
`learner-profile.md` and `lessons/<subject>/` with it, because those live above `curricula/`.

### Level scaling

| Source value | Larry level before the cap |
| --- | --- |
| LearnHarness: no graded answer in the session | 0 |
| LearnHarness: graded answers, none right | 1 |
| LearnHarness: some right, fewer than half | 2 |
| LearnHarness: at least half right | 3 |
| codex-learn `n/5` | n |
| codex-learn `secure`, `mastered`, `independent` | 4 |
| codex-learn `solid` | 3 |
| codex-learn `partial`, `in progress` | 2 |
| codex-learn `stale`, `revisit`, `weak` | 1 |
| codex-learn `unassessed`, `not assessed`, `unknown`, `new`, `none` | 0 |
| codex-learn anything else | 0, and the report says how many statuses it could not read |

Then `min(level, 3)`, and `next_review` is scheduled from the estimate's own interval so the
dashboard offers the re-check. Where the cap lowered a codex-learn level the `progress.md` row reads
`3/5 imported, from 4/5`, so the learner sees both the estimate and what their old record claimed.

## What cannot map (and why)

1. **No entry can be a Larry `pass`.** Both records were produced under another tool's rules; none
   distinguishes Larry's unprompted recall from a prompted check, so nothing imports as graded and
   every level stays an estimate until a Larry question earns it.
2. **LearnHarness has no subskill tree.** Sessions are the only topics, so a learner who studied one
   subject across five sessions gets five subskills, and a repeated session title gets ` (2)`.
   Splitting or merging them is the tutor's job in the Diagnose phase.
3. **LearnHarness's graph is not mastery.** A proposition is an assertion the material made, not
   something the learner demonstrated; it is imported as graph material
   (`graph/propositions.jsonl`) and never as evidence.
4. **The session plan (`tree`) is not imported.** LearnHarness's own format reference calls it
   "session scaffolding", and its visited state "not proof of mastery". Only codex-learn's
   curriculum map has a dependency structure worth a `plan.json`.
5. **LearnHarness's `confidence` becomes words.** Larry's evidence has no confidence field, so the
   number is kept in the note ("correct, confidence 80%") for the tutor to read, not in a column.
6. **`graph/sources.json` cannot fill `sources/catalog.md`.** It holds `filePath` references
   (`"learn.db"`, an absolute path) to material that lives outside the data folder; Larry's catalog
   wants the files themselves.
7. **Practice outcomes are an interpretation.** `solvedWithHints` and `movedOn` both become
   `partial`, `surrendered` becomes `failed`, and `dismissed` is dropped. There is no exact
   equivalent, and the learner's thinking traces are not carried across.
8. **codex-learn's statuses are prose.** `secure` → 3 and `partial` → 2 are judgements; the cell's
   own wording and evidence stay in the note and the progress row so a person can check the call.
9. **`sources/catalog.md`, `sources/index.md` and `lessons/<subject>/artifacts/` are not copied.**
   They are locators and links; the material they point at is not in the curriculum folder.
10. **Nothing about cost, providers or models moves.** LearnHarness `settings.json`, `jobs/`,
    `turns`, `extractions`, `graph/coverage.jsonl` and `graph/sessions.jsonl` are bookkeeping, not
    learning; codex-learn's `.claude/` and `.codex/` adapters configure another harness.

## Gaps in the references (stated, not invented)

- LearnHarness's `data-format.md` defines no mastery scale and does not list the `conclude`
  `outcome` enum; the enum is in `src/agent/tools/practice.ts` (`solved`, `solvedWithHints`,
  `movedOn`, `surrendered`, plus the synthesized `dismissed`), which is what the importer reads.
- codex-learn ships **no example curriculum** and no schema for `progress.md`; the table shapes are
  the templates in `curriculum-files.md`, and `Status` semantics are only in the design spec quoted
  above. `n/5` is nowhere in that checkout either: both spellings are read because the reference
  fixes neither, and anything outside them reads as level 0 and is reported.
- Neither format stamps a version on `progress.md`-style files, so an unreadable row is skipped
  rather than guessed at. LearnHarness chat records are versioned 1–2; a record stamped newer is
  refused with its version in the report.

## Trying it by hand

```text
# both built-in samples, into a scratch library under target/tmp
TMPDIR=$PWD/target/tmp cargo run -p larry-library --example import_demo

# or a real record, or several: one subject each, same scratch library
TMPDIR=$PWD/target/tmp cargo run -p larry-library --example import_demo -- "$LEARNHARNESS_DATA" "$CODEX_WORKSPACE"
```

With no arguments the example builds the samples under `target/tmp/import-sample` — a LearnHarness
`data` folder whose records are shaped field by field from `tests/fixtures/golden-data` in the
LearnHarness checkout, and two codex-learn workspaces (the `curricula/<subject>/` templates filled
in beside the `learner-profile.md` and `lessons/<subject>/` records; the second holds two
curricula) — imports each into a subject of the scratch library at `target/tmp/import-lib`, prints
the reports, and reads every subject back through the library's own readers (the app's read path),
so a subject the import wrote is shown to open. It then imports both again, to show that a second
run writes nothing twice, and imports the two-curriculum workspace to show the refusal.

Each subskill line in that read-back prints the level, how many evidence entries it holds, and how
many of them are **countable passes** — which is zero after an import, by construction.

Named arguments import whatever folders were given, one subject each, in the same scratch library.

In the app: a subject's dashboard → **Import progress…** → pick the LearnHarness `data` folder (or
the folder above it) or the codex-learn workspace (or one `curricula/<subject>` folder). The import
runs off the UI thread, a toast shows the summary, and the page rereads the library.
