// The eigenvectors of a symmetric 2×2 map: the unit circle becomes an ellipse, and the two
// directions that only stretch stay where they are.
//
// The learner predicts whether a direction survives unrotated. The ellipse is ink; the directions
// that survive are the one accent, drawn at the length the map stretches them to.

const ui = require("@rune/ui");

let a = 1.6;
let b = 0.9;
let c = 0.6;

module.exports.render = (view) => {
  const map = ([x, y]) => [a * x + b * y, b * x + c * y];
  const mean = (a + c) / 2;
  const spread = Math.sqrt(((a - c) / 2) ** 2 + b * b);
  const first = mean + spread;
  const second = mean - spread;

  // An eigenvector for λ solves (a - λ)x + b y = 0, so (b, λ - a) works unless b is zero.
  const eigen = (lambda) => {
    if (Math.abs(b) > 1e-6) return [b, lambda - a];
    return Math.abs(lambda - a) < 1e-6 ? [1, 0] : [0, 1];
  };
  const unit = (v) => {
    const len = Math.hypot(v[0], v[1]) || 1;
    return [v[0] / len, v[1] / len];
  };

  const circle = [];
  const ellipse = [];
  for (let i = 0; i <= 96; i += 1) {
    const t = (i / 96) * Math.PI * 2;
    const on = [Math.cos(t), Math.sin(t)];
    circle.push(on);
    ellipse.push(map(on));
  }

  const along = (v, scale) => [v[0] * scale, v[1] * scale];
  const u1 = along(unit(eigen(first)), first);
  const u2 = along(unit(eigen(second)), second);

  return ui.col({ gap: 16 }, [
    ui.canvas({ viewBox: [-4.2, -4.2, 4.2, 4.2], shapes: [
      { kind: "line", from: [-4, 0], to: [4, 0], stroke: "grid" },
      { kind: "line", from: [0, -4], to: [0, 4], stroke: "grid" },
      { kind: "polyline", points: circle, stroke: "weak", dash: [3, 3] },
      { kind: "polyline", points: ellipse, stroke: "ink", width: 1.5 },
      { kind: "arrow", from: [0, 0], to: u1, stroke: "accent", width: 1.5 },
      { kind: "arrow", from: [0, 0], to: u2, stroke: "accent", width: 1.5 },
      { kind: "label", at: [u1[0], u1[1] + 0.3], text: "λ = " + first.toFixed(2), stroke: "accent" },
      { kind: "label", at: [u2[0], u2[1] - 0.3], text: second.toFixed(2), stroke: "accent" },
      { kind: "label", at: [-4, 3.8], text: "the circle, mapped", stroke: "weak" },
    ] }),
    ui.row({ gap: 16 }, [
      ui.slider({ value: a, min: 0.2, max: 2.6, step: 0.05, label: "a", format: "%.2f", onChange: (e) => (a = e.value) }),
      ui.slider({ value: b, min: -1.4, max: 1.4, step: 0.05, label: "b", format: "%.2f", onChange: (e) => (b = e.value) }),
      ui.slider({ value: c, min: 0.2, max: 2.6, step: 0.05, label: "c", format: "%.2f", onChange: (e) => (c = e.value) }),
    ]),
  ]);
};
