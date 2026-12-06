// f and f′ with a moving tangent.
//
// The learner predicts how the tangent's slope changes as the touching point slides. The upper plot
// is f with the tangent (accent) and the secant over h (weak, dashed); the lower is f′ with the same
// point marked, so the two readings line up.

const ui = require("@rune/ui");

let x0 = 1.2;
const f = (x) => 0.35 * x * x - 0.8 * x;
const df = (x) => 0.7 * x - 0.8;
const h = 0.6;

module.exports.render = (view) => {
  const y = f(x0);
  const secant = (f(x0 + h) - y) / h;

  return ui.col({ gap: 16 }, [
    ui.plot({ x: [-1, 3.5], y: [-2, 4.4], grid: true, xLabel: "x", yLabel: "f(x)", ticks: 4, series: [
      { kind: "fn", fn: f, stroke: "ink" },
      { kind: "fn", fn: (x) => y + secant * (x - x0), stroke: "weak", dash: [4, 3] },
      { kind: "fn", fn: (x) => y + df(x0) * (x - x0), stroke: "accent" },
      { kind: "marker", at: [x0, y], label: "x₀" },
    ] }),
    ui.plot({ x: [-1, 3.5], y: [-2, 2], grid: true, xLabel: "x", yLabel: "f′(x)", ticks: 4, series: [
      { kind: "fn", fn: df, stroke: "ink" },
      { kind: "marker", at: [x0, df(x0)], label: df(x0).toFixed(2) },
    ] }),
    ui.slider({
      value: x0,
      min: -1,
      max: 3.4,
      step: 0.02,
      label: "touch here",
      format: "%.2f",
      onChange: (event) => (x0 = event.value),
    }),
  ]);
};
