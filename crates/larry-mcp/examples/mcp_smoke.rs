//! A scripted Socratic sitting over the real MCP endpoint: start the server against a sandbox
//! subject, drive it with JSON-RPC over Streamable HTTP, and answer each `learn_ask` from another
//! thread through the app-facing question registry — the way the dock does.
//!
//! The sequence is the doctrine, end to end: placement and a phase transition, two misses and the
//! `learn_explain` gate, a telling that makes the next pass unspaced, a refused raise, a spaced
//! recall, then the raise.
//!
//! Run with `CARGO_TARGET_DIR=target/larry-mcp cargo run -p larry-mcp --example mcp_smoke`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use larry_library::Library;
use larry_mcp::{Answer, AskKind, Config, LarryMcp, SessionScope};
use serde_json::{Value, json};

fn main() {
    if let Err(error) = run() {
        eprintln!("mcp-smoke: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let sandbox = std::path::Path::new("target/mcp-sandbox");
    if sandbox.exists() {
        std::fs::remove_dir_all(sandbox).map_err(|error| format!("could not reset the sandbox: {error}"))?;
    }
    std::fs::create_dir_all(sandbox).map_err(|error| format!("could not create the sandbox: {error}"))?;
    let root = sandbox.join("library");

    // The app creates the subject; every learning file after this is written by the tools.
    let mut library = Library::open(&root).map_err(|error| format!("could not open the library: {error}"))?;
    let subject = library.create_subject("Rust ownership").map_err(|error| format!("could not create the subject: {error}"))?;
    let subject_dir = subject.dir().to_path_buf();
    println!("subject: {}", subject_dir.display());

    let scope = SessionScope::new(&subject_dir, "ses_smoke").with_label("Rust ownership · smoke");
    let mcp = Arc::new(LarryMcp::start(Config::new(&root, scope)).map_err(|error| format!("could not start: {error}"))?);
    let descriptor = mcp.acp_server_descriptor();
    println!("acp server descriptor: {}", serde_json::to_string(&descriptor).unwrap_or_default());
    let url = descriptor.get("url").and_then(Value::as_str).ok_or("the descriptor has no url")?.to_owned();
    let token = mcp.default_session().token().to_owned();

    let stop = Arc::new(AtomicBool::new(false));
    let responder = {
        let mcp = mcp.clone();
        let stop = stop.clone();
        std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                for pending in mcp.pending_questions() {
                    let view = &pending.view;
                    let prompt = view.prompt.to_ascii_uppercase();
                    let right = prompt.contains("RIGHT") || prompt.contains("DIAG-1");
                    let answer = match view.kind {
                        AskKind::Choice => {
                            let pick = view
                                .options
                                .iter()
                                .find(|option| option.id == if right { "right" } else { "wrong" })
                                .or_else(|| view.options.first());
                            match pick {
                                Some(option) => Answer::new(view.question_id.clone()).with_selected(vec![option.id.clone()]),
                                None => continue,
                            }
                        }
                        AskKind::Free => Answer::new(view.question_id.clone()).with_text("it is the borrow checker"),
                        AskKind::Confidence => Answer::new(view.question_id.clone()).with_confidence(3),
                    };
                    if let Err(error) = mcp.answer_question(&view.question_id, answer) {
                        eprintln!("responder: {} ({error})", view.question_id);
                    }
                }
                std::thread::sleep(Duration::from_millis(3));
            }
        })
    };

    let mut rpc = Rpc::new(&url, &token);
    let init = rpc.initialize()?;
    let init = &init["result"];
    println!(
        "initialize: protocol {} · {}",
        init["protocolVersion"].as_str().unwrap_or("?"),
        init["serverInfo"]["name"].as_str().unwrap_or("?")
    );
    let tools = rpc.request("tools/list", json!({}))?;
    let names: Vec<&str> = tools["tools"].as_array().map(|tools| tools.iter().filter_map(|tool| tool["name"].as_str()).collect()).unwrap_or_default();
    println!("tools/list: {} tools — {}", names.len(), names.join(", "));

    section("placement");
    show("learn_objective_create", &rpc.tool("learn_objective_create", json!({
        "title": "Rust ownership",
        "goal": "explain and fix borrow-checker errors unaided",
    })));
    show("learn_skillmap_init", &rpc.tool("learn_skillmap_init", json!({
        "subskills": [
            { "id": "moves", "name": "Move semantics", "initial_level": 1, "placement_note": "knew moves happen, could not say when" },
            { "id": "borrows", "name": "Borrow rules" }
        ],
    })));

    section("diagnostic (two more graded questions)");
    for probe in ["DIAG-1-RIGHT: what happens to `a` after `let b = a;`?", "DIAG-2: can two `&mut` exist at once?"] {
        ask_and_grade(&mut rpc, "moves", probe, "diagnostic");
    }
    show("learn_phase finish_diagnostic", &rpc.tool("learn_phase", json!({ "event": "finish_diagnostic" })));

    section("the explain gate: one miss is not enough");
    ask_and_grade(&mut rpc, "borrows", "WHY-1: why does this move invalidate `a`?", "explain_why");
    show("learn_explain after_attempts (1 miss)", &rpc.tool("learn_explain", json!({
        "subskill": "borrows",
        "reason": "after_attempts",
        "summary": "a move transfers ownership",
    })));
    ask_and_grade(&mut rpc, "borrows", "WHY-2: why does the borrow end before the move?", "explain_why");
    show("learn_explain after_attempts (2 misses)", &rpc.tool("learn_explain", json!({
        "subskill": "borrows",
        "reason": "after_attempts",
        "summary": "a borrow ends at its last use, so the move is legal after it",
    })));

    section("a telling makes the next pass unspaced");
    let immediate = ask_and_grade(&mut rpc, "borrows", "RECALL-1-RIGHT: in one line, when is a move legal after a borrow?", "recall");
    println!("   immediate recall after the telling: spaced = {immediate}");
    show("learn_skillmap_update (raise refused)", &rpc.tool("learn_skillmap_update", json!({
        "subskill": "borrows",
        "level": 1,
    })));

    section("a spaced recall, then the raise");
    ask_and_grade(&mut rpc, "borrows", "FILLER: predict what this snippet prints", "predict");
    let spaced = ask_and_grade(&mut rpc, "borrows", "RECALL-2-RIGHT: now re-derive it from the borrow's last use", "review");
    println!("   recall two questions later: spaced = {spaced}");
    let raised = rpc.tool("learn_skillmap_update", json!({ "subskill": "borrows", "level": 1 }));
    show("learn_skillmap_update (raise earned)", &raised);
    if !raised.is_error {
        println!("{}", rpc.tool("learn_progress_render", json!({})).text);
    }

    section("plan");
    show("learn_plan_set (cycle refused)", &rpc.tool("learn_plan_set", json!({
        "nodes": [
            { "id": "a", "label": "Borrow rules", "subskill": "borrows", "deps": ["b"] },
            { "id": "b", "label": "Move semantics", "subskill": "moves", "deps": ["a"] }
        ],
    })));
    let plan = rpc.tool("learn_plan_set", json!({
        "nodes": [
            { "id": "moves-first", "label": "Say when a value moves", "subskill": "moves" },
            { "id": "borrow-second", "label": "Read a borrow error", "subskill": "borrows", "deps": ["moves-first"] }
        ],
    }));
    show("learn_plan_set (valid DAG)", &plan);
    show("learn_plan_advance", &rpc.tool("learn_plan_advance", json!({ "node": "moves-first" })));

    section("save state");
    let exported = rpc.tool("learn_state_export", json!({}));
    show("learn_state_export", &exported);
    for line in exported.text.lines().take(6) {
        println!("   | {line}");
    }

    section("carry that state to a second objective");
    show("learn_objective_create (resumed)", &rpc.tool("learn_objective_create", json!({
        "title": "Rust ownership, resumed",
        "goal": "same goal, in a fresh objective",
        "slug": "rust-ownership-resumed",
        "set_active": false,
    })));
    let imported = rpc.tool("learn_state_import", json!({
        "objective": "rust-ownership-resumed",
        "block": exported.text,
    }));
    show("learn_state_import", &imported);
    if let Some(subskills) = imported.structured["subskills"].as_array() {
        let levels: Vec<String> = subskills
            .iter()
            .map(|subskill| {
                format!(
                    "{} {}/5",
                    subskill["id"].as_str().unwrap_or("?"),
                    subskill["level"].as_u64().unwrap_or_default()
                )
            })
            .collect();
        println!("   came in as a starting point: {}", levels.join(", "));
    }

    section("grading without a question");
    show("learn_grade (unknown question)", &rpc.tool("learn_grade", json!({
        "question_id": "q999",
        "result": "pass",
        "note": "smoke: the server never posed this one",
    })));

    section("stdio child (what a stdio-only agent gets)");
    stdio_child(&mcp)?;

    stop.store(true, Ordering::Release);
    responder.join().map_err(|_| "the responder thread panicked".to_owned())?;
    println!("\nserver stopped; files under {}", root.display());
    Ok(())
}

fn section(title: &str) {
    println!("\n== {title} ==");
}

/// Launches the stdio example the way an ACP agent would, from the app's own descriptor, and asks
/// one question through it: the child has no endpoint of its own, so `learn_ask` has to come back
/// to this process's dock and be answered by the responder thread.
fn stdio_child(mcp: &LarryMcp) -> Result<(), String> {
    let here = std::env::current_exe().map_err(|error| format!("could not find this example: {error}"))?;
    let child = here.with_file_name(format!("larry_mcp_stdio{}", std::env::consts::EXE_SUFFIX));
    if !child.exists() {
        println!("   skipped: build the stdio example first (cargo build -p larry-mcp --examples)");
        return Ok(());
    }
    let session = mcp.default_session();
    let descriptor = session.acp_stdio_descriptor(&child, &["--larry-mcp-stdio".to_owned()]);
    let mut command = Child::spawn(&child, &descriptor)?;
    let init = command.call(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "mcp-smoke", "version": "0.1.0" }
        }
    }))?;
    println!("acp stdio descriptor: command {} · {} env entries", child.display(), descriptor["env"].as_array().map(Vec::len).unwrap_or_default());
    println!("initialize: protocol {} · {}", init["result"]["protocolVersion"].as_str().unwrap_or("?"), init["result"]["serverInfo"]["name"].as_str().unwrap_or("?"));
    command.notify("notifications/initialized")?;
    let tools = command.call(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))?;
    println!("tools/list: {} tools over stdio", tools["result"]["tools"].as_array().map(Vec::len).unwrap_or_default());

    let context = command.tool("learn_context", json!({}))?;
    let subject = context.structured["subject"]["slug"].as_str().unwrap_or("?").to_owned();
    let subskills = context.structured["skill_map"]["subskills"].as_array().map(Vec::len).unwrap_or_default();
    println!("learn_context: subject {subject} · {subskills} subskills read from the same files");

    let asked = command.tool("learn_ask", json!({
        "subskill": "borrows",
        "move": "recall",
        "kind": "choice",
        "prompt": "RIGHT-STDIO: where does a borrow end?",
        "options": [
            { "id": "right", "text": "at its last use" },
            { "id": "wrong", "text": "when the value is dropped" }
        ],
        "correct": ["right"],
    }))?;
    if asked.is_error {
        return Err(format!("learn_ask over stdio failed: {}", asked.text));
    }
    println!(
        "learn_ask over stdio: answered through the app's dock, auto_result {} · question {}",
        asked.structured["auto_result"].as_str().unwrap_or("?"),
        asked.structured["question_id"].as_str().unwrap_or("?")
    );
    Ok(())
}

/// A stdio MCP server child: one JSON-RPC message per line, in and out.
struct Child {
    process: std::process::Child,
    writer: std::process::ChildStdin,
    reader: std::io::BufReader<std::process::ChildStdout>,
}

impl Child {
    fn spawn(binary: &std::path::Path, descriptor: &Value) -> Result<Self, String> {
        use std::process::{Command, Stdio};
        let mut command = Command::new(binary);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        for entry in descriptor["env"].as_array().map(Vec::as_slice).unwrap_or_default() {
            if let (Some(name), Some(value)) = (entry["name"].as_str(), entry["value"].as_str()) {
                command.env(name, value);
            }
        }
        if let Some(args) = descriptor["args"].as_array() {
            for arg in args.iter().filter_map(Value::as_str) {
                command.arg(arg);
            }
        }
        let mut process = command.spawn().map_err(|error| format!("could not start {binary:?}: {error}"))?;
        let writer = process.stdin.take().ok_or("the child has no stdin")?;
        let stdout = process.stdout.take().ok_or("the child has no stdout")?;
        Ok(Self { process, writer, reader: std::io::BufReader::new(stdout) })
    }

    fn call(&mut self, message: Value) -> Result<Value, String> {
        self.send(&message)?;
        self.read()
    }

    fn notify(&mut self, method: &str) -> Result<(), String> {
        self.send(&json!({ "jsonrpc": "2.0", "method": method }))
    }

    fn tool(&mut self, name: &str, arguments: Value) -> Result<ToolCall, String> {
        let result = self.call(json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }))?;
        let result = &result["result"];
        let text = result["content"]
            .as_array()
            .and_then(|blocks| blocks.first())
            .and_then(|block| block["text"].as_str())
            .unwrap_or_default()
            .to_owned();
        Ok(ToolCall {
            is_error: result["isError"].as_bool().unwrap_or(false),
            structured: result["structuredContent"].clone(),
            text,
        })
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        use std::io::Write;
        writeln!(self.writer, "{message}").map_err(|error| format!("writing to the child: {error}"))?;
        self.writer.flush().map_err(|error| format!("flushing the child's stdin: {error}"))
    }

    fn read(&mut self) -> Result<Value, String> {
        use std::io::BufRead;
        let mut line = String::new();
        let read = self.reader.read_line(&mut line).map_err(|error| format!("reading the child: {error}"))?;
        if read == 0 {
            return Err("the child closed its stdout".to_owned());
        }
        serde_json::from_str(line.trim()).map_err(|error| format!("the child's line is not JSON-RPC: {error}"))
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        drop(self.process.kill());
        drop(self.process.wait());
    }
}

/// Poses a question and grades it from the dock's automatic result: the model's side of the loop.
fn ask_and_grade(rpc: &mut Rpc, subskill: &str, prompt: &str, r#move: &str) -> bool {
    let asked = rpc.tool("learn_ask", json!({
        "subskill": subskill,
        "move": r#move,
        "kind": "choice",
        "prompt": prompt,
        "options": [
            { "id": "right", "text": "the borrow ends at its last use" },
            { "id": "wrong", "text": "a borrow lasts until the value is dropped" }
        ],
        "correct": ["right"],
    }));
    show(&format!("learn_ask {rm}", rm = r#move), &asked);
    if asked.is_error {
        return false;
    }
    let id = asked.structured["question_id"].as_str().unwrap_or_default().to_owned();
    let auto = asked.structured["auto_result"].as_str().unwrap_or("partial").to_owned();
    let graded = rpc.tool("learn_grade", json!({
        "question_id": id,
        "result": auto,
        "note": format!("smoke: {prompt}"),
    }));
    show("learn_grade", &graded);
    graded.structured["spaced"].as_bool().unwrap_or(false)
}

/// A tool call's outcome, as the model reads it.
struct ToolCall {
    is_error: bool,
    structured: Value,
    text: String,
}

fn show(label: &str, call: &ToolCall) {
    let verdict = if call.is_error { "REFUSED" } else { "ok" };
    println!("{label:<44} {verdict}");
    if call.is_error {
        let first = call.text.lines().next().unwrap_or_default();
        println!("   ! {first}");
        return;
    }
    for key in ["phase_after", "level_after", "raised", "spaced", "prompted", "auto_result", "misses_in_a_row", "may_explain", "next_review", "complete", "current"] {
        if let Some(value) = call.structured.get(key)
            && !value.is_null()
        {
            println!("   {key}: {value}");
        }
    }
    if let Some(map) = call.structured.get("skill_map") {
        println!("   skill map: {} ({}%)", map["topic"].as_str().unwrap_or("?"), map["percent"].as_u64().unwrap_or_default());
    }
}

/// A minimal MCP client: one JSON-RPC message per POST, JSON or SSE back.
struct Rpc {
    agent: ureq::Agent,
    url: String,
    token: String,
    session: Option<String>,
    next: u64,
}

impl Rpc {
    fn new(url: &str, token: &str) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .into();
        Self { agent, url: url.to_owned(), token: token.to_owned(), session: None, next: 1 }
    }

    fn initialize(&mut self) -> Result<Value, String> {
        let id = self.take_id();
        let (headers, value) = self.post(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "mcp-smoke", "version": "0.1.0" }
            }
        }))?;
        for (name, value) in &headers {
            if name.eq_ignore_ascii_case("mcp-session-id") {
                self.session = Some(value.clone());
            }
        }
        self.notify("notifications/initialized", json!({}))?;
        Ok(value)
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.post(json!({ "jsonrpc": "2.0", "method": method, "params": params }))?;
        Ok(())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.take_id();
        let (_, value) = self.post(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        }))?;
        if let Some(error) = value.get("error") {
            return Err(format!("{method}: {}", error["message"].as_str().unwrap_or("failed")));
        }
        Ok(value.get("result").cloned().unwrap_or(Value::Null))
    }

    fn tool(&mut self, name: &str, arguments: Value) -> ToolCall {
        match self.request("tools/call", json!({ "name": name, "arguments": arguments })) {
            Ok(result) => {
                let is_error = result["isError"].as_bool().unwrap_or(false);
                let text = result["content"]
                    .as_array()
                    .and_then(|blocks| blocks.first())
                    .and_then(|block| block["text"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                ToolCall { is_error, structured: result["structuredContent"].clone(), text }
            }
            Err(error) => ToolCall { is_error: true, structured: Value::Null, text: error },
        }
    }

    fn take_id(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        id
    }

    fn post(&mut self, body: Value) -> Result<(Vec<(String, String)>, Value), String> {
        let mut request = self
            .agent
            .post(&self.url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("authorization", format!("Bearer {}", self.token));
        if let Some(session) = &self.session {
            request = request.header("mcp-session-id", session.as_str());
            request = request.header("mcp-protocol-version", "2025-06-18");
        }
        let mut response = request.send(body.to_string()).map_err(|error| format!("POST {}: {error}", self.url))?;
        let status = response.status();
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .filter_map(|(name, value)| value.to_str().ok().map(|value| (name.as_str().to_owned(), value.to_owned())))
            .collect();
        let text = response.body_mut().read_to_string().map_err(|error| format!("reading the MCP answer: {error}"))?;
        if !status.is_success() {
            return Err(format!("HTTP {status}: {text}"));
        }
        if text.trim().is_empty() {
            return Ok((headers, Value::Null));
        }
        let value = if content_type.contains("text/event-stream") { last_sse_data(&text)? } else {
            serde_json::from_str(&text).map_err(|error| format!("the MCP answer is not JSON: {error}"))?
        };
        Ok((headers, value))
    }
}

/// The last `data:` payload of an SSE stream: the JSON-RPC response.
fn last_sse_data(text: &str) -> Result<Value, String> {
    for event in text.rsplit("\n\n") {
        let data: String = event
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim_start)
            .collect::<Vec<_>>()
            .join("");
        if data.is_empty() {
            continue;
        }
        if let Ok(value) = serde_json::from_str(&data) {
            return Ok(value);
        }
    }
    Err(format!("no JSON-RPC message in the SSE stream: {text}"))
}
