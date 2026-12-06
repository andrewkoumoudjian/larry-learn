---
name: larry-viz
description: "Write ```viz visuals for a Larry Learn lesson: small CommonJS PsychoScript modules whose render(view) draws a canvas, a plot or a slider the learner can move, in the app's own theme. Use when a parameter needs sweeping, a process needs animating or a distribution needs sampling, after the learner has committed a prediction and before they explain what they saw."
---

# Live visuals (`viz`)

A ```` ```viz ```` fence in a reply holds one CommonJS PsychoScript module and runs in the app on the same sandboxed VM,
`@rune/ui` bridge and plugin contract the app's plugins use. The learner sees a live figure — a slider they drag, a point
that moves — inside your reply, in either theme, with reduced motion respected. It is not HTML, an image or a web view, and
it survives a reload because the transcript stores the source.

The module gets `@rune/ui` and `view`, and nothing else: no services, network, files, timers or `require` of any module but
`@rune/ui`. Nodes come from `ui`; time comes from `ui.now()`.

## When a visual, and when not

Use one when the idea is a **parameter to sweep**, a **process to animate** or a **distribution to sample**: the learner
changes something and the consequence is visible. That is the whole case.

Do not use one for a static figure. A diagram, a structure, a comparison, a sequence of steps or a labelled sketch is
Markdown, a Mermaid diagram or a ```` ```ui ```` outline — cheaper, readable in every client, and stable when scrolled past.
Never set a page of prose inside a canvas, and never animate for decoration.

## Predict, observe, explain

A visual is a question's tail, not a lecture's illustration.

1. **Predict first.** `learn_ask` with `move: "predict"`, and stop. The learner commits a number or a direction before
   anything is drawn. A visual shown before the prediction teaches nothing: it answers a question nobody asked.
2. **Then the visual**, in the next message, after `learn_grade` on the prediction. Point at the one thing to watch.
3. **Then "explain what you saw."** `learn_ask` with `move: "explain_why"`: what changed, and why. Their reading of the
   figure is the evidence; the figure is not.

**Never show an open question's answer.** While `learn_ask` has a question open, a visual must not contain its answer — not
in a label, a marker, a highlighted option or a value that only the answer would pick out. A visual that gives the answer
away has spent the question. `learn_viz_check` takes the open question's id and warns when the source quotes it.

## The module

```js
const ui = require("@rune/ui");

let a = 1; // module scope: render() runs every frame, so the slider's state lives here

module.exports.render = (view) => {
  const now = ui.now(); // seconds on the frame clock
  return ui.col({ gap: 12 }, [
    ui.canvas({ viewBox: [0, 0, 320, 120], yUp: true, shapes: [] }),
    ui.slider({ value: a, min: -2, max: 2, step: 0.1, label: "acceleration", onChange: (event) => (a = event.value) }),
  ]);
};
```

`render(view)` returns one node: a layout node holding the figure and its controls. It is called once and then on every
frame the visual is visible, so it must be cheap and side-effect free apart from the module-scope state your sliders write.
`view.dark` and `view.reducedMotion` are there if a figure must differ, and `view.Memo(key, version, build)` skips a subtree
that has not changed.

## Time

`ui.now()` is the frame clock in seconds. Drive an animation from it (`const t = ui.now() % 4`), never from a timer. The
host stops ticking when the visual is offscreen and draws the final frame with reduced motion on, so animation must be
explanatory — a cart moving, a tangent sliding, a sample arriving — never decorative.

## Nodes

**Layout:** `ui.col({ gap, align, justify, pad }, [children])`, `ui.row(…)` and `ui.box(…)` stack children; `ui.text("…",
{ color: "text-weak", size: 12 })` is a line of text; `ui.divider({})` is a rule; `ui.spacer({})` is flexible space.

**`ui.canvas({ viewBox, yUp, shapes })`** — a fixed-aspect drawing in its own coordinate box, `[x0, y0, x1, y1]`, with
`yUp: true` when y grows upward as in a plot. `shapes` is an array of plain objects, painted in order; each has a `kind`
and the fields that kind takes:

- `{ kind: "line", from, to }`, `{ kind: "arrow", from, to }`, `{ kind: "polyline", points, closed }`, `{ kind: "path", d }`
  (SVG `M L C Q Z`).
- `{ kind: "circle", at, r }`, `{ kind: "rect", at, size }` — `at` is `[x, y]`, `size` is `[width, height]`.
- `{ kind: "label", at, text, anchor, align }` — text at a point, always `UI_SMALL`.
- Every shape takes `stroke` or `fill` (a tone word), `width` in points (`1` to `1.5` is the house stroke) and
  `dash: [dash, gap]`.

**`ui.plot({ x, y, grid, xLabel, yLabel, ticks, aspect, series })`** — axes and data. `x` and `y` are `[min, max]` or
`"auto"`; `ticks` is 2 to 9; `aspect` defaults to 2.2. `series` is an array of plain objects:

- `{ kind: "fn", fn: (x) => y, x: [x0, x1] }` — sampled by the host across the range, at most 512 samples.
- `{ kind: "points", points: [[x, y], …], dots }` — dots, or a polyline through two or more.
- `{ kind: "vectors", vectors: [[x, y], …], origin }` — arrows from `origin`, for tip-to-tail addition.
- `{ kind: "area", fn | points }` — a fill between the curve and zero.
- `{ kind: "marker", at: [x, y], label }` — one emphasised point, `accent` unless `stroke` says otherwise.

**`ui.slider({ value, min, max, step, label, format, onChange })`** — the app's slider, steppable with ←/→, Home and End,
with the number in tabular figures. `format` is a string: `"{v} m/s²"` puts the number where `{v}` is, `"%.2f"` is printf,
and any other text is a suffix after the number (`"m/s²"` reads `1.0 m/s²`). `onChange` runs with `event.value` while
dragging and on every key.

## Colour: tone words only

A tone is a meaning, never a value: `ink` (the figure's main line or label), `weak` (secondary ink: ticks, captions), `accent`
(the one thing that changes, or the thing to look at now), `grid` (the quiet hairline under the data), and `success`,
`warning`, `danger` only when something failed. `hex()` and raw RGB are rejected by the host.

**Monochrome ink, one accent.** The accent marks exactly the thing that moves or the thing the learner is sweeping. If two
accents would appear, one of them is decoration: drop it.

## The budget

- Source at most **12 KB**; the whole fence, labels included.
- At most **400** nodes, **3** canvases and plots together, **4** sliders.
- At most **512** samples per `fn` series, **512** shapes per canvas, **32** series per plot and **1024** points per
  series: a figure's data is capped as well, because it is not nodes.

Over budget is an error with the number, never a silent truncation. A visual that needs more is two visuals.

## Before you send it

`learn_viz_check { source }` compiles the module, renders it in both themes headless, checks the budget and returns `ok` or
exact errors with line numbers. Fix them and check again; never send an unchecked visual. Pass `open_question_id` while a
`learn_ask` question is open so the check can warn that the figure gives it away, and `save_as: "eigen-2x2"` to keep it as
`artifacts/viz/eigen-2x2.js`, re-usable later by a fence with an empty body: ```` ```viz eigen-2x2 ````.

## Design

Set the figure like a textbook page, not a dashboard: thin strokes (1–1.5 pt), generous margins, direct labels beside what
they name, no legend when a label will do, no box around everything, no axis a figure does not need. A label is `UI_SMALL`
and `weak` unless it names the thing the accent marks.

## Three exemplars

**A cart, driven by an acceleration slider.** Module-scope `a`; the plots are pure functions of it and `ui.now()`.

```js
const ui = require("@rune/ui");

let a = 1;
const x = (t) => 0.5 * a * t * t;

module.exports.render = (view) => {
  const t = ui.now() % 4;
  return ui.col({ gap: 12 }, [
    ui.plot({
      x: [0, 4], y: [-16, 16], grid: true, xLabel: "t", yLabel: "x",
      series: [
        { kind: "fn", fn: x, stroke: "ink" },
        { kind: "marker", at: [t, x(t)], label: "now" },
      ],
    }),
    ui.slider({ value: a, min: -2, max: 2, step: 0.1, label: "acceleration", format: "m/s²", onChange: (e) => (a = e.value) }),
  ]);
};
```

**Vector addition, tip to tail.** One `vectors` series for the legs, one for the sum, and labels on the points.

```js
const ui = require("@rune/ui");

let turn = 40;

module.exports.render = (view) => {
  const rad = (turn * Math.PI) / 180;
  const u = [3, 1];
  const w = [2 * Math.cos(rad), 2 * Math.sin(rad)];
  const sum = [u[0] + w[0], u[1] + w[1]];
  return ui.col({ gap: 12 }, [
    ui.plot({
      x: [-0.5, 6], y: [-2, 4], grid: true,
      series: [
        { kind: "vectors", origin: [0, 0], vectors: [u], stroke: "ink" },
        { kind: "vectors", origin: u, vectors: [sum], stroke: "ink" },
        { kind: "vectors", origin: [0, 0], vectors: [sum], stroke: "accent" },
        { kind: "marker", at: sum, label: "u + w" },
      ],
    }),
    ui.slider({ value: turn, min: 0, max: 360, step: 1, label: "w", format: "°", onChange: (e) => (turn = e.value) }),
  ]);
};
```

**A derivative, with a moving tangent.** `f` in ink, the tangent in the one accent, the secant weak and dashed.

```js
const ui = require("@rune/ui");

let x0 = 1.2;
const f = (x) => 0.35 * x * x - 0.8 * x;
const df = (x) => 0.7 * x - 0.8;
const h = 0.6;

module.exports.render = (view) => {
  const y = f(x0);
  const secant = (f(x0 + h) - y) / h;
  return ui.col({ gap: 12 }, [
    ui.plot({
      x: [-1, 3.5], y: [-2, 4], grid: true, xLabel: "x", yLabel: "f(x)",
      series: [
        { kind: "fn", fn: f, stroke: "ink" },
        { kind: "fn", fn: (x) => y + secant * (x - x0), stroke: "weak", dash: [4, 3] },
        { kind: "fn", fn: (x) => y + df(x0) * (x - x0), stroke: "accent" },
        { kind: "marker", at: [x0, y], label: "x₀" },
      ],
    }),
    ui.slider({ value: x0, min: -1, max: 3.4, step: 0.02, label: "touch here", format: "%.2f", onChange: (e) => (x0 = e.value) }),
  ]);
};
```

<!-- The contract section below is generated at build time from crates/opencode-plugin-spec/contract.json. -->

{{viz_contract}}
