# `fixtures/larry` — the sample data every surface is drawn against

Three fixtures, all checked into git so a screenshot, a story or a manual run never depends on the
machine it happens on.

| Path | What it is | How to use it |
| --- | --- | --- |
| `library/` | a whole Larry library: two subjects, three objectives, real evidence trails, lessons, problems, graph, sessions, sittings | point the app's library root at `fixtures/larry/library`, or open it with `larry-library` |
| `socratic-session.json` | one desktop `--fixture` run: a Socratic Learn sitting on "Linear Algebra › Basis", blocked on one question in the dock | `cargo run -p opencode-desktop -- --fixture fixtures/larry/socratic-session.json` |
| `viz/` | six live visuals: cart kinematics, vector addition, a derivative with its tangent, 2×2 eigenvectors, normal sampling, and a `String` moved versus borrowed | paste one into a ```` ```viz ```` fence, or run `learn_viz_check` on it |

The library and the sitting are dated: the story starts on 2026-11-01 and its "today" is 2026-12-05, the day the basis
sitting above is running. The library's `fixtures/larry/library/linear-algebra/sessions/`
contains that same sitting (`ses_01j9m4q7b3k2c8xr5d6nvw0t`), so the desktop fixture and the library
are the same afternoon seen from two sides.

## Regenerating the library

```sh
nice -n 19 env CARGO_TARGET_DIR=target/larry-library \
  cargo run -j 2 -p larry-library --example sample_library
```

The example wipes `fixtures/larry/library` and rebuilds it through `larry-library`'s writers, then
reads it back through the read model and prints the summary it was built against: phases, levels,
the review queue and four `can_raise` refusals. Nothing is asserted; a wrong shape shows up in that
printout. `docs/larry/LIBRARY_FORMAT.md` describes every file it writes.

## The desktop fixture

`socratic-session.json` is in the format `apps/desktop/src/app.rs` reads for `--fixture`: `now`,
projects, sessions, per-session `messages`, `tabs`, `running`, `requests`, the `question` the
question dock shows, the `stream` that plays when the session opens, and the `reply` that plays on
the next send. The sitting it shows:

- the learner opens the sitting, and the transcript already holds the loop: a `predict` that was
  wrong, a `learn_explain` **refused** ("ask a narrower question first"), the narrower question that
  was also wrong, the `learn_explain` that was then allowed, two guided checks, a spaced re-test and
  a `challenge` — then `learn_grade` and `learn_skillmap_update` with the level change `basis 2 -> 3`
  and the re-rendered map as the tool result;
- the live turn is the tutor asking **one** question (`learn_ask` on `coordinates`, `q_0040`), which
  is why the run stays busy, the dock holds one field, and the transcript has no closing event.

Question ids, sequence numbers and levels match the library fixture's `basis` subskill exactly
(`q_0033`…`q_0039`, `ask_seq` 39, `basis` at 3/5), so the two can be read side by side.

## The six visuals

`viz/*.js` set the quality bar for what the tutor draws (`docs/larry/VIZ.md` §6): monochrome ink with
one accent on the thing that changes, 1–1.5 px strokes, direct labels and no legends, `UI_SMALL`
text, generous margins, each well inside the §4 budget. Every new visual is judged against them.

They are also the API's own examples: a module keeps its state in module scope, draws through
`ui.canvas`, `ui.plot` and `ui.slider`, and animates from `ui.now()`. `learn_viz_check`
compiles and renders each one headless in both themes; run it on a file before trusting a change to
the node contract.
