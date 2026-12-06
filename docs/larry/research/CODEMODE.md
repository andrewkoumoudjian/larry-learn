# Code mode for Larry's MCP server — spike findings

**Worker:** R1 (codemode spike) · **Crate:** `crates/larry-codemode` · **Question:** should Larry's MCP
server expose *code mode* — a typed API plus one script-running tool — instead of (or alongside) the 14
individual `learn_*` tools?

**Short answer: yes, for the file-shaped reads and writes; no, for `learn_ask` and everything that blocks
on the learner or owns a decision the learner must see.** The engine can do it headlessly today, at
0.1–0.4 ms per run, and the strict level rules survive in the host. §6 is the design; §2–§5 are the
evidence.

---

## 1. What code mode is, and what the two primary sources claim

**Cloudflare, "Code Mode: the better way to use MCP"** (Kenton Varda, Sunil Pai; Sept 2025,
<https://blog.cloudflare.com/code-mode/>):

- The whole idea: "Convert the MCP tools into a TypeScript API, and then ask an LLM to write code that
  calls that API."
- Two claims that matter for Larry. (1) "agents are able to handle many more tools, and more complex
  tools, when those tools are presented as a TypeScript API rather than directly", because "LLMs have seen
  a lot of code. They have not seen a lot of 'tool calls'" — tool calling is a synthetic token format.
  (2) Chaining: with direct tool calls "the output of each tool call must feed into the LLM's neural
  network, just to be copied over to the inputs of the next call, wasting time, energy, and tokens."
- MCP's remaining value is *uniformity*: "a uniform way to connect to and learn about an API", with
  connectivity, authorization and documentation handled out of band — so code mode still gets its tools,
  docs and auth from MCP, it just doesn't present them as tool defs.
- Mechanics: the agent is given **one** tool; the script runs in a V8 isolate with no Internet
  (`fetch`/`connect` throw); the only reachable capability is the generated API, each call an RPC back to
  the agent loop; results come back "by invoking `console.log()`".
- Isolates: "start in a handful of milliseconds using only a few megabytes", cheap enough to make one per
  snippet — "no need to pool ... just create it, on demand, run the code, and throw it away."
- Security model: access through `env` **bindings** (live objects), not through the network. "Limiting
  access via bindings is much cleaner than doing it via, say, network-level filtering"; the binding "hides
  API keys ... the AI cannot possibly write code that leaks any keys."
- Honest limitation they state: "Currently, the entire API is loaded, but future improvements could allow
  an agent to search and browse the API more dynamically."

**Anthropic, "Code execution with MCP"** (Adam Jones, Conor Kelly; Nov 2025,
<https://www.anthropic.com/engineering/code-execution-with-mcp>):

- Two distinct costs: tool **definitions** load into context up front, and **intermediate results** pass
  through the model ("the full call transcript flows through twice"; a two-hour transcript ≈ 50k extra
  tokens).
- Measured win: presenting tools as a filesystem of `.ts` files and loading only what is needed drops
  usage "from 150,000 tokens to 2,000 tokens—a time and cost saving of 98.7%".
- Best practices they name:
  - **Progressive disclosure**: a filesystem tree the model lists and reads, *or* a `search_tools` tool
    with a `detail` level (name only / name+description / full schema).
  - **Filter before returning**: `getSheet` 10,000 rows → filter in the environment, `console.log` five.
  - **Control flow in code**: loops, conditionals, retries, `while (!found) { … await sleep }` instead of
    chained calls; also cuts time-to-first-token.
  - **Privacy**: intermediate data stays in the environment; the harness can tokenize PII so it never
    reaches the model.
  - **State and skills**: write files to resume; keep working code as reusable functions with a `SKILL.md`.
- Their caution, which the Larry design has to answer: "Running agent-generated code requires a secure
  execution environment with appropriate sandboxing, resource limits, and monitoring. These infrastructure
  requirements add operational overhead and security considerations that direct tool calls avoid."

**Where the two sources disagree in emphasis, and which one Larry should follow.** Cloudflare loads the
whole generated API and treats isolation as solved by isolates; Anthropic prefers lazy loading through a
filesystem or `search_tools`, and warns about operational cost. Larry's API is *small* (14 operations for
one subject), so loading it whole is defensible (§6.1) — that is the Cloudflare shape, with Anthropic's
filtering discipline written into the tool description and the `.d.ts`.

---

## 2. Engine: what PsychoScript actually is

`psychoscript` 0.2.1 (`anomalyco/psychoscript`, rev `9586ffb`, pinned in `Cargo.lock` as a dependency of
`rune-psychoscript`). Two crates:

| Crate | What it is | Needed for code mode |
| --- | --- | --- |
| `psychoscript` | The VM: parse, compile, run, host calls, limits. No UI, no Rune, no wgpu. | **Yes** — this is what the spike uses |
| `rune-psychoscript` | The same VM plus `@rune/ui`, `Script`, tasks, workers, hot reload; `default-features = false` drops `rune` | Only for widgets (§7) |

Verified from the source (`crates/psychoscript/src/`) and confirmed by running it (§5):

- **Headless.** `Runtime::make().globals(..).limits(..).execute(code)` — no window, no GPU, no event loop.
  `Outcome { result, logs, warnings, truncated, metadata }`. Rune's wrapper only needs a window for *UI*
  scripts (`rune-psychoscript`'s `ScriptOptions::with_ui(false)` exists for exactly this, "headless/non-UI
  VMs (such as background app halves)"). Code mode takes the bare crate, so `rune` never enters the MCP
  server's dependency graph.
- **Host bindings** are ordinary Rust closures: `HostFunction::new(|args: Vec<HostValue>, &Call| …)`,
  `::new_async(..)` for a promise, `::direct(..)` for zero-copy values, `Namespace::new(keys, resolve)` for
  a lazy namespace. They are installed as **globals** through `Runtime::globals(|run| [(name, HostValue)])`,
  which is called once per run (and again on resume), so a binding can key on the run. This is a cleaner
  seam than `ScriptOptions::setup`, which is the UI wrapper's version of the same thing.
- **Async works**: `await`, `async function`, `Promise.all/allSettled/race/any`, `.then/.catch/.finally`,
  sync **and async generators** with `yield*`, `for await...of`; top-level `await` and top-level `return`.
  Verified by probe (§5.2). An async host function reaches the script as a promise the script awaits.
- **TypeScript is rejected by the VM**, on purpose: "TypeScript-only syntax is rejected rather than
  stripped before execution" (`interpreter-support.md`, *Source and execution model*). Types must be erased
  before the VM sees the script.
- **oxc can do the erasure.** oxc 0.159 (`oxc_parser`, `oxc_ast`, `oxc_ast_visit`) is already in
  `Cargo.lock`; Rune's own `rune-psychoscript/src/transform/` does exactly this for plugin `.ts` files, but
  it is `pub(crate)`, so it is not reachable from another crate. The spike has a reduced version
  (`src/strip.rs`, ~230 lines): annotations, `as`/`satisfies`/`!`, type arguments, `<T>x`, interfaces, type
  aliases, `enum`/`namespace`/`declare`. It **blanks spans to spaces instead of deleting them**, so line
  and column numbers in a stack trace are the ones the model wrote. Syntax it doesn't handle is left in
  place and fails loudly in the VM, which names the rejected node and its line.
- **Limits** (`Limits` in `diagnostic.rs`):

  | Limit | Meaning | Fires as |
  | --- | --- | --- |
  | `timeout_ms` | active time per run, host calls included, across resumes | `TimeoutExceeded` |
  | `slice_ms` | compute between host calls (or from the start) | `SliceExceeded` |
  | `max_heap_bytes` | reachable heap, not process memory | `MemoryLimitExceeded` |
  | `max_output_bytes` | result + logs returned | `truncated: true` |
  | `max_value_depth` | nesting across the boundary (default 32, max 256) | `TypeError` |
  | `max_source_bytes` | script size (default 256 KiB) | `ParseError` |
  | `clock` | `Clock::Wall` or `Clock::ThreadCpu` | — |

- **Errors are good enough to hand back verbatim.** A failed run's message is what Node prints for an
  uncaught error, minus the source excerpt: `name: message` then `    at f (<program>:3:3)` frames;
  `Diagnostic.location` is the innermost frame. A host `Failure` keeps its own kind (`LarryRule` in the
  demo), so the model sees *which rule* refused, plus `suggestions` as separate fields. Parsing,
  timeout and memory failures are deliberately **not catchable** by the script.
- **Sandbox surface**, verified: `fetch`, `setTimeout`, `setInterval`, `eval`, `process` do not exist;
  `require("fs")` throws `Cannot import "fs": this runtime doesn't provide it.`; `new Date()` **does** exist
  (the clock is visible — see §6.4); recursion past the native stack budget is a `RangeError`.

### 2.1 Two limits that bite in practice (both measured)

1. **A blocking synchronous host call is not interruptible.** A script calling a host function that sleeps
   300 ms under a `timeout_ms: 100` budget returned *successfully* after 302 ms (probe, §5.2). The timeout
   is checked between interpreter steps; a single step that blocks the thread runs to completion. Whatever
   waits on the learner (`learn_ask`) must therefore never be a code-mode binding.
2. **`Clock::Wall` counts host waits, `Clock::ThreadCpu` does not.** For a desktop app, `Wall` is the right
   default: a script that calls a slow host function cannot hold the run past the budget. `ThreadCpu` is for
   machines whose CPU contention should not time a script out. The spike defaults to `Wall` with
   `slice_ms == timeout_ms`.

---

## 3. Cost, measured

Per-run VM cost, best of 10 trivial runs on this machine, during a build of three other crates:

| Measurement | Value |
| --- | --- |
| Fresh VM + globals + compile for `return 1;` | **0.10 ms** best, 0.40 ms worst (final run: 0.10 / 0.40) |
| A real script (skill-map read, 302 B) | 1.3 ms |
| Search 50 hits, filter, slice 3 (408 B) | 1.3 ms |
| `larry.d.ts` for 3 bindings | 4,201 B, 112 lines |
| TS erasure, 205 B / 2 KB / 20 KB script | 0.08 / 0.23 / 1.44 ms |
| Engine compile+run, 205 B / 2 KB / 20 KB | 0.23 / 2.0 / 7.6 ms |

So a code-mode round trip costs **less than a millisecond of machine time** — the model's own latency
dominates. Cloudflare's "handful of milliseconds" for an isolate is in the same range; Larry does not need
isolates, pooling or a container, because the VM is a pure-Rust interpreter inside the app process (§6.4
explains why that is safe enough here).

The `.d.ts` is the *whole* context cost of the API. 4.2 KB for three bindings; a full 14-operation
`larry.d.ts` should land around 12–15 KB (≈3–4k tokens) — **an estimate, not a measurement**: the real
number comes when `larry-mcp` registers its full surface.

---

## 4. What the spike contains

```
crates/larry-codemode/
  src/lib.rs        public surface: CodeMode, Registry, Ty, Budget, RunReport
  src/binding.rs    the typed registry (name, doc, param/return schemas) + larry.d.ts generation
  src/host.rs       sample Larry API: skillmap.get, evidence.add, kb.search, the doctrine in Rust
  src/runtime.rs    CodeMode: one tool, per-run budgets, script -> {result, logs, limits, errors}
  src/strip.rs      TypeScript erasure with oxc, line-preserving
  examples/codemode_demo.rs    the six scripts of §5.1
  examples/engine_probe.rs     the capability and limit probe of §5.2
```

Bindings are declared once and used three ways: to build the `larry` host object, to generate
`larry.d.ts`, and to build the single MCP tool's description (`CodeMode::tool()`). A binding the host does
not install cannot be documented, and a binding not in the registry cannot be called.

---

## 5. Spike output

Everything below is `cargo run -p larry-codemode --example …` with
`CARGO_TARGET_DIR=…/target/larry-codemode`. Full transcript: `target/larry-shots/codemode-demo.txt`.

### 5.1 `codemode_demo` — four required scripts, two more

```
--- 1. simple call ---
  -> ok=true elapsed=1.3 ms script=302 B (from 302 B TS) truncated=false
  log: 3 of 3 subskills below level 4
  result: [{"id":"moves","level":2},{"id":"borrows","level":1},{"id":"drop","level":0}]

--- 2. composition with filtering ---
  | const hits = larry.kb.search("why does moving a value break my loop", { k: 50 });
  | const short = hits.filter(…).slice(0, 3).map(…);
  -> ok=true elapsed=1.3 ms
  log: searched 50, kept 3
  result: {"searched":50,"citations":["p. 20: …","p. 27: …","p. 34: …"]}

--- 3. infinite loop, killed by the time limit ---
  -> ok=false elapsed=500.2 ms
  error: [TimeoutExceeded] Execution timed out after 500ms.

--- 4. a thrown error, with the line and what to do ---
  | larry.evidence.add({ subskill: "moves", kind: "observed", result: "excellent" });
  -> ok=false elapsed=0.3 ms
  error: [LarryRule] Error: evidence.add: unknown `kind` "observed".
    at <program>:3:1
  at: line 3, column 1
  hint: kind: "diagnostic" … hint: kind: "teachback"

--- 5. heap limit ---
  -> ok=false elapsed=16.2 ms
  error: [MemoryLimitExceeded] Execution exceeded its memory limit of 8388608 bytes.

--- 6. the doctrine accepts evidence, not grades ---
  log: level 2 -> 2, raised=false, missing: 1 more pass(es) after the last change; one unprompted pass (prompted: false)
  log: level 2 -> 3, raised=true: The evidence rule is satisfied: the level rose from 2 to 3.
```

Script 2 is the whole argument for code mode in one line: **50 hits enter the sandbox, 3 citations leave
it.** Script 6 is the argument that code mode does not weaken the doctrine: the model wrote the evidence
record, and the host — not the script — moved the level.

### 5.2 `engine_probe` — capabilities and limits, checked

```
async host call, awaited                       1.15ms  42
Promise.all over two host calls              264.83µs  84
async function + try/catch                   230.84µs  1
sync generator                               106.11µs  [1,2]
async generator + for await                  140.73µs  [1,2]
clock is visible                             116.42µs  "string"
fetch is absent                               71.48µs  "undefined"
setTimeout is absent                          53.45µs  "undefined"
require('fs') is refused                     123.65µs  "Cannot import \"fs\": this runtime doesn't provide it."
deep recursion is a RangeError                 3.70ms  "RangeError"

sleeping host call under a 100 ms budget: None after 302.19ms      <- not interrupted
  205 B script: erase  82.64µs  run 228.96µs
 2005 B script: erase 229.24µs  run   2.03ms
20005 B script: erase   1.44ms run   7.57ms
uncaught host failure: kind=LarryRule location=Some((1, 1))
message: Error: no\n    at <program>:1:1
```

Note the last one: the JS value thrown is an `Error` (so `catch (e) { e.message }` behaves), while the
*diagnostic kind* the app and the model see is the host's `LarryRule`. Both are useful; the kind is what a
tool result should carry.

---

## 6. Recommended design for Larry

### 6.1 Shape: one tool, the whole API, small enough to load

Add **one** MCP tool, `learn_code`, registered next to the direct tools:

- `script` (string, required): TypeScript program body. Top-level `await` and `return` allowed.
- `intent` (string, optional): one line, kept in the transcript so a session replay reads like a story.
- Result shape: `{ok, result, logs[], truncated, elapsedMs}` or `{ok:false, error:{kind, message, line,
  column, suggestions[]}, logs[]}`. The model sees **only** what the script returned.

Progressive disclosure, when the API outgrows one page: keep `learn_code` and add
`learn_code_help(path?)` returning `larry.d.ts` whole or by section (`larry.kb`, `larry.evidence`, …), which
is Anthropic's `search_tools`-with-detail pattern in a shape that costs nothing until used. With 14
operations Larry does not need it yet; loading the whole API is ~3–4k tokens once per session, and it
replaces 14 JSON schemas rather than adding to them.

### 6.2 Which operations move, which stay

Rules of thumb, applied to the 14 tools in `crates/larry-mcp/src/tools/`:

| Stays a direct MCP tool | Why |
| --- | --- |
| `learn_ask` | **Blocks on the learner** in the question dock — minutes, not milliseconds, and the model must see the answer as a *tool result* with the dock's affordances (options, confidence, the hidden reference answer). Verified: a blocking sync host call is not interruptible by the time limit. Also the UI must know a question is outstanding; that is a protocol fact, not a script detail. |
| `learn_objective_create`, `learn_skillmap_init` | Own a **decision the learner is shown and can veto** (a new objective on disk, levels from placement). The app should render and confirm it; a script that silently creates an objective is the wrong affordance. |
| `learn_progress_render` | Renders Larry-owned UI (the ASCII/markdown progress table), not data the model should filter. |

| Moves behind code mode | Why |
| --- | --- |
| `learn_context` | Pure read; a script can read it once and use four fields. |
| `learn_review_due` | Read; usually followed by "pick two" — filtering in the script is the point. |
| `learn_evidence_add` | Write, validated by the host (§6.3). The win is the *loop*: read map → ask → record per subskill, one round trip. |
| `learn_skillmap_update` | Its rule-checking moves **into the host** as `skillmap.apply(grant)`-style validation; the model may propose, the host decides. This is where code mode must not weaken the plan's §3.1 rules. |
| `learn_plan_set`, `learn_plan_advance` | Graph edits with validation; a script can build the whole DAG from a curriculum in one call instead of N. |
| `learn_problem`, `learn_conclude` | Read/write pair on one problem: commit the solution, then reveal. Composition is natural. |
| `learn_lesson_save` | One write, but its inputs come from everything above; keeping it in code mode avoids re-sending the record through the model. |
| `learn_graph_add` | Appends propositions/chains; batching is the win. |

The split is not "reads vs writes": it is **"may the host decide this alone, or must the learner see it?"**
Everything the host can validate alone moves; everything that produces a *visible, interactive, or
irreversible-to-the-learner* object stays a direct tool.

### 6.3 The doctrine survives because the host computes it

This is the part that answers "the strict level rules live in the tool, so they hold under any model"
(PLAN §1). In code mode there is no per-tool JSON schema to enforce, so enforcement moves into the binding
implementation — demonstrated in `src/host.rs`:

- `evidence.add({subskill, kind, result, prompted?, note?})` validates the subskill id against the map,
  the `kind` against the seven allowed kinds, the `result` against `pass|partial|fail`, and refuses with a
  `Failure` that carries suggestions (`kind: "diagnostic"`, …). Verified in demo script 4.
- The **level is not a script-set field**. `evidence.add` returns `{levelBefore, levelAfter, raised,
  lowered, reason, blockedBy[]}`; `raised` is computed from the evidence that came after the last change
  (2 passes, one unprompted; level 5 also needs a teachback pass and an edge-case assessment; a failed
  review drops one). Verified in demo script 6: one pass is refused with *both* missing conditions named.
- The rules themselves are data: `skillmap.get().rules` returns them, so the model reads the doctrine from
  the host's answer rather than from a prompt that a provider might drop.
- Any operation that must be confirmed by the learner returns a *pending* object the app resolves — or,
  better, stays a direct tool (§6.2).

The general rule: **a code-mode binding may accept data and return facts; it may not accept a verdict.**
"Record that they passed" is data. "Set the level to 4" is a verdict, and there is no binding for it.

### 6.4 Security model

Layered, and every layer is something the spike verified rather than hoped:

1. **Capability, not filtering** (Cloudflare's binding argument): the sandbox has no filesystem, no
   network, no process, no timers — `fetch`/`setTimeout`/`require("fs")` are absent, and the only globals
   are the registry's own. Verified in §5.2. There is no path list to audit.
2. **The VM is an interpreter, not a JIT.** No `unsafe` in `psychoscript`'s public surface (`#![deny(unsafe_code)]`
   in the crate root; `thread_clock` is the one audited module), so a script cannot corrupt the host's
   memory. A native stack budget turns runaway recursion into a `RangeError`.
3. **Budgets per run**: wall-clock timeout, compute slice, heap cap, output cap, script size (§2). The demo
   kills `while (true) {}` in 500 ms and a heap hog in 16 ms.
4. **The residual risk is time, not data.** Two verified holes: a blocking synchronous binding is not
   interruptible (§2.1), and `new Date()` leaks the clock (fine, but it means a script is not
   deterministic — do not cache results by script hash). Never put a blocking binding behind code mode;
   keep `Wall` as the clock.
5. **No tokens to leak** (Cloudflare's point, which applies literally here): the app's credentials — model
   API keys, provider auth — live in the ACP/provider layer, not in any binding. A script cannot print what
   it cannot reach.
6. **Auditability**: every run is a string the app already has (`script`, its result, elapsed, the
   truncated flag). Store it in the session transcript next to the tool call, as
   `<subject>/sessions/<id>.jsonl` already does for ACP updates. That is the "monitoring" Anthropic asks
   for, at the cost of one JSONL line.
7. **Prompt injection**: a script is model output, so a poisoned textbook passage could steer it. The
   sandbox limits the *blast radius* (no network, no files, validated writes), and an inserted instruction
   can at worst record false evidence through a validated door — which the review schedule is designed to
   catch. Do not add a binding that writes files or fetches URLs.

### 6.5 What the model is told

The single tool's description carries the `.d.ts` verbatim plus the contract (script shape, logs are the
only channel, filter before returning). `CodeMode::tool()` emits it; `larry-mcp` should register exactly
that, with the description's first paragraph kept short so a client that truncates long descriptions still
shows the point.

---

## 7. Widgets: could the tutor ship native interactive demos?

**What exists.** `rune-psychoscript` renders `rune::El` straight from JS: `module.exports.render(view)`
builds `ui.col(...)`, `ui.row(...)`, `ui.text(...)`, with `onPress` handlers, `view.Memo`, hot reload, and a
250 ms per-entry watchdog. opencode-rune already runs these VMs (`crates/opencode-plugin-runtime` uses
`Script`, `HostCtx`, and even `psychoscript::Runtime` directly in `chunk.rs`), and the app renders plugin
surfaces. Separately, `ui.genUi` (session-view's `genui`, `rune_parts::outline` + `catalog`) draws a
```` ```ui ```` fence as a **native mock interface** — 18 parts (`row`, `col`, `box`, `screen`, `phone`,
`arrow`, `title`, `text`, `item`, `kv`, `say`, `tools`, `from`, `toggle`, `button`, `field`, `chips`,
`rule`) with tones and animated controls. That is the whole of what a *message* can draw today: Markdown,
Mermaid (native, `rune-mermaid`), and that outline.

**Assessment.**

- The engine is not the obstacle. `Script::new(name, sources)` is cheap; `render_uncached(name, dark) -> El`
  needs no window; `poll(now, &mut Tx)` is what makes a widget live. A widget is a `.ts` module plus a
  poll+render slot.
- The **gap is a host for it**: the timeline has no script-owned part. A `Sequence` block that owns a
  `Script`, polls it on the frame clock, and renders `script.view(&cx)` is a new session-view part with
  lifecycle (reload, teardown, focus, find/select semantics for text it draws). That is a real feature, not
  a glue change — but it is the same shape as the existing plugin hosting, and `rune-parts` already shows
  how to keep an outline's text findable.
- **`ui.genUi` covers "explain this interface/screen", not "sweep this parameter".** It draws frames,
  items, toggles and buttons; it has no slider, no plot, no numeric readout, and no state that changes what
  it draws. LearnHarness's `demo` (`50-demos.md`: "a parameter to sweep, a process to animate, a
  distribution to sample") needs exactly that, which is why it reaches for single-file HTML and a browser
  engine. PsychoScript widgets are the only in-app candidate that can replace that without shipping a web
  view — and they would inherit the theme, the palette, accessibility and the sandbox for free.
- For **static** figures, don't build a widget: Mermaid is native and the `ui` outline handles
  boxes/arrows/labels. Reserve script widgets for interaction.
- **Not done here:** the requested `target/larry-shots/codemode-widget.png`. Rendering one needs the
  `rune` crate (wgpu, winit, parley, accesskit) built in this worker's target dir plus a headless snapshot
  path (`--snap` on a Rune app's `Runtime`). On this shared 4-core machine, with three other workers
  compiling and the plan's disk rule, that build was not a defensible cost for one PNG. The engine-level
  facts above are read from `rune-psychoscript`'s source, not measured by rendering.

---

## 8. Generated `larry.d.ts` (verbatim, from the registry)

Written by the demo to `target/larry-shots/larry.d.ts` (4,201 B, 112 lines). Header elided here; full text
in that file.

```ts
/** What kind of check produced a piece of evidence. */
type EvidenceKind = "diagnostic" | "check" | "recall" | "review" | "practice" | "assessment" | "teachback";

/**
 * How the learner did: `pass` earns a level, `partial` keeps the question open, `fail` on a review lowers a level.
 */
type EvidenceResult = "pass" | "partial" | "fail";

/**
 * One answer, recorded. `prompted: false` means the learner brought it up unprompted, which is what independent recall looks like.
 */
interface LarryEvidence {
  /** A subskill `id` from `skillmap.get()`. */
  subskill: string;
  /** What kind of check this was. */
  kind: EvidenceKind;
  /** How it went. */
  result: EvidenceResult;
  /** Did you ask for it? Defaults to true. */
  prompted?: boolean;
  /** One line the lesson record keeps: the misconception or the exact answer. */
  note?: string;
}

/** What the host did with the evidence. `raised` is the host's decision, never the script's. */
interface LarryEvidenceAck {
  accepted: boolean;
  subskill: string;
  evidenceCount: number;
  levelBefore: number;
  levelAfter: number;
  raised: boolean;
  lowered: boolean;
  /** Why the level did or did not move, in words a model can act on. */
  reason: string;
  /** What is still missing before the level can rise. */
  blockedBy: string[];
  nextReview?: string;
}

/** One subskill and the level it has earned so far. */
interface LarrySkill {
  id: string;
  name: string;
  /**
   * 0 unaware, 1 heard of it, 2 can follow along, 3 can do with help, 4 can do independently, 5 can teach it back.
   */
  level: number;
  evidenceCount: number;
  lastReviewed?: string;
  nextReview?: string;
}

/**
 * The objective's map. `rules` is the doctrine, read from the host rather than the prompt, so it holds for every provider.
 */
interface LarrySkillMap {
  topic: string;
  targetLevel: number;
  subskills: LarrySkill[];
  rules: string[];
}

/** One passage from the learner's sources. `locator` is what a citation shows. */
interface LarryKbHit {
  id: string;
  title: string;
  snippet: string;
  score: number;
  source: string;
  locator: string;
}

/** The API a code-mode script runs against. */
declare const larry: {
  skillmap: {
    /**
     * Reads the subject's skill map: the target level, every subskill with its earned level, when it was last reviewed, when it is due, and the rules that govern levels. Read it before deciding what to teach or test.
     */
    get(): LarrySkillMap;
  };
  evidence: {
    /**
     * Records one piece of evidence about one subskill, as the learner's answer showed it. Returns the level before and after, and why it did or did not move. Evidence is the only thing that moves a level.
     */
    add(entry: LarryEvidence): LarryEvidenceAck;
  };
  kb: {
    /**
     * Searches the subject's sources. Returns up to `k` hits (default 5) with a locator and a short snippet. Hits are ordered by score, best first; filter them in the script and log only what you need.
     */
    search(q: string, opts?: { k?: number }): LarryKbHit[];
  };
};
```

The doc comments are the registry's doc strings, so the model's API reference and the host's error messages
can never drift apart.

---

## 9. Verified versus assumed

| Claim | Status |
| --- | --- |
| The VM runs headless, no window/GPU | **Verified** — the demo and probe run with only `psychoscript` linked |
| Host bindings are plain Rust closures registered as globals | **Verified** — three bindings, called from scripts |
| `await`, async host calls, `Promise.all`, generators, `for await` | **Verified** — probe |
| TypeScript is rejected by the VM; oxc can erase it | **Verified** — the VM's own matrix, and `strip.rs` erasing the demo scripts (TS in, TS-sized JS out, line numbers kept) |
| Time limit kills infinite loops; heap limit kills retention | **Verified** — 500 ms and 16 ms |
| A blocking sync host call is *not* interrupted by the time limit | **Verified** — 300 ms sleep under a 100 ms budget returned normally |
| Error messages carry `file:line:col` + Node-style stack + suggestions | **Verified** — demo script 4, probe |
| Per-run VM cost ≈ 0.1–0.4 ms | **Verified** on this machine, under build load |
| `fetch`/timers/`require("fs")` absent, `Date` present | **Verified** — probe |
| A full 14-operation `larry.d.ts` is ~12–15 KB | **Assumed** — scales linearly from 3 bindings; measure when registered |
| Code mode costs fewer tokens than 14 tool schemas *for Larry* | **Assumed** — follows from the two sources and the 4.2 KB measurement, not A/B tested with a real model |
| Models write better `larry.evidence.add` calls than `learn_evidence_add` arguments | **Assumed** — the sources' central claim; Larry has not measured it |
| A `rune`-built widget can be snapshotted headlessly to PNG | **Plausible, not done** — `render_uncached` needs no window, but the `rune` build was out of budget §7 |
| The slice limit (`slice_ms`) is useful on top of `timeout_ms` | **Assumed** — both are set to the same value in the spike; their difference only matters once binding calls are slow |

---

## 10. Open questions for the orchestrator

1. **One engine, two lifetimes.** `larry-mcp` (worker C) and the code-mode registry must not fork: the
   registry belongs in `larry-codemode`, but the *implementations* should delegate to `larry-library`'s
   read model/writers exactly as `larry-mcp`'s direct tools do. The seam is `Registry::bind(Binding,
   HostFunction)` — a thin second registration over the same functions.
2. **Where does `learn_code` live?** Next to the 14 tools in `larry-mcp`, gated by a mode setting
   (`larry.codeMode`: off / alongside / only), so a provider that struggles with long tool descriptions can
   keep the direct tools.
3. **Doctrine drift.** `larry-library` already owns the evidence rules; the spike reimplements two of them
   to prove the seam. The real host must call `larry-library`'s rule code, not a copy — otherwise code mode
   becomes a second, weaker gate.
4. **Widget host.** If the tutor should ship interactive demos, the decision is a `session-view` part that
   owns a `Script` (poll + render + reload), not a new engine. Worth a spike of its own, together with the
   question of whether `ui.genUi` should grow a `slider`/`plot` part instead.

---

## 11. Orchestrator decisions (2026-12-05)

The tool list in §6.2 predates SOCRATIC.md v2, and SOCRATIC.md wins where they disagree.

1. **Adopted:** one `learn_code` tool in `larry-mcp`. The bindings registry lives in `larry-codemode`, and every
   binding delegates to `larry-library`. The spike's re-implemented level rules (`host.rs`) are **deleted** in
   favour of `larry_library::evidence::can_raise` / `SkillMap::record_grade`. There must be exactly one gate.
2. **Direct tools only (never in code mode):** `learn_ask`, `learn_grade`, `learn_explain`, `learn_phase`,
   `learn_skillmap_update` (the raise request), `learn_objective_create`, `learn_skillmap_init`,
   `learn_state_export` / `learn_state_import`. These tools block on the learner, are the elenchus gate, or are verdicts the
   learner sees. §6.3's rule covers this: "a binding may accept data and return facts; it may not accept a
   verdict". Grading is a verdict.
3. **No evidence writes in code mode.** `told` is written only by `learn_explain`. Code mode's
   `evidence` namespace is read-only (`list`, `since_last_change`, `misconceptions`).
4. **Behind code mode:** context and map reads, review-due queries, `kb.search` / `kb.anchors`, plan
   reads and validated plan edits, the problem bank (`problems.get`, solutions stay hidden until `conclude`),
   `graph.add` batching, and lesson-record drafting.
5. **Setting:** `larry.codeMode = alongside` (default) | `only` | `off`, per subject (VISION P3).
6. **Widgets (§7):** deferred to a follow-up spike that adds a script-owned session-view part. Static
   figures use Mermaid and the `ui` outline.
