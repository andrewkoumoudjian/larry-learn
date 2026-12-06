//! The textbook index through the real MCP endpoint: start the server against a sandbox subject,
//! index a PDF with `learn_source_ingest` while it reports its phase, then search it with
//! `learn_source_search` and print the citations — including the passage it refuses to hand over
//! because it repeats the answer to an open practice problem.
//!
//! Run with:
//!
//! ```text
//! TMPDIR=target/tmp LARRY_KB_MODELS=target/kb-sandbox/models \
//! PDFIUM_LIB_PATH=target/kb-sandbox/pdfium/lib/libpdfium.so \
//! CARGO_TARGET_DIR=target/larry-mcp cargo run -p larry-mcp --example source_smoke
//! ```
//!
//! The PDF defaults to `target/kb-sandbox/sources/calculus-vol1.pdf`; pass another as the first
//! argument. Indexing 875 pages takes about three minutes (a small PDF: seconds).

use std::sync::Arc;
use std::time::{Duration, Instant};

use larry_library::Library;
use larry_mcp::{Config, LarryMcp, SessionScope};
use serde_json::{Value, json};

const QUERIES: [&str; 2] = ["chain rule intuition", "limit of sin x over x"];

fn main() {
    if let Err(error) = run() {
        eprintln!("source-smoke: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let pdf = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target/kb-sandbox/sources/calculus-vol1.pdf"));
    if !pdf.is_file() {
        return Err(format!("no PDF at {} (pass one as the first argument)", pdf.display()));
    }

    let sandbox = std::path::Path::new("target/kb-source-smoke");
    if sandbox.exists() {
        std::fs::remove_dir_all(sandbox).map_err(|error| format!("could not reset the sandbox: {error}"))?;
    }
    std::fs::create_dir_all(sandbox).map_err(|error| format!("could not create the sandbox: {error}"))?;
    let root = sandbox.join("library");
    let mut library = Library::open(&root).map_err(|error| format!("could not open the library: {error}"))?;
    let subject = library
        .create_subject("Calculus")
        .map_err(|error| format!("could not create the subject: {error}"))?;
    let subject_dir = subject.dir().to_path_buf();
    let sources = subject_dir.join("sources");
    std::fs::create_dir_all(&sources).map_err(|error| format!("could not create sources: {error}"))?;
    let copy = sources.join(pdf.file_name().unwrap_or_else(|| std::ffi::OsStr::new("source.pdf")));
    std::fs::copy(&pdf, &copy).map_err(|error| format!("could not copy {}: {error}", pdf.display()))?;
    println!("subject  {}", subject_dir.display());
    println!("source   {} ({:.1} MiB)", copy.display(), file_mib(&copy));

    let scope = SessionScope::new(&subject_dir, "ses_source").with_label("Calculus · sources");
    let mcp = Arc::new(LarryMcp::start(Config::new(&root, scope)).map_err(|error| format!("could not start: {error}"))?);
    let descriptor = mcp.acp_server_descriptor();
    let url = descriptor
        .get("url")
        .and_then(Value::as_str)
        .ok_or("the descriptor has no url")?
        .to_owned();
    let token = mcp.default_session().token().to_owned();
    let mut rpc = Rpc::new(&url, &token);
    rpc.initialize()?;

    section("before indexing");
    let missing = rpc.tool("learn_source_search", json!({ "query": "chain rule" }));
    println!("isError={} · {}", missing.is_error, first_line(&missing.text));

    section("ingest (asynchronous: a job id comes back at once)");
    let started = Instant::now();
    let message = rpc.tool(
        "learn_source_ingest",
        json!({ "path": copy.display().to_string(), "license": "CC BY 4.0" }),
    );
    if message.is_error {
        return Err(message.text);
    }
    let job = message.structured["job"].as_str().unwrap_or_default().to_owned();
    println!("job      {job} · {}", message.structured["next"].as_str().unwrap_or(""));
    println!("started in {} ms (the call returned before any indexing)", started.elapsed().as_millis());
    let report = poll(&mut rpc, &job)?;

    section("ingest report");
    for key in [
        "pages",
        "chunks",
        "formulas",
        "formulas_refused",
        "formulas_in_chunks",
        "formulas_in_chunks_bad",
        "figures",
        "crops",
        "exercises",
        "answered",
        "db_bytes",
    ] {
        println!("{key:<22} {}", report[key]);
    }

    section("search: citations the tutor can show");
    for query in QUERIES {
        println!("\n> {query}");
        let hits = rpc.tool("learn_source_search", json!({ "query": query, "k": 3 }));
        if hits.is_error {
            return Err(hits.text);
        }
        for hit in hits.structured["hits"].as_array().cloned().unwrap_or_default() {
            println!(
                "  {:.4}  {}  [{}]",
                hit["score"].as_f64().unwrap_or_default(),
                hit["cite"].as_str().unwrap_or("?"),
                hit["id"].as_str().unwrap_or("?")
            );
            println!("        {}", first_line(hit["text"].as_str().unwrap_or("(withheld)")));
        }
    }

    section("the open-question guard (SOCRATIC.md §3.2)");
    let hits = rpc.tool("learn_source_search", json!({ "query": "chain rule intuition", "k": 1 }));
    let answer = hits.structured["hits"][0]["text"].as_str().unwrap_or_default();
    let quote: String = answer.split_whitespace().take(40).collect::<Vec<_>>().join(" ");
    rpc.tool("learn_objective_create", json!({
        "title": "The chain rule",
        "goal": "differentiate a composite function unaided",
    }));
    let posed = rpc.tool("learn_problem", json!({
        "statement": "Differentiate h(x) = cos(5x^2).",
        "solution": quote,
    }));
    if posed.is_error {
        return Err(posed.text);
    }
    println!("problem  {} committed, statement only", posed.structured["id"].as_str().unwrap_or("?"));
    println!("solution committed from the book's own wording ({} words)", quote.split_whitespace().count());
    let guarded = rpc.tool("learn_source_search", json!({ "query": "chain rule intuition", "k": 3 }));
    for hit in guarded.structured["hits"].as_array().cloned().unwrap_or_default() {
        println!(
            "  {}  withheld={}  {}",
            hit["cite"].as_str().unwrap_or("?"),
            hit["withheld"],
            hit["why"].as_str().map(first_line).unwrap_or_default()
        );
    }
    println!("withheld {} of {}", guarded.structured["withheld"], guarded.structured["hits"].as_array().map_or(0, Vec::len));

    section("code mode sees the same corpus");
    let script = "const hits = larry.kb.search('chain rule intuition', { k: 2 });\n\
                  return { kb: larry.context().kb, hits: hits.map((h) => h.locator) };";
    let coded = rpc.tool("learn_code", json!({ "script": script }));
    if coded.is_error {
        println!("learn_code isError: {}", first_line(&coded.text));
    } else {
        println!("{}", serde_json::to_string_pretty(&coded.structured["result"]).unwrap_or_default());
    }

    Ok(())
}

/// Polls the job until it ends, printing each phase as it changes.
fn poll(rpc: &mut Rpc, job: &str) -> Result<Value, String> {
    let mut last = String::new();
    let started = Instant::now();
    loop {
        let status = rpc.tool("learn_source_ingest", json!({ "job": job }));
        if status.is_error {
            return Err(format!("polling {job}: {}", status.text));
        }
        let stage = status.structured["stage"].as_str().unwrap_or("").to_owned();
        if stage != last {
            println!(
                "  {:>6.1} s  {:<10} {stage}",
                status.structured["elapsed_seconds"].as_f64().unwrap_or_default(),
                status.structured["state"].as_str().unwrap_or("?")
            );
            last = stage;
        }
        match status.structured["state"].as_str().unwrap_or_default() {
            "done" => {
                println!("  indexed in {} s", started.elapsed().as_secs());
                return Ok(status.structured["report"].clone());
            }
            "failed" => {
                return Err(format!(
                    "the ingest failed: {}",
                    status.structured["error"].as_str().unwrap_or("no reason given")
                ));
            }
            _ => std::thread::sleep(Duration::from_millis(1_500)),
        }
    }
}

fn section(title: &str) {
    println!("\n=== {title} ===");
}

fn first_line(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty()).unwrap_or("").trim();
    let mut out: String = line.chars().take(150).collect();
    if line.chars().count() > 150 {
        out.push('…');
    }
    out
}

fn file_mib(path: &std::path::Path) -> f64 {
    std::fs::metadata(path).map(|meta| meta.len() as f64 / 1048576.0).unwrap_or(0.0)
}

/// A minimal MCP client: one JSON-RPC message per POST, JSON or SSE back.
struct Rpc {
    agent: ureq::Agent,
    url: String,
    token: String,
    session: Option<String>,
    next: u64,
}

struct ToolCall {
    is_error: bool,
    structured: Value,
    text: String,
}

impl Rpc {
    fn new(url: &str, token: &str) -> Self {
        let agent: ureq::Agent = net_trust::agent_config()
            .timeout_global(Some(Duration::from_secs(600)))
            .build()
            .into();
        Self {
            agent,
            url: url.to_owned(),
            token: token.to_owned(),
            session: None,
            next: 1,
        }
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
                "clientInfo": { "name": "source-smoke", "version": "0.1.0" }
            }
        }))?;
        for (name, value) in &headers {
            if name.eq_ignore_ascii_case("mcp-session-id") {
                self.session = Some(value.clone());
            }
        }
        self.post(json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} }))?;
        Ok(value)
    }

    fn tool(&mut self, name: &str, arguments: Value) -> ToolCall {
        let id = self.take_id();
        let sent = self.post(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }));
        match sent {
            Ok((_, value)) => {
                if let Some(error) = value.get("error") {
                    return ToolCall {
                        is_error: true,
                        structured: Value::Null,
                        text: error["message"].as_str().unwrap_or("failed").to_owned(),
                    };
                }
                let result = &value["result"];
                ToolCall {
                    is_error: result["isError"].as_bool().unwrap_or(false),
                    structured: result["structuredContent"].clone(),
                    text: result["content"]
                        .as_array()
                        .and_then(|blocks| blocks.first())
                        .and_then(|block| block["text"].as_str())
                        .unwrap_or_default()
                        .to_owned(),
                }
            }
            Err(error) => ToolCall {
                is_error: true,
                structured: Value::Null,
                text: error,
            },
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
        let mut response = request
            .send(body.to_string())
            .map_err(|error| format!("POST {}: {error}", self.url))?;
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let mut headers = Vec::new();
        for name in response.headers().keys() {
            if let Some(value) = response.headers().get(name).and_then(|value| value.to_str().ok()) {
                headers.push((name.as_str().to_owned(), value.to_owned()));
            }
        }
        let status = response.status();
        let text = response.body_mut().read_to_string().map_err(|error| format!("body: {error}"))?;
        if !status.is_success() {
            return Err(format!("HTTP {status}: {text}"));
        }
        // A notification is answered with an empty body (202); anything else is the JSON-RPC message.
        if text.trim().is_empty() {
            return Ok((headers, Value::Null));
        }
        let value = if content_type.starts_with("text/event-stream") {
            parse_sse(&text)?
        } else {
            serde_json::from_str(&text).map_err(|error| format!("{} returned {error}: {text}", self.url))?
        };
        Ok((headers, value))
    }
}

/// The last `data:` line of an SSE response, which is the JSON-RPC message.
fn parse_sse(text: &str) -> Result<Value, String> {
    for line in text.lines().rev() {
        if let Some(data) = line.strip_prefix("data:") {
            return serde_json::from_str(data.trim()).map_err(|error| format!("sse data: {error}"));
        }
    }
    Err(format!("no data frame in: {text}"))
}
