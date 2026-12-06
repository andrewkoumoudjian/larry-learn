// A Rust `String` moved versus borrowed, on the stack and on the heap.
//
// Five phases: declared, borrowed, printed through the borrow, moved, then used after the move. The
// learner predicts which of the last two compiles, then watches who owns the pointer.

const ui = require("@rune/ui");

const phases = [
  { code: "let s = String::from(\"hi\");", owner: "s", borrow: false, moved: false, error: false, note: "s owns the heap value" },
  { code: "let r = &s;", owner: "s", borrow: true, moved: false, error: false, note: "r borrows it; s still owns it" },
  { code: "println!(\"{r}\");", owner: "s", borrow: true, moved: false, error: false, note: "the borrow is read and ends" },
  { code: "let t = s;", owner: "t", borrow: false, moved: true, error: false, note: "the String moved into t" },
  { code: "println!(\"{s}\");", owner: "t", borrow: false, moved: true, error: true, note: "s is moved: no value here" },
];

const DWELL = 2.4;
let scrub = -1;

module.exports.render = (view) => {
  const at = scrub >= 0 ? scrub : Math.floor((ui.now() / DWELL) % phases.length);
  const phase = phases[at];
  const ink = phase.error ? "danger" : "accent";

  const shapes = [
    { kind: "label", at: [16, 16], text: "stack", stroke: "weak" },
    { kind: "rect", at: [16, 26], size: [148, 74], stroke: "ink", width: 1 },
    {
      kind: "rect",
      at: [28, 40],
      size: [124, 28],
      stroke: phase.error ? "weak" : "ink",
      width: 1,
      dash: phase.moved ? [4, 3] : undefined,
    },
    { kind: "label", at: [36, 58], text: phase.owner + ": String", stroke: phase.error ? "weak" : "ink" },
    { kind: "label", at: [36, 92], text: "len 2 · cap 2 · ptr", stroke: "weak" },
    { kind: "label", at: [232, 16], text: "heap", stroke: "weak" },
    { kind: "rect", at: [232, 26], size: [104, 40], stroke: "ink", width: 1 },
    { kind: "label", at: [246, 50], text: "\"hi\"", stroke: "ink" },
    { kind: "arrow", from: [152, 54], to: [232, 46], stroke: phase.error ? "weak" : ink },
    { kind: "label", at: [16, 152], text: phase.code, stroke: "ink" },
    { kind: "label", at: [16, 176], text: phase.note, stroke: ink },
  ];
  if (phase.moved) {
    shapes.push({ kind: "label", at: [112, 58], text: "moved", stroke: "weak" });
  }
  if (phase.borrow) {
    shapes.push({ kind: "rect", at: [28, 100], size: [124, 24], stroke: "accent", width: 1, dash: [3, 2] });
    shapes.push({ kind: "label", at: [36, 118], text: "r: &String", stroke: "accent" });
  }

  return ui.col({ gap: 12 }, [
    ui.canvas({ viewBox: [0, 0, 360, 190], shapes }),
    ui.slider({
      value: at,
      min: 0,
      max: phases.length - 1,
      step: 1,
      label: "phase",
      format: "{v} of " + phases.length,
      onChange: (event) => (scrub = event.value),
    }),
  ]);
};
