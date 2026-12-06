# Live visuals: the tutor draws with PsychoScript (binding)

Decided 2026-12-06. Supersedes the open question in research/CODEMODE.md §7 and §10.4.

**No new engine or crate.** Larry adds three things to the existing PsychoScript stack: the drawing nodes (§2),
`opencode_plugin_runtime::inline` (a no-services sandbox profile, a budget and a headless `check` for a script that
arrives in a reply instead of a plugin folder), and the timeline part that hosts it (§3). All three are generic,
so any agent reply can carry one.

The tutor's visuals are **small PsychoScript programs that run in the app**, on the same sandboxed VM, `@rune/ui` bridge and
`opencode-plugin-spec` node contract that the app's plugins use. They are not HTML, a web view or images. They inherit the
theme, the palette, accessibility, reduced motion and the sandbox for free, and they stay live: a slider changes the plot.

## 1. Where a visual comes from

- **In a reply:** a ```` ```viz ```` fence in the assistant's Markdown. The fence body is one CommonJS PsychoScript module that
  exports `render(view)`, like a plugin surface. The transcript stores it, so it survives reload and session/load replay, and it
  works with every ACP provider without a tool call.
- **Before sending:** the MCP tool `learn_viz_check { source }` (larry-mcp). It calls
  `opencode_plugin_runtime::inline::check(source, CheckOpts)`: compile the module headless, render it once in both themes with
  no window, enforce the budget (§4), and return `ok` or exact errors with line numbers. The tutor checks before sending and
  fixes errors until the module passes.
- **Saved to the subject:** `learn_viz_check { source, save_as: "eigen-2x2" }` also writes
  `<subject>/artifacts/viz/<name>.js` (PLAN.md's `artifacts/`). A later fence can say `` ```viz eigen-2x2 `` with an empty
  body to reuse it. The lesson panel can list saved visuals later; that's out of scope here.

## 2. What a visual can draw (contract additions, `opencode-plugin-spec`)

All three are reusable primitives, which ARCHITECTURE's contract-surface rule allows. None is engine-specific. Colours are
**tone words only** (`ink`, `weak`, `accent`, `success`, `warning`, `danger`, `grid`) mapped to `Pal`. The `viz` host rejects `hex()`.

- **`canvas`:** a fixed-aspect vector drawing in its own coordinate box (`viewBox: [x0, y0, x1, y1]`, y up optional).
  - Children are shapes: `line`, `arrow`, `polyline`, `path` (SVG `d` subset: M L C Q Z), `circle`, `rect`, `label` (text at a
    point, `style::UI_SMALL`).
  - Each shape takes `stroke`/`fill` tone, `width` in logical px and `dash`.
  - Built on `rune::canvas_with` (rune `el.rs`), which redraws on resize.
- **`plot`:** axes and data.
  - `x: [min, max]`, `y: [min, max]` (or `"auto"`), optional `grid`, axis labels and a tick count. Ticks take a
    textbook step (1, 2, 2.5 or 5 times a power of ten), whole numbers when the domain is whole numbers, so counts read
    0, 2, 4, 6 and never 0, 1.2, 2.4. A y axis name reserves its own width, so no label draws outside the card.
  - Series: `fn` (a JS function sampled adaptively by the host, at most 512 samples), `points`, `vectors` (origin → tip arrows),
    `area` (fill between a series and 0) and `marker` (one emphasised point with a label).
  - Text uses the app's tokens, ticks in `UI_SMALL` weak ink. It's quiet, in the style of a good textbook figure, not a dashboard.
- **`slider`:** `{ value, min, max, step, label, format, onChange }`, drawn with the app's control styling (same track and thumb
  as the knobs and settings controls), with keyboard support (←/→, Home/End) and a numeric readout in tabular figures.

**Time:** `ui.now()` (seconds, frame clock) drives animation. The host stops ticking when the visual is offscreen or
reduced motion is on, then renders the final frame. Animations are explanatory, like a cart moving or a vector rotating,
never decorative.

## 3. The host (session-view timeline part)

- A ```` ```viz ```` fence becomes a timeline part that owns one script instance. It is explicit-state-machine work:
  `enum VizState { Compiling, Live { script }, Paused { script } /* offscreen or hidden */, Failed { error } }` with `step`.
  Polling happens on the frame clock only while `Live` and visible.
- session-view doesn't depend on the app. It talks to a `VizHost` trait (compile, poll, render), which `apps/desktop`
  implements over `opencode_plugin_runtime::inline` — the runtime module that hosts a script arriving in a reply rather than
  from a plugin folder, on the same `Script`/`ScriptOptions` seam the plugin halves run on. The web build gets the same host.
- **Chrome:** none of its own. The visual sits on the reply's column at `content_w()`, with the same quiet surface and radius
  rune uses for Mermaid diagrams (`opencode_ui::style::DIAGRAM_*`), plus a hover-revealed "View source" toggle that shows
  the fence as a code block.
- **When it fails:** one weak line, "This visual didn't run", and the error under it. The source stays shut until the
  reader opens it behind the same hover-revealed toggle, so a learner never gets a code dump. Never a red box.
- **Sandbox:** `opencode_plugin_runtime::inline`'s `sandbox`: the module gets `@rune/ui` and `view` only. No services,
  network, files, timers beyond `ui.now()` or `require` of other modules (a `require` of anything but `@rune/ui` is a check
  error). There's a per-call watchdog (the runtime's 250 ms), a 16 MiB memory cap and the §4 node budget, counted by the
  runtime's own entry shim as the script draws.

## 4. Budget

- Source ≤ 12 KB and ≤ 400 rendered nodes, with at most 4 sliders and 3 canvases or plots per visual.
- Figure data caps: ≤ 512 shapes per canvas, ≤ 32 series per plot, ≤ 1024 points per series (and ≤ 512 adaptive samples per `fn` series).
- Over budget is a check error with the number, never a silent truncation. `opencode_plugin_runtime::inline` enforces all of
  it as the script draws (stopping at the node that went over via internal `@rune/ui.__budget` hooks rather than mutable globals, and blocking `@rune/signal` and every module other than `@rune/ui`), and `inline::check` reports the counts it used.

## 5. Pedagogy (SOCRATIC.md wins)

- **Predict, observe, explain.** The tutor asks for a prediction first. The visual comes after the learner commits, and the
  learner explains what they saw.
- **No answers while a question is open.** While `learn_ask` has an open question, a visual must not show that question's
  answer. `learn_viz_check` receives the open question's id and the examiner's guard text, and the pedagogy prompt says so
  explicitly.
- **Only when it helps.** A visual is for a parameter to sweep, a process to animate or a distribution to sample. Use Markdown,
  Mermaid or a ```` ```ui ```` outline for static figures.
- **The agent's guide:** a `larry-viz` skill, generated from the contract like `genui/skill.rs` generates `rune-ui`, documents
  the API, the rules above and 3 short exemplars.

## 6. Design (DESIGN.md applies)

- Monochrome ink with one accent: the thing that changes, such as the moving point or the vector being transformed.
- Thin strokes (1–1.5 px), generous margins, labels set like a textbook figure, `UI_SMALL` text.
- No legends when a direct label fits.
- **Exemplars:** six in `fixtures/larry/viz/` set the bar. Every new visual is judged against them:
  1. **Cart:** position, velocity and acceleration, driven by an acceleration slider.
  2. **Vector addition:** tip-to-tail, with draggable-feeling sliders.
  3. **Derivative:** f and f′ with a moving tangent.
  4. **Eigenvectors of a 2×2 map:** the unit circle maps to an ellipse, and the eigen-directions stay put.
  5. **Normal distribution:** sampling, with the histogram converging.
  6. **Rust ownership:** an animated move vs borrow of a `String`, with the stack and heap boxes and the pointer arrow.

## 2.1 Final node API

As implemented in `opencode-plugin-runtime` (`crates/opencode-plugin-runtime/src/viz/`) and declared in
`contract.json` 1.20. Three deviations from §2, all additive, are called out at the end.

### `ui.canvas(props)` — a figure in its own coordinate box

```js
ui.canvas({
  viewBox: [0, 0, 10, 4.5],   // [x0, y0, x1, y1]; its aspect is the figure's
  yUp: true,                  // y counts up from y0 at the bottom (default: down from the top)
  shapes: [
    { kind: "line",     from: [0, 0], to: [10, 0], stroke: "weak", width: 1, dash: [3, 3] },
    { kind: "arrow",    from: [1, 1], to: [3.5, 2.4], stroke: "ink", width: 1.25 },
    { kind: "polyline", points: [[0, 0], [1, 2], [3, 1]], closed: false, stroke: "ink" },
    { kind: "path",     d: "M1 1 C2 3 4 3 5 1 Q6 0 7 1 Z", fill: "grid", stroke: "ink" },
    { kind: "circle",   at: [1, 1], r: 1.6, fill: "ink" },
    { kind: "rect",     at: [6, 1], size: [2, 1], stroke: "weak" },
    { kind: "label",    at: [3.5, 2.4], text: "v₁", anchor: "start", align: "top", stroke: "ink" },
  ],
})
```

- The figure keeps its box's aspect, fills the width it is given and repaints from its laid-out
  size, so a stroke is 1–1.5 points at every size and no host measures anything.
- Every shape takes `stroke` (its ink; a `label`'s text color), `fill`, `width` (points, 1.25
  default) and `dash: [dash, gap]` in points.
- `path`'s `d` is the SVG subset `M`, `L`, `C`, `Q` and `Z`, absolute or relative; parsing stops at
  anything else and keeps what came before, as a browser does.
- `rect` grows right, and up from `at` in a `yUp` box, the way a figure draws one; `circle`'s `r` is
  in view-box units, so it keeps its aspect.
- `label` takes `anchor` `start` / `middle` / `end` across its point and `align` `top` / `middle` /
  `bottom` down it, in `style::UI_SMALL` with tabular figures. It is placed exactly, at every width,
  by a fraction stop and a zero-sized box — not by a measured text width.

### `ui.plot(props)` — a textbook figure of axes and data

```js
ui.plot({
  x: [0, 6],                  // or "auto" (the data's, padded out to whole ticks)
  y: [-1.2, 1.2],             // or "auto"
  grid: true,                 // default on: a hairline at every tick
  ticks: 5,                   // each axis labels 2..9 ticks, default 5
  xLabel: "x", yLabel: "f(x)",
  aspect: 2.2,                // default 2.2, clamped to 0.7..6
  series: [
    { kind: "fn",      fn: (x) => Math.sin(x), stroke: "ink", width: 1.5 },
    { kind: "fn",      fn: (x) => Math.cos(x), stroke: "weak", dash: [4, 3] },
    { kind: "points",  points: [[0, 0], [1, 1.2], [2, 0.4]], dots: true },
    { kind: "vectors", vectors: [[1, 2], [3, 1]], origin: [0, 0], stroke: "ink" },
    { kind: "area",    fn: (x) => Math.sin(x), fill: "grid" },
    { kind: "marker",  at: [1.5708, 1], label: "f = 1, f′ = 0", stroke: "accent" },
  ],
})
```

- **`fn` is sampled in the plugin VM, at render time, so inside Rune's per-call watchdog** — a host
  node is built after the render has finished and cannot call a JS callback. The runtime puts the
  sampler around `ui.plot` (`viz/sampler.js`): it samples adaptively (a chord whose midpoint departs
  by more than 0.4% of the curve's height is split again), at most **512** samples, once per
  `ui.plot` call and so once per render. A non-finite sample splits the curve into separate runs, so
  `tan` draws as its branches. An `area` with a `fn` is sampled the same way.
- A `fn` series samples across its own `x: [x0, x1]`, else the plot's `x` when that is a range; with
  `x: "auto"` there is no domain and the series draws nothing.
- `marker` draws a filled accent dot with a quiet ring and its `label` beside it; `vectors` draws an
  arrow from `origin` (default the origin) to each tip; `points` draws a polyline, with a dot at
  each vertex when `dots` is set or when there is one point. `area` fills from its series to zero,
  under the lines.
- Ticks are labelled in `style::UI_SMALL`, tabular, with a true minus (`−`), as many decimals as the
  step needs, and the axis names in weak ink in the margins; the grid is `grid`, the spines and
  ticks `weak`, and a series' ink is `ink` unless it says otherwise.

### `ui.slider(props)` — the app's track and thumb

```js
ui.slider({
  value: 1.6, min: 0, max: 6, step: 0.1,
  label: "Phase",
  format: "{v} rad",                    // or "%.1f", or "%d"
  onChange: (event) => setPhase(event.value),
})
```

- The track, its accent fill and its 16 pt round thumb are the ones `features/settings`'
  timeline scale draws (`pages/timeline.rs::scale`): a 2 pt track radius 1 in `layer2` (dark) or
  `q.layer4` (light), the fill in `bg-accent`, the thumb with its `bg-accent` sheen, a 0.5 pt
  `border-strong` ring and its 8 pt `grey-300` dot; the app's 2 pt focus ring, from
  `opencode_ui::focus`.
- `←`/`→` (flipped in RTL), `↑`/`↓` step by `step`; `Home`/`End` go to `min`/`max`; a drag on the
  track follows the pointer and a click jumps to it. Every change runs `onChange` with the new value
  in `event.value`, already clamped and snapped.
- The readout is `style::UI_SMALL` in tabular figures with thousands grouped and a true minus; it
  sits in a fixed 54 pt column so the digits do not jump.

### `ui.now()` — the frame clock, in seconds

Not `view.now()`: the `view` object is Rune's, created and reused inside the VM, and a host node or
a host service cannot reach it — only an upstream `anomalyco/rune` change could add a member to it.
The equivalent is **`ui.now()`**, installed next to `ui.plot` by
`opencode_plugin_runtime::viz::install(host)`: the same frame clock in seconds, as the host sets it
with `opencode_plugin_runtime::viz::tick(seconds)` each frame it polls scripts. Until a host calls
`tick`, it reads `0.0`, which keeps a headless render deterministic. The §3 host and the agent skill
should use `ui.now()`, and the timeline host should call `tick(now)` where it polls.

### What costs what

A figure's words are elements, not pixels: each tick value is 5 nodes (its fraction stops and the
zero-sized box it hangs off), a canvas `label` the same. A plot with two series and five ticks an
axis is about 90 nodes, well inside §4's 400.
