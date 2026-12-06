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
- **Before sending:** the MCP tool `learn_viz_check { source }` (larry-mcp). It compiles the module headless, renders it once
  in both themes with no window, enforces the budget (§4) and returns `ok` or exact errors with line numbers. The tutor checks
  before sending and fixes errors until the module passes.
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
  - `x: [min, max]`, `y: [min, max]` (or `"auto"`), optional `grid`, axis labels and tick count.
  - Series: `fn` (a JS function sampled adaptively by the host, at most 512 samples), `points`, `vectors` (origin → tip arrows),
    `area` (fill between a series and 0) and `marker` (one emphasised point with a label).
  - Text uses the app's tokens, ticks in `UI_SMALL` weak ink. It's quiet, in the style of a good textbook figure, not a dashboard.
- **`slider`:** `{ value, min, max, step, label, format, onChange }`, drawn with the app's control styling (same track and thumb
  as the knobs and settings controls), with keyboard support (←/→, Home/End) and a numeric readout in tabular figures.

**Time:** `view.now()` (seconds, frame clock) drives animation. The host stops ticking when the visual is offscreen or
reduced motion is on, then renders the final frame. Animations are explanatory, like a cart moving or a vector rotating,
never decorative.

## 3. The host (session-view timeline part)

- A ```` ```viz ```` fence becomes a timeline part that owns one script instance. It is explicit-state-machine work:
  `enum VizState { Compiling, Live { script }, Paused { script } /* offscreen or hidden */, Failed { error } }` with `step`.
  Polling happens on the frame clock only while `Live` and visible.
- session-view doesn't depend on the app. It talks to a `VizHost` trait (compile, poll, render), which `apps/desktop`
  implements over `opencode-plugin-runtime`. The web build gets the same host.
- **Chrome:** none of its own. The visual sits on the reply's column at `content_w()`, with the same quiet surface and radius
  rune uses for Mermaid diagrams (`opencode_ui::style::DIAGRAM_*`), plus a hover-revealed "View source" toggle that shows
  the fence as a code block.
- **When it fails:** one weak line, "This visual didn't run", plus the error in the source view. Never a red box.
- **Sandbox:** the module gets `@rune/ui` and `view` only. No services, network, files, timers beyond `view.now()` or
  `require` of other modules. There's a per-call watchdog (the runtime's 250 ms), a memory cap and the §4 node budget.

## 4. Budget

- Source ≤ 12 KB and ≤ 400 rendered nodes, with at most 4 sliders and 3 canvases or plots per visual.
- At most 512 samples per `fn` series.
- Over budget is a check error with the number, never a silent truncation.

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
