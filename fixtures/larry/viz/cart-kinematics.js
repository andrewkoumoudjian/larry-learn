// Cart kinematics: position, velocity and acceleration from one acceleration slider.
//
// The learner predicts where the cart is when the slider goes negative, then watches the two plots
// disagree with the prediction in the way that separates x from v.

const ui = require("@rune/ui");

let a = 1;
const T = 4;
const SPEED = 9;
const v = (t) => a * t;
const x = (t) => 0.5 * a * t * t;

module.exports.render = (view) => {
  const t = ui.now() % T;
  const cart = 180 + SPEED * x(t);
  const vx = 10 * v(t);
  const span = Math.max(Math.abs(a), 0.4) * 8;

  return ui.col({ gap: 16 }, [
    ui.canvas({ viewBox: [0, 0, 360, 150], yUp: true, shapes: [
      { kind: "line", from: [8, 26], to: [352, 26], stroke: "grid" },
      { kind: "label", at: [8, 12], text: "the cart's track", stroke: "weak" },
      { kind: "rect", at: [cart - 18, 50], size: [36, 20], stroke: "ink", width: 1 },
      { kind: "circle", at: [cart - 10, 30], r: 4, stroke: "ink", width: 1 },
      { kind: "circle", at: [cart + 10, 30], r: 4, stroke: "ink", width: 1 },
      { kind: "arrow", from: [cart, 72], to: [cart + vx, 72], stroke: "accent" },
      { kind: "label", at: [cart + vx, 84], text: "v", stroke: "accent", anchor: "middle" },
      { kind: "arrow", from: [cart, 100], to: [cart, 100 + 16 * a], stroke: "weak" },
      { kind: "label", at: [cart + 8, 108], text: "a", stroke: "weak" },
    ] }),
    ui.plot({ x: [0, T], y: [-span, span], grid: true, xLabel: "time", yLabel: "position", ticks: 4, series: [
      { kind: "fn", fn: x, stroke: "ink" },
      { kind: "marker", at: [t, x(t)] },
    ] }),
    ui.plot({ x: [0, T], y: [-span, span], grid: true, xLabel: "time", yLabel: "velocity", ticks: 4, series: [
      { kind: "fn", fn: v, stroke: "ink" },
      { kind: "marker", at: [t, v(t)] },
    ] }),
    ui.slider({
      value: a,
      min: -2,
      max: 2,
      step: 0.1,
      label: "acceleration",
      format: "{v} m/s²",
      onChange: (event) => (a = event.value),
    }),
  ]);
};
