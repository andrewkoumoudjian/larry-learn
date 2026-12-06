//! Print each mode's composed preamble size — bytes and estimated tokens — before against after
//! the live-visual guidance, then the examiner brief and the size of the on-demand `larry-viz`
//! skill the guidance points at.
//!
//!   nice -n 19 env CARGO_TARGET_DIR=target/larry-pedagogy \
//!     cargo run -j 2 -p larry-pedagogy --example print_preambles
//!
//! Add `--full` to also dump the composed Learn preamble.
//!
//! [`BEFORE`] is the copy taken from the prompts as they stood before this update: the same
//! composition, the same sample context, so the pairing is like for like. The estimate is bytes
//! divided by four, deliberately crude — the app has no tokenizer, and the number only has to be
//! close enough to keep a preamble under [`PREAMBLE_TOKEN_BUDGET`].

use std::process::ExitCode;

use larry_pedagogy::{
    ActiveObjective, Mode, PREAMBLE_TOKEN_BUDGET, SessionContext, SubjectInfo, SubagentKind,
    VIZ_SKILL_NAME, agents_md, estimate_tokens, session_preamble, subagent_brief, viz_skill,
};

/// The composed preamble as it stood before the visual guidance went into `learn.md` and
/// `practice.md`: mode id, byte length, ~tokens. The rest of the preamble was already at its
/// ceiling, which is why the visuals arrive as two paragraphs here and the API as a skill loaded when
/// the tutor first writes one.
const BEFORE: [(&str, usize, usize); 7] = [
    ("learn", 24_958, 6_199),
    ("review", 24_169, 6_006),
    ("practice", 25_289, 6_286),
    ("diagnose", 24_468, 6_080),
    ("assess", 23_384, 5_811),
    ("design_curriculum", 24_662, 6_130),
    ("ask", 23_355, 5_805),
];

/// The growth one preamble is allowed against [`BEFORE`] before the report says so.
const DRIFT_PERCENT: i64 = 10;

fn main() -> ExitCode {
    let context = sample_context();
    let full = std::env::args().any(|arg| arg == "--full");

    println!("Larry Learn — composed preamble sizes, before vs after");
    println!("estimate: bytes / 4 (rough; the app has no tokenizer)");
    println!("budget:   {PREAMBLE_TOKEN_BUDGET} tokens per preamble\n");
    println!(
        "{:<18} {:>7} {:>7} {:>7} {:>7} {:>6}  budget",
        "mode", "B before", "B after", "~before", "~after", "drift"
    );
    println!("{}", "-".repeat(66));

    let mut over = Vec::new();
    let mut drifted = Vec::new();
    for mode in Mode::ALL {
        let preamble = session_preamble(mode, &context);
        let bytes = preamble.len();
        let tokens = estimate_tokens(&preamble);
        let (before_bytes, before_tokens) = BEFORE
            .iter()
            .find(|(id, _, _)| *id == mode.id())
            .map(|(_, bytes, tokens)| (*bytes, *tokens))
            .unwrap_or((0, 0));
        let drift = if before_bytes == 0 {
            0
        } else {
            (bytes as i64 - before_bytes as i64) * 100 / before_bytes as i64
        };
        let verdict = if tokens > PREAMBLE_TOKEN_BUDGET {
            over.push(mode.id());
            "OVER"
        } else {
            "ok"
        };
        if drift.abs() > DRIFT_PERCENT {
            drifted.push(mode.id());
        }
        println!(
            "{:<18} {:>7} {:>7} {:>7} {:>7} {:>5}%  {verdict}",
            mode.id(),
            before_bytes,
            bytes,
            before_tokens,
            tokens,
            drift
        );
    }

    // The subject file is separate from the preamble but lands in the same context window.
    let agents = agents_md(&sample_subject());
    println!(
        "\nAGENTS.md (per subject, separate from the preamble): {} bytes, ~{} tokens, unresolved placeholders: {}",
        agents.len(),
        estimate_tokens(&agents),
        agents.matches("{{").count()
    );

    let skill = viz_skill();
    println!(
        "\n{VIZ_SKILL_NAME} skill (loaded on demand, never in a preamble): {} bytes, ~{} tokens",
        skill.len(),
        estimate_tokens(&skill)
    );

    if over.is_empty() {
        println!("All modes within budget.");
    } else {
        println!("Over budget: {}", over.join(", "));
    }
    if drifted.is_empty() {
        println!("Every mode within {DRIFT_PERCENT}% of its before size.");
    } else {
        println!("Outside {DRIFT_PERCENT}% of before: {}", drifted.join(", "));
    }

    println!("\n{}\nSubagent briefs\n{}", "=".repeat(72), "=".repeat(72));
    for kind in SubagentKind::ALL {
        let brief = subagent_brief(kind);
        println!(
            "{:<20} {:>6} bytes, ~{:>5} tokens",
            kind.id(),
            brief.len(),
            estimate_tokens(brief)
        );
    }

    println!(
        "\n{}\nExaminer brief\n{}\n",
        "=".repeat(72),
        "=".repeat(72)
    );
    print!("{}", subagent_brief(SubagentKind::Examiner));

    if full {
        println!(
            "\n{}\nFull {} preamble\n{}\n",
            "=".repeat(72),
            Mode::Learn.label(),
            "=".repeat(72)
        );
        print!("{}", session_preamble(Mode::Learn, &context));
    }

    if over.is_empty() && drifted.is_empty() {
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
        course_folder: String::new(),
        sources: Vec::new(),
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
