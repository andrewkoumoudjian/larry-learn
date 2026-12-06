// Vector addition, tip to tail.
//
// The learner has already said which way the sum points. What the figure adds is the construction:
// `w` starts where `u` ends, and the accent is the sum they predicted.

const ui = require("@rune/ui");

let angle = 40;
let length = 2.4;

module.exports.render = (view) => {
  const rad = (angle * Math.PI) / 180;
  const u = [3.2, 1.1];
  const w = [length * Math.cos(rad), length * Math.sin(rad)];
  const sum = [u[0] + w[0], u[1] + w[1]];
  const fromU = [sum[0] - u[0], sum[1] - u[1]];

  return ui.col({ gap: 16 }, [
    ui.plot({ x: [-0.6, 6.8], y: [-1.2, 4.4], grid: true, aspect: 1.7, series: [
      { kind: "vectors", origin: [0, 0], vectors: [u], stroke: "ink" },
      { kind: "vectors", origin: u, vectors: [sum], stroke: "ink" },
      { kind: "vectors", origin: [0, 0], vectors: [sum], stroke: "accent" },
      { kind: "marker", at: [u[0] / 2, u[1] / 2], label: "u", stroke: "ink" },
      { kind: "marker", at: [u[0] + fromU[0] / 2, u[1] + fromU[1] / 2], label: "w", stroke: "ink" },
      { kind: "marker", at: [sum[0] / 2, sum[1] / 2], label: "u + w" },
    ] }),
    ui.text(
      `${Math.hypot(w[0], w[1]).toFixed(2)} long, ${angle}° up`,
      { color: "text-weak", size: 12 },
    ),
    ui.row({ gap: 16 }, [
      ui.slider({
        value: length,
        min: 0.4,
        max: 4,
        step: 0.1,
        label: "w's length",
        onChange: (event) => (length = event.value),
      }),
      ui.slider({
        value: angle,
        min: 0,
        max: 360,
        step: 1,
        label: "w's direction",
        format: "{v}°",
        onChange: (event) => (angle = event.value),
      }),
    ]),
  ]);
};
