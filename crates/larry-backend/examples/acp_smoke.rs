//! A live ACP smoke run through the backend: spawn `opencode acp` in a scratch subject directory,
//! send one prompt, and print the translated `(ty, data)` stream the app would apply.
//!
//! ```text
//! cargo run -p larry-backend --example acp_smoke -- [provider] [cwd] [model]
//! ```
//!
//! `model` is `provider:id[:variant]`, sent as `session/set_config_option` before the prompt runs,
//! which is how the app switches a session's model (`/api/model`'s rows carry the agent's opaque
//! value as `acpValue`; this resolves one back to it).
//!
//! This is a smoke run, not a test (AGENTS.md): it asserts nothing, it prints what the translator
//! made. The store is a [`SessionStore`] that keeps its lines in memory, because the point is the
//! event stream, not what survives a restart.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use larry_acp::ClientInfo;
use larry_backend::agent::{AcpAgent, Config};
use larry_backend::read::SessionStore;
use opencode_kit::client::{Backend, Incoming, Write};
use opencode_kit::prompt::Prompt;
use serde_json::Value;
use rune::Waker;

/// How long the whole run may take: a cold, plugin-heavy agent takes tens of seconds to answer.
const RUN_DEADLINE: Duration = Duration::from_secs(240);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).filter(|arg| !arg.starts_with("--")).collect();
    let provider = args.first().cloned().unwrap_or_else(|| "opencode".to_string());
    let model = args.get(2).cloned();
    let cwd = args.get(1).cloned().unwrap_or_else(|| {
        let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().and_then(std::path::Path::parent).map(std::path::Path::to_path_buf).unwrap_or_default();
        workspace.join("target").join("larry-backend").join("scratch").join("acp-smoke").display().to_string()
    });
    match run(&provider, &cwd, model.as_deref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("acp_smoke: {detail}");
            ExitCode::FAILURE
        }
    }
}

fn run(provider: &str, cwd: &str, model: Option<&str>) -> Result<(), String> {
    std::fs::create_dir_all(cwd).map_err(|error| format!("cannot create {cwd}: {error}"))?;
    let directory = std::path::Path::new(cwd)
        .canonicalize()
        .map_err(|error| format!("cannot resolve {cwd}: {error}"))?;

    println!("provider  {provider}");
    println!("directory {}", directory.display());

    let store = Arc::new(Memory::default());
    let agent = AcpAgent::open(Config {
        provider: provider.to_owned(),
        directory: directory.clone(),
        store: Arc::clone(&store) as Arc<dyn SessionStore>,
        mcp: None,
        client: ClientInfo::new("larry-learn", "0.1.0"),
    })
    .map_err(|error| format!("cannot open the agent: {error}"))?;
    println!("state     {:?}", agent.state().label());

    let wake: Waker = Arc::new(|| {});
    let inbox = agent.subscribe(wake);
    let writes = agent.writes();
    let session = format!("ses_smoke_{}", std::process::id());
    writes
        .send(Write::StartAs {
            session: session.clone(),
            directory: directory.display().to_string(),
            prompt: Prompt {
                id: Some("msg_smoke".to_owned()),
                text: "Reply with the single word: ok".to_owned(),
                model: model.map(model_ref),
                ..Prompt::default()
            },
        })
        .map_err(|error| format!("the write lane closed: {error}"))?;

    let deadline = Instant::now() + RUN_DEADLINE;
    let mut last_state = agent.state();
    while Instant::now() < deadline {
        let Ok(message) = inbox.recv_timeout(Duration::from_millis(500)) else {
            if is_terminal(&last_state) {
                break;
            }
            last_state = agent.state();
            continue;
        };
        match message {
            Incoming::Event { ty, data } => print_event(&ty, &data),
            Incoming::Status(note) => println!("status    {note}"),
            Incoming::Failed(error) => println!("failed    {error}"),
            Incoming::SendFailed { session, id, error } => println!("send-failed {session} {id}: {error}"),
            other => println!("incoming  {}", kind_of(&other)),
        }
        last_state = agent.state();
        if is_terminal(&last_state) {
            break;
        }
    }

    println!();
    println!("state     {:?}", agent.state().label());
    println!("stored    {} events", store.events.lock().map(|events| events.len()).unwrap_or(0));
    println!("reads:");
    for path in ["/api/session", "/api/agent", "/api/model", "/api/provider", "/api/command", "/api/info", "/api/vcs/status"] {
        match agent.read(path) {
            Ok(value) => println!("  {path:<18} {}", trim(&value, 160)),
            Err(error) => println!("  {path:<18} {error}"),
        }
    }
    agent.shutdown();
    Ok(())
}

/// `provider:id[:variant]` as the `ModelRef` a prompt carries.
fn model_ref(value: &str) -> opencode_kit::model::ModelRef {
    let mut parts = value.split(':');
    let provider = parts.next().unwrap_or_default();
    let id = parts.next().unwrap_or(provider);
    let variant = parts.next().unwrap_or_default();
    opencode_kit::model::ModelRef { id: id.to_owned(), provider: provider.to_owned(), variant: variant.to_owned() }
}

fn print_event(ty: &str, data: &Value) {
    let detail = match ty {
        "session.text.delta" | "session.reasoning.delta" => format!("{:?}", data["delta"].as_str().unwrap_or_default()),
        "session.tool.called" | "session.tool.input.started" => format!("{} {}", data["name"].as_str().unwrap_or_default(), trim(&data["input"], 120)),
        "session.tool.success" | "session.tool.failed" => format!("{} {}", data["id"].as_str().unwrap_or_default(), trim(data, 100)),
        "session.execution.started" | "session.execution.succeeded" | "session.execution.failed" | "session.execution.interrupted" => {
            format!("{} {}", data["sessionID"].as_str().unwrap_or_default(), data["reason"].as_str().unwrap_or_default())
        }
        _ => trim(data, 140),
    };
    println!("event     {ty:<28} {detail}");
}

fn is_terminal(state: &larry_backend::machine::State) -> bool {
    matches!(state, larry_backend::machine::State::Failed { .. } | larry_backend::machine::State::Closed)
}

fn kind_of(message: &Incoming) -> String {
    match message {
        Incoming::Sessions(_) => "sessions".to_owned(),
        Incoming::Info(_) => "info".to_owned(),
        Incoming::Active(_) => "active".to_owned(),
        Incoming::Projects(_) => "projects".to_owned(),
        _ => "other".to_owned(),
    }
}

fn trim(value: &Value, width: usize) -> String {
    let text = value.to_string();
    if text.chars().count() <= width {
        return text;
    }
    let cut: String = text.chars().take(width).collect();
    format!("{cut}…")
}

/// The store this run needs: every event kept in memory, so the run can print what was stored.
#[derive(Default)]
struct Memory {
    events: Mutex<Vec<(String, String, Value)>>,
}

impl SessionStore for Memory {
    fn list(&self) -> Vec<Value> {
        Vec::new()
    }

    fn get(&self, _id: &str) -> Option<Value> {
        None
    }

    fn messages(&self, _id: &str, _limit: Option<usize>, _cursor: Option<&str>, _newest_first: bool) -> Vec<Value> {
        Vec::new()
    }

    fn append(&self, session: &str, ty: &str, data: &Value) {
        if let Ok(mut events) = self.events.lock() {
            events.push((session.to_owned(), ty.to_owned(), data.clone()));
        }
    }
}
