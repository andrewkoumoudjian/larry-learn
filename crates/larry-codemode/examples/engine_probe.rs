//! What the engine actually does, checked rather than assumed: async host calls, promises,
//! generators, the globals a script can reach, error text, and where the limits bite.
//!
//! `cargo run -p larry-codemode --example engine_probe`

use std::time::Instant;

use psychoscript::{Clock, Failure, HostFunction, HostValue, Limits, Runtime};

fn main() {
    println!("== engine probe: psychoscript 0.2.1, headless ==");

    let slow = HostFunction::new_async(|_args, _call| async {
        // A host call that takes a turn of the executor, as `learn_ask` would take the learner's
        // answer: the script awaits it like any promise.
        Ok::<HostValue, HostValue>(HostValue::Number(42.0))
    })
    .named("slow");

    let sleepy = HostFunction::new(|_args, _call| {
        std::thread::sleep(std::time::Duration::from_millis(300));
        Ok::<HostValue, HostValue>(HostValue::Null)
    })
    .named("sleepy");
    let sleepy_again = sleepy.clone();

    let runtime = Runtime::make()
        .limits(Limits {
            timeout_ms: Some(2_000),
            slice_ms: Some(2_000),
            clock: Clock::Wall,
            ..Default::default()
        })
        .globals(move |_run| {
            [
                ("larry", HostValue::object([
                    ("slow", HostValue::Function(slow.clone())),
                    ("sleepy", HostValue::Function(sleepy.clone())),
                ])),
            ]
        });

    probe(&runtime, "async host call, awaited", "const v = await larry.slow(); return v;");
    probe(
        &runtime,
        "Promise.all over two host calls",
        "const [a, b] = await Promise.all([larry.slow(), larry.slow()]); return a + b;",
    );
    probe(
        &runtime,
        "async function + try/catch",
        "async function f() { return 1; } try { return await f(); } catch (e) { return e.message; }",
    );
    probe(
        &runtime,
        "sync generator",
        "function* g() { yield 1; yield 2; } return [...g()];",
    );
    probe(
        &runtime,
        "async generator + for await",
        "async function* g() { yield 1; yield 2; } const out = []; for await (const v of g()) out.push(v); return out;",
    );
    probe(&runtime, "clock is visible", "return typeof new Date().toISOString();");
    probe(&runtime, "fetch is absent", "return typeof fetch;");
    probe(&runtime, "setTimeout is absent", "return typeof setTimeout;");
    probe(&runtime, "require('fs') is refused", "try { require('fs'); return 'loaded'; } catch (e) { return e.message; }");
    probe(&runtime, "await on a rejected host failure", "try { throw (function(){ throw new Error('inner'); })(); } catch (e) { return e.message; }");
    probe(&runtime, "host failure kind survives to catch", "try { larry.nope(); } catch (e) { return e.name + ': ' + e.message; }");
    probe(&runtime, "deep recursion is a RangeError", "function f(n) { return f(n + 1); } try { f(0); } catch (e) { return e.name; }");

    // Wall-clock timeout covers a host call that blocks the thread.
    let impatient = Runtime::make()
        .limits(Limits {
            timeout_ms: Some(100),
            clock: Clock::Wall,
            ..Default::default()
        })
        .globals(move |_run| {
            [("larry", HostValue::object([("sleepy", HostValue::Function(sleepy_again.clone()))]))]
        });
    let started = Instant::now();
    let outcome = impatient.execute("larry.sleepy(); return 'returned';");
    println!(
        "\nsleeping host call under a 100 ms budget: {:?} after {:?}",
        outcome.result.as_ref().err().map(|d| d.kind.name()),
        started.elapsed()
    );

    // Compile cost by script size: the erasure plus the engine's own compile.
    for lines in [10, 100, 1_000] {
        let body = "{ acc += 1;\nconst xs = [1, 2, 3];\nxs.map((x) => x + acc); }\n".repeat(lines / 3);
        let script = format!("let acc = 0;\n{body}return acc;\n");
        let started = Instant::now();
        let stripped = larry_codemode::strip::erase_types(&script);
        let erased = started.elapsed();
        let started = Instant::now();
        let outcome = runtime.execute(script.as_str());
        let ran = started.elapsed();
        println!(
            "{:>5} B script: erase {:?} (ok={}), run {:?} (ok={})",
            script.len(),
            erased,
            stripped.is_ok(),
            ran,
            outcome.result.is_ok()
        );
    }

    // What a host failure with no suggestions looks like uncaught.
    let strict = Runtime::make().globals(|_run| {
        let refuse = HostFunction::new(|_args, _call| {
            Err::<HostValue, _>(Failure::new("LarryRule", "no").into())
        })
        .named("refuse");
        [("larry", HostValue::object([("refuse", HostValue::Function(refuse))]))]
    });
    let outcome = strict.execute("larry.refuse();");
    if let Err(diagnostic) = &outcome.result {
        println!("\nuncaught host failure: kind={} location={:?}", diagnostic.kind.name(), diagnostic.location);
        println!("message:\n{}", diagnostic.message_lossy());
    }
}

fn probe(runtime: &Runtime, what: &str, code: &str) {
    let started = Instant::now();
    let outcome = runtime.execute(code);
    let status = match &outcome.result {
        Ok(value) => format!("{value}"),
        Err(diagnostic) => format!("ERR {}: {}", diagnostic.kind.name(), first_line(&diagnostic.message_lossy())),
    };
    println!("{:<44} {:>8.2?}  {}", what, started.elapsed(), status);
}

fn first_line(message: &str) -> String {
    message.lines().next().unwrap_or("").to_owned()
}
