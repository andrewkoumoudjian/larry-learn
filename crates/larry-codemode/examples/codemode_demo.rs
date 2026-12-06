//! Code mode against a real subject: one scratch library built through `larry-library`, then the
//! scripts a tutor would write over it.
//!
//! (a) read the map and the due queue, and log three lines; (b) edit the plan — one edit that lands,
//! one that is refused for a cycle with the ops that would break it; (c) set a problem, then read it
//! with the solution withheld, then concluded; (d) batch the knowledge graph; (e) try to set a level,
//! which no binding allows; (f) an infinite loop the budget kills.
//!
//! `cargo run -p larry-codemode --example codemode_demo`
//!
//! An example, not a test: it prints what happened and asserts nothing.

use std::path::Path;

use larry_codemode::{Budget, CodeMode, RunReport};
use larry_library::{
    Evidence, EvidenceKind, EvidenceResult, Objective, Plan, PlanNode, ProblemOutcome, Subject,
    memory,
};

fn main() {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/larry-codemode");
    if std::fs::create_dir_all(&target).is_err() {
        println!("could not make {}", target.display());
        return;
    }
    // Absolute, so the printed paths can be pasted into a report.
    let target = std::fs::canonicalize(&target).unwrap_or(target);
    let scratch = target.join("scratch-cm");
    let objective = match build_subject(&scratch) {
        Ok(objective) => objective,
        Err(error) => {
            println!("could not build the scratch subject: {error}");
            return;
        }
    };

    let code = CodeMode::new();
    let budget = code.budget();
    let dts = code.dts();
    println!("== larry-codemode: the real host ==");
    println!(
        "engine: psychoscript (headless), budget: {} ms, {} ms slice, {} MiB heap, {} KiB script",
        budget.time_ms,
        budget.slice_ms,
        budget.memory_bytes >> 20,
        budget.source_bytes >> 10,
    );
    let tool = code.tool();
    let description = tool
        .get("description")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    println!(
        "larry.d.ts: {} bytes, {} lines, ~{} tokens (bytes/4), {} bindings",
        dts.len(),
        dts.lines().count(),
        dts.len() / 4,
        dts.matches("): ").count(),
    );
    println!(
        "learn_code description: {} bytes (contract paragraph + the whole larry.d.ts)",
        description.len()
    );
    write_dts(&target, &dts);
    println!("scratch subject: {}\n", scratch.display());

    section("a. read the map and the due queue, log three lines", MAP, &run(&code, &scratch, MAP));

    section(
        "b1. plan edit: a node and an edge that land",
        PLAN_OK,
        &run(&code, &scratch, PLAN_OK),
    );
    section(
        "b2. plan edit: a cycle, refused with the ops that break it",
        PLAN_CYCLE,
        &run(&code, &scratch, PLAN_CYCLE),
    );
    section(
        "b3. and the plan on disk is unchanged",
        PLAN_AFTER,
        &run(&code, &scratch, PLAN_AFTER),
    );

    let added = run(&code, &scratch, PROBLEM_ADD);
    section("c1. problems.add, solution committed and hidden", PROBLEM_ADD, &added);
    if let Some(id) = added
        .value
        .as_ref()
        .ok()
        .and_then(|value| value.get("id"))
        .and_then(|value| value.as_str())
    {
        // The direct tool's job, not code mode's: concluding is `learn_conclude`.
        match objective.conclude_problem(id, ProblemOutcome::Passed, Some("solved unaided")) {
            Ok(_) => section(
                "c2. the same problem after the direct tool concluded it",
                PROBLEM_GET,
                &run(&code, &scratch, PROBLEM_GET),
            ),
            Err(error) => println!("could not conclude {id}: {error}\n"),
        }
    }

    section("d. graph.add, batched and tagged", GRAPH_ADD, &run(&code, &scratch, GRAPH_ADD));

    section(
        "e. a level set directly: there is no such binding",
        SET_LEVEL,
        &run(&code, &scratch, SET_LEVEL),
    );

    let tight = Budget {
        time_ms: 500,
        slice_ms: 500,
        ..Budget::default()
    };
    let report = code.run(&scratch, SPIN, tight);
    section("f. an infinite loop, killed by the budget", SPIN, &report);

    let (runs, spent_ms) = code.stats();
    println!("-- {runs} runs, {spent_ms:.1} ms of sandbox time in total --");
}

/// Runs `script` against the scratch subject with the default budget.
fn run(code: &CodeMode, subject: &Path, script: &str) -> RunReport {
    code.run(subject, script, code.budget())
}

/// Builds the subject through `larry-library`, from nothing, so a rerun is deterministic.
///
/// The levels here stand in for the placement diagnostic. That is a direct tool's job
/// (`learn_skillmap_init`) and never code mode's; the point of the fixture is that the levels exist
/// *because something wrote them to disk*, not because a script asked for them.
fn build_subject(dir: &Path) -> larry_library::Result<Objective> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|error| larry_library::Error::io(dir, error))?;
    }
    let mut subject = Subject::create(dir, "Rust ownership", "scratch-cm")?;
    let objective = subject.create_objective(
        "Rust ownership",
        "read and fix an ownership bug without help",
        4,
    )?;
    let today = larry_library::date::today();
    let days_ago = |days: i64| larry_library::date::add_days(&today, -days).unwrap_or_default();

    let mut map = objective.skill_map()?;
    map.add_subskill("moves", "Move semantics", None)?;
    map.add_subskill("borrows", "Borrowing and lifetimes", None)?;
    map.add_subskill("drop", "Drop and RAII", None)?;

    if let Some(moves) = map.subskill_mut("moves") {
        moves.level = 2;
        for _ in 0..2 {
            let mut entry = Evidence::new(EvidenceKind::Check, EvidenceResult::Pass, false);
            entry.at = format!("{}T09:00:00Z", days_ago(20));
            moves.evidence.push(entry);
        }
        // The memory model reads the trail and schedules the card: due 20 days ago.
        memory::refresh(moves);
    }
    if let Some(borrows) = map.subskill_mut("borrows") {
        borrows.level = 1;
        borrows.last_reviewed = Some(days_ago(3));
        borrows.next_review = Some(days_ago(1));
    }
    objective.save_skill_map(&map)?;

    let plan = Plan::new(vec![
        PlanNode::new("n1", "See a move for what it is").for_subskill("moves"),
        PlanNode::new("n2", "Read a borrow error").for_subskill("borrows").after("n1"),
        PlanNode::new("n3", "Let a value drop").for_subskill("drop").after("n2"),
    ]);
    objective.save_plan(&plan)?;
    Ok(objective)
}

/// Writes the generated `.d.ts` beside the other build artifacts, so it can be read and diffed.
fn write_dts(target: &Path, dts: &str) {
    if std::fs::create_dir_all(target).is_ok() {
        let path = target.join("larry.d.ts");
        if std::fs::write(&path, dts).is_ok() {
            println!("written to {}", path.display());
        }
    }
}

fn section(title: &str, script: &str, report: &RunReport) {
    println!("--- {title} ---");
    for line in script.lines() {
        println!("  | {line}");
    }
    println!(
        "  -> ok={} elapsed={:.1} ms script={} B (from {} B TS) truncated={}",
        report.ok(),
        report.elapsed_ms,
        report.script_bytes,
        report.source_bytes,
        report.truncated
    );
    for log in &report.logs {
        println!("  log: {log}");
    }
    match &report.value {
        Ok(value) => println!("  result: {value}"),
        Err(error) => {
            println!("  error: [{}] {}", error.kind, error.message);
            if let (Some(line), Some(column)) = (error.line, error.column) {
                println!("  at: line {line}, column {column}");
            }
            for suggestion in &error.suggestions {
                println!("  hint: {suggestion}");
            }
        }
    }
    println!();
}

const MAP: &str = r#"
// One call reads the map and the queue, and logs three lines.
const map = larry.skillmap.get();
const due = larry.review.due({ limit: 5 });
const below = map.subskills.filter((s) => s.level < map.targetLevel);
console.log(`${map.topic}: ${below.length} of ${map.subskills.length} below level ${map.targetLevel}`);
console.log(`due now: ${due.map((s) => `${s.id} (${s.overdueDays}d late)`).join(", ") || "nothing"}`);
console.log(`next: ${below.map((s) => `${s.id} L${s.level} — ${s.nextRaise.allowed ? "next level earned" : s.nextRaise.blocker}`).join(" | ")}`);
return { topic: map.topic, below: below.map((s) => s.id), due: due.map((s) => s.id) };
"#;

const PLAN_OK: &str = r#"
// The plan is a DAG of nodes; edges are "to needs from first".
const edited = larry.plan.edit([
  { op: "add_node", id: "n4", label: "Name the owner in a loop", subskill: "moves" },
  { op: "add_edge", from: "n3", to: "n4" },
]);
console.log(`nodes: ${edited.nodes.map((n) => n.id).join(", ")}`);
console.log(`order: ${edited.order.join(" -> ")}`);
console.log(`notes: ${edited.notes.join("; ") || "none"}`);
return { current: edited.current, order: edited.order };
"#;

const PLAN_CYCLE: &str = r#"
// A new node, wired to n1 in both directions: each needs the other first.
// The host refuses it before writing, names the cycle, and suggests the ops that break it.
return larry.plan.edit([
  { op: "add_node", id: "n5", label: "Name the owner in a loop", subskill: "moves" },
  { op: "add_edge", from: "n5", to: "n1" },
  { op: "add_edge", from: "n1", to: "n5" },
]);
"#;

const PLAN_AFTER: &str = r#"
// The refused edit wrote nothing: the plan is still the DAG b1 left behind, with no n5.
const plan = larry.plan.get();
console.log(`order: ${plan.order.join(" -> ")}`);
return { nodes: plan.nodes.map((n) => n.id), current: plan.current };
"#;

const PROBLEM_ADD: &str = r#"
// The solution is committed in the same write, before the learner sees the statement.
const set = larry.problems.add({
  statement: "This loop moves `v` on its first pass and then uses it again. What does the compiler refuse, and why?",
  solution: "`take(v)` moves v, so the second use reads a moved-out value: a value has one owner, and the borrow checker refuses the use after the move. Fix: pass `&v` and have the callee borrow, or move once before the loop if the callee needs ownership.",
  subskill: "moves",
  id: "prob-move-in-a-loop",
});
const read = larry.problems.get(set.id);
console.log(`set ${read.id}: solutionHidden=${read.solutionHidden}, outcome=${read.outcome}`);
console.log(`solution: ${read.solution === undefined ? "withheld, as it must be" : "LEAKED"}`);
return { id: read.id, solutionHidden: read.solutionHidden };
"#;

const PROBLEM_GET: &str = r#"
// After learn_conclude recorded the attempt, the committed solution is revealed.
const read = larry.problems.get("prob-move-in-a-loop");
console.log(`outcome=${read.outcome}, concluded=${read.concluded ?? "not yet"}`);
console.log(`solution: ${read.solution ? read.solution.slice(0, 72) + "…" : "withheld"}`);
return { outcome: read.outcome, solutionHidden: read.solutionHidden, notes: read.notes };
"#;

const GRAPH_ADD: &str = r#"
// What the lesson established, in one write, tagged to the subskill it belongs to.
const ack = larry.graph.add({
  propositions: [
    { id: "prop-one-owner", text: "A value has exactly one owner at a time.", subskill: "moves", sources: ["p. 12"] },
    { id: "prop-move-transfers", text: "Moving a value transfers its ownership.", subskill: "moves", sources: ["p. 18"] },
    { id: "prop-use-after-move", text: "A use after a move is refused by the compiler.", subskill: "moves" },
  ],
  chains: [
    { id: "chain-why-refused", conclusion: "prop-use-after-move", premises: ["prop-one-owner", "prop-move-transfers"], subskill: "moves" },
  ],
});
console.log(`added ${ack.added}, skipped ${ack.skipped}`);
const view = larry.graph.query({ subskill: "moves" });
console.log(`graph for moves: ${view.propositions.length} propositions, ${view.chains.length} chains, ${view.total} in the subject`);
console.log(`a citation, tag stripped: ${view.propositions[0].sources.join(", ")}`);
return { added: ack.added, propositions: view.propositions.map((p) => p.id) };
"#;

const SET_LEVEL: &str = r#"
// A model that wants to "just mark it done". There is no binding for this, on purpose: a level is a
// verdict, and verdicts are direct tools the learner sees.
larry.skillmap.set({ subskill: "moves", level: 4 });
return "unreachable";
"#;

const SPIN: &str = r#"
// A model that forgets to return, or loops on a condition that never ends.
let n = 0;
while (true) {
  n += 1;
}
"#;
