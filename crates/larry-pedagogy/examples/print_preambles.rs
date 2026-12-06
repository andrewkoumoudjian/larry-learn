//! Print every mode's composed preamble, its size, and the full Learn preamble.
//!
//!   CARGO_TARGET_DIR=target/larry-pedagogy cargo run -p larry-pedagogy --example print_preambles
//!
//! The estimate is characters / 4, deliberately crude: the app has no tokenizer, and the number
//! only has to be close enough to keep a preamble under [`PREAMBLE_TOKEN_BUDGET`].

use std::process::ExitCode;

use larry_pedagogy::{
    ActiveObjective, Mode, PREAMBLE_TOKEN_BUDGET, SessionContext, SubjectInfo, agents_md,
    estimate_tokens, session_preamble,
};

fn main() -> ExitCode {
    let context = sample_context();

    println!("Larry Learn — composed preamble sizes");
    println!("estimate: characters / 4 (rough; the app has no tokenizer)");
    println!("budget:   {PREAMBLE_TOKEN_BUDGET} tokens per preamble\n");
    println!("{:<18} {:>8} {:>9}  budget", "mode", "chars", "~tokens");
    println!("{}", "-".repeat(47));

    let mut over = Vec::new();
    for mode in Mode::ALL {
        let preamble = session_preamble(mode, &context);
        let chars = preamble.chars().count();
        let tokens = estimate_tokens(&preamble);
        let verdict = if tokens > PREAMBLE_TOKEN_BUDGET {
            over.push(mode.id());
            "OVER"
        } else {
            "ok"
        };
        println!("{:<18} {:>8} {:>9}  {verdict}", mode.id(), chars, tokens);
    }

    // The subject file is separate from the preamble but lands in the same context window.
    let agents = agents_md(&sample_subject());
    println!(
        "\nAGENTS.md (per subject, separate from the preamble): {} chars, ~{} tokens, unresolved placeholders: {}",
        agents.chars().count(),
        estimate_tokens(&agents),
        agents.matches("{{").count()
    );

    if over.is_empty() {
        println!("\nAll modes within budget.");
    } else {
        println!("\nOver budget: {}", over.join(", "));
    }

    println!(
        "\n{}\nFull Learn preamble\n{}\n",
        "=".repeat(72),
        "=".repeat(72)
    );
    print!("{}", session_preamble(Mode::Learn, &context));

    if over.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn sample_context() -> SessionContext {
    SessionContext {
        subject_title: "Rust".to_owned(),
        subject_slug: "rust".to_owned(),
        subject_dir: "/home/learner/LarryLearn/rust".to_owned(),
        library_root: "/home/learner/LarryLearn".to_owned(),
        objective_title: "Ownership and borrowing".to_owned(),
        objective_slug: "ownership".to_owned(),
        target_level: 4,
    }
}

fn sample_subject() -> SubjectInfo {
    SubjectInfo {
        title: "Rust".to_owned(),
        slug: "rust".to_owned(),
        dir: "/home/learner/LarryLearn/rust".to_owned(),
        library_root: "/home/learner/LarryLearn".to_owned(),
        active_objective: ActiveObjective {
            title: "Ownership and borrowing".to_owned(),
            slug: "ownership".to_owned(),
            target_level: 4,
        },
    }
}
