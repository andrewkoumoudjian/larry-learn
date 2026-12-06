//! Checks ```` ```viz ```` sources exactly as `learn_viz_check` does: compile, render once in each
//! theme headless, hold to the budget (`docs/larry/VIZ.md` §1, §4).
//!
//!   nice -n 19 env CARGO_TARGET_DIR=target/larry-pedagogy \
//!     cargo run -j 2 -p larry-mcp --example viz_check -- fixtures/larry/viz/*.js
//!
//! One line per file, then the errors with their line numbers. Exit `1` when anything failed, so a
//! change to the node contract can be seen against the six exemplars in one command.

use std::process::ExitCode;

use opencode_plugin_runtime::inline::{CheckOpts, check};

fn main() -> ExitCode {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: viz_check <file.js> [more.js …]");
        return ExitCode::from(2);
    }

    let mut failed = 0;
    for path in &paths {
        let source = match std::fs::read_to_string(path) {
            Ok(source) => source,
            Err(error) => {
                println!("{path}: cannot read it: {error}");
                failed += 1;
                continue;
            }
        };
        let report = check(&source, CheckOpts::default());
        if report.ok {
            println!("{path}: {}", report.message());
            continue;
        }
        failed += 1;
        println!("{path}: {} bytes, not ok", report.bytes);
        for error in &report.errors {
            println!("  {error}");
        }
    }

    if failed == 0 {
        println!("\n{} of {} clean", paths.len(), paths.len());
        ExitCode::SUCCESS
    } else {
        println!("\n{failed} of {} failed", paths.len());
        ExitCode::FAILURE
    }
}
