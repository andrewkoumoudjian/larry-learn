//! Prints the generated `larry-viz` skill — the hand-written half, then the contract section
//! `build.rs` renders from `opencode-plugin-spec/contract.json` — with its size in bytes and rough
//! tokens (`docs/larry/VIZ.md` §1, §5).
//!
//!   nice -n 19 env CARGO_TARGET_DIR=target/larry-pedagogy \
//!     cargo run -j 2 -p larry-pedagogy --example viz_skill
//!
//! Add `--size` to print only the size line: the skill is loaded on demand, never in a preamble, and
//! this is the number that proves it.

use std::process::ExitCode;

use larry_pedagogy::{VIZ_SKILL_NAME, estimate_tokens, viz_skill};

fn main() -> ExitCode {
    let skill = viz_skill();
    let size_only = std::env::args().any(|arg| arg == "--size");

    println!(
        "{VIZ_SKILL_NAME}: {} bytes, ~{} tokens",
        skill.len(),
        estimate_tokens(&skill)
    );
    if size_only {
        return ExitCode::SUCCESS;
    }

    println!("{}", "=".repeat(72));
    print!("{skill}");
    ExitCode::SUCCESS
}
