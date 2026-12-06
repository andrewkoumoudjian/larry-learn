//! Four scripts a tutor agent might write, run through code mode: a simple call, composition with
//! filtering, an infinite loop killed by the time limit, and a thrown error with a useful message.
//! Two more show the memory limit and the strict level rules holding in the host.
//!
//! `cargo run -p larry-codemode --example codemode_demo`

use larry_codemode::{Budget, CodeMode, RunReport};

fn main() {
    let code = CodeMode::new();
    println!("== larry-codemode spike ==");
    println!(
        "engine: psychoscript 0.2.1 (headless), budget: {} ms, {} ms slice, {} MiB heap, {} KiB script\n",
        code.budget().time_ms,
        code.budget().slice_ms,
        code.budget().memory_bytes >> 20,
        code.budget().source_bytes >> 10,
    );

    let dts = code.dts();
    println!(
        "generated larry.d.ts: {} bytes, {} lines, {} bindings",
        dts.len(),
        dts.lines().count(),
        dts.matches("): ").count(),
    );
    match write_dts(&dts) {
        Some(path) => println!("written to {path}\n"),
        None => println!("(could not write larry.d.ts)\n"),
    }

    section(
        "1. simple call",
        SIMPLE,
        &code.run(SIMPLE),
    );
    section(
        "2. composition with filtering",
        COMPOSE,
        &code.run(COMPOSE),
    );

    // The same engine, per-run budgets: this one gets a second to live.
    let fast = CodeMode::with_budget(Budget {
        time_ms: 500,
        slice_ms: 500,
        ..Budget::default()
    });
    section("3. infinite loop, killed by the time limit", SPIN, &fast.run(SPIN));

    section("4. a thrown error, with the line and what to do", THROWN, &code.run(THROWN));

    // Memory: a small heap, plenty of time, so the heap limit is what stops it.
    let tight = CodeMode::with_budget(Budget {
        time_ms: 5_000,
        slice_ms: 5_000,
        memory_bytes: 8 << 20,
        ..Budget::default()
    });
    section("5. heap limit", HOG, &tight.run(HOG));

    section("6. the doctrine accepts evidence, not grades", DOCTRINE, &code.run(DOCTRINE));

    let (runs, spent_ms) = code.stats();
    println!("\n-- {} runs on the default engine, {spent_ms:.1} ms total --", runs);
    println!("-- startup: {} --", startup_ms());
}

/// Writes the generated `.d.ts` beside the other build artifacts, so it can be read and diffed.
fn write_dts(dts: &str) -> Option<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/larry-shots");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("larry.d.ts");
    std::fs::write(&path, dts).ok()?;
    Some(path.display().to_string())
}

/// A no-op run is the per-run cost of the VM: a fresh heap, builtins, globals, one compile.
fn startup_ms() -> String {
    let code = CodeMode::new();
    let mut best = f64::MAX;
    let mut worst: f64 = 0.0;
    for _ in 0..10 {
        let report = code.run("return 1;");
        best = best.min(report.elapsed_ms);
        worst = worst.max(report.elapsed_ms);
    }
    format!("{best:.2} ms per trivial run (best of 10), {worst:.2} ms worst")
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

const SIMPLE: &str = r#"
// What is left to earn in this objective?
const map = larry.skillmap.get();
const open = map.subskills.filter((s) => s.level < map.targetLevel);
console.log(`${open.length} of ${map.subskills.length} subskills below level ${map.targetLevel}`);
return open.map((s) => ({ id: s.id, level: s.level }));
"#;

const COMPOSE: &str = r#"
// 50 hits never reach the context: filter, cut, and return three lines.
const hits = larry.kb.search("why does moving a value break my loop", { k: 50 });
const short = hits
  .filter((h) => h.snippet.includes("owner"))
  .slice(0, 3)
  .map((h) => `${h.locator}: ${h.snippet.slice(0, 70)}`);
console.log(`searched ${hits.length}, kept ${short.length}`);
return { searched: hits.length, citations: short };
"#;

const SPIN: &str = r#"
// A model that forgets to return, or loops on a condition that never ends.
let n = 0;
while (true) {
  n += 1;
}
"#;

const THROWN: &str = r#"
// Invented an evidence kind, because nothing in the prompt said which ones exist.
larry.evidence.add({ subskill: "moves", kind: "observed", result: "excellent" });
"#;

const HOG: &str = r#"
// Retention beats the heap limit long before the clock runs out.
const keep: string[] = [];
while (true) {
  keep.push("0123456789abcdef".repeat(4096));
}
"#;

const DOCTRINE: &str = r#"
// One pass is not a level. The host says so, and says what is missing.
const first = larry.evidence.add({ subskill: "moves", kind: "check", result: "pass", prompted: true });
console.log(`level ${first.levelBefore} -> ${first.levelAfter}, raised=${first.raised}, missing: ${first.blockedBy.join("; ")}`);
const second = larry.evidence.add({ subskill: "moves", kind: "recall", result: "pass", prompted: false });
console.log(`level ${second.levelBefore} -> ${second.levelAfter}, raised=${second.raised}: ${second.reason}`);
return { first, second };
"#;
