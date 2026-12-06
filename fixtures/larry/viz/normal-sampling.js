// Sampling a normal distribution until the histogram settles onto the density.
//
// The learner predicts the shape before it is drawn, then watches the bars converge on the curve.
// The sampling is seeded, so the same second of the visual always shows the same histogram: this is
// a demonstration, not a dice roll.

const ui = require("@rune/ui");

const LO = -4;
const HI = 4;
const BINS = 32;
const bins = new Array(BINS).fill(0);
let drawn = 0;
let seed = 0x2f6e2b1;

function rnd() {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
}

function one() {
  const u = Math.max(rnd(), 1e-9);
  const z = Math.sqrt(-2 * Math.log(u)) * Math.cos(2 * Math.PI * rnd());
  drawn += 1;
  const bin = Math.floor(((z - LO) / (HI - LO)) * BINS);
  if (bin >= 0 && bin < BINS) bins[bin] += 1;
}

const density = (x) => Math.exp(-0.5 * x * x) / Math.sqrt(2 * Math.PI);

module.exports.render = (view) => {
  const target = Math.floor(ui.now() * 90);
  while (drawn < target) one();

  const left = 16;
  const right = 344;
  const axis = 34;
  const top = 150;
  const step = (right - left) / BINS;
  const peak = Math.max(...bins, 1);
  const scale = (top - axis) / peak;
  const perBin = drawn > 0 ? drawn / BINS : 0;

  const shapes = [
    { kind: "line", from: [left, axis], to: [right, axis], stroke: "grid" },
    { kind: "label", at: [left + (right - left) / 2, axis - 14], text: "0", stroke: "weak", anchor: "middle" },
    { kind: "label", at: [left + (right - left) * 0.87, axis - 14], text: "+2", stroke: "weak", anchor: "middle" },
    { kind: "label", at: [left + (right - left) * 0.13, axis - 14], text: "−2", stroke: "weak", anchor: "middle" },
    { kind: "label", at: [left, top + 14], text: "n = " + drawn, stroke: "weak" },
  ];

  for (let i = 0; i < BINS; i += 1) {
    if (bins[i] === 0) continue;
    const height = bins[i] * scale;
    shapes.push({ kind: "rect", at: [left + i * step, axis + height], size: [step - 0.6, height], fill: "weak" });
  }

  const curve = [];
  for (let i = 0; i <= 96; i += 1) {
    const x = LO + ((HI - LO) * i) / 96;
    curve.push([left + ((x - LO) / (HI - LO)) * (right - left), axis + density(x) * perBin * scale]);
  }
  shapes.push({ kind: "polyline", points: curve, stroke: "accent", width: 1.5 });

  return ui.col({ gap: 12 }, [
    ui.canvas({ viewBox: [0, 0, 360, 190], yUp: true, shapes }),
    ui.text("Each new sample lands in a bar. The curve is the distribution being sampled, drawn to scale.", {
      color: "text-weak",
      size: 12,
    }),
  ]);
};
