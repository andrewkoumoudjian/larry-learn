//! Runs an inline script through the headless gate: `opencode_plugin_runtime::inline::check`.
//!
//! This is the call a model's own tool makes before it sends a widget in a reply, and the one the
//! timeline's first frame makes (`docs/larry/VIZ.md` §1, §3). No window, no GPU, nothing to clean up.
//!
//! ```sh
//! cargo run -p opencode-plugin-runtime --example inline_check -- path/to/widget.js
//! cargo run -p opencode-plugin-runtime --example inline_check            # the sample below
//! ```
//!
//! Exits `0` when the script compiles and renders in both themes, `1` when it doesn't.

use std::process::ExitCode;

use opencode_plugin_runtime::inline::{CheckOpts, check};

const SAMPLE: &str = r#"const ui = require("@rune/ui");

const WAYS = [1, 2, 3, 4, 5, 6, 5, 4, 3, 2, 1];

module.exports = {
  render(view) {
    return ui.plot({
      x: [2, 12],
      y: [0, 6],
      ticks: 6,
      xLabel: "sum of two dice",
      yLabel: "ways out of 36",
      series: [
        { kind: "area", fn: (x) => 6 * Math.exp(-((x - 7) * (x - 7)) / 4.8), fill: "grid" },
        { kind: "points", points: WAYS.map((ways, i) => [i + 2, ways]), dots: true, stroke: "ink" },
        { kind: "marker", at: [7, 6], label: "7 is made six ways", stroke: "accent" },
      ],
    });
  },
};
"#;

fn main() -> ExitCode {
    let source = match std::env::args().nth(1) {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                eprintln!("{path}: {err}");
                return ExitCode::FAILURE;
            }
        },
        None => SAMPLE.to_owned(),
    };
    let report = check(&source, CheckOpts::default());
    println!("{}", report.message());
    if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
