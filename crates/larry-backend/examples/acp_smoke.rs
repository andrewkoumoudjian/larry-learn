//! A live ACP smoke run through the backend: spawn `opencode acp` in a scratch subject directory,
//! send one prompt, print the translated `(ty, data)` stream the app would apply, then reopen the
//! same session on a second connection (an app relaunch) and print which reopen path the agent
//! took.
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
//! made. Phase 1 runs against WP-C's on-disk [`Store`](larry_backend::store::Store), so the agent's
//! ACP session id is recorded for the reopen; the last phase uses an in-memory store, which has no
//! id to record and therefore takes the "seed a fresh session with the recap" path.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use larry_acp::ClientInfo;
use larry_acp::schema::{SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectOption};
use larry_backend::agent::{AcpAgent, Config, Reopen};
use larry_backend::machine::State;
use larry_backend::read::{SessionStore, View};
use larry_backend::store::{Header, Store};
use opencode_kit::client::{Backend, Incoming, Write};
use opencode_kit::prompt::Prompt;
use rune::Waker;
use serde_json::Value;

/// How long one phase may take: a cold, plugin-heavy agent takes tens of seconds to answer.
const RUN_DEADLINE: Duration = Duration::from_secs(240);

/// How long a reopened connection is watched for the replay it is asked to suppress.
const REPLAY_WINDOW: Duration = Duration::from_secs(3);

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
    let library = directory.clone();

    println!("provider  {provider}");
    println!("directory {}", directory.display());
    println!("library   {}", library.display());

    // Phase 1: a turn on a real store, so the agent's ACP session id is written down.
    let store = Arc::new(Store::open(&library));
    let session = store.create(
        &directory,
        Header {
            session_id: String::new(),
            cwd: directory.display().to_string(),
            agent: "learn".to_owned(),
            model: model.unwrap_or_default().to_owned(),
            provider: provider.to_owned(),
            created: 0,
            title: "acp smoke".to_owned(),
            acp_session_id: None,
            parent: None,
            subject: None,
            mode: Some("learn".to_owned()),
        },
    );
    println!("session   {session}");

    let agent = open(provider, &directory, Arc::clone(&store) as Arc<dyn SessionStore>)?;
    println!("state     {:?}", agent.state().label());
    let inbox = agent.subscribe(wake());
    let writes = agent.writes();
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
    let events = listen(&agent, &inbox, RUN_DEADLINE, true);
    println!("events    {events}");
    println!("state     {:?}", agent.state().label());
    println!("acp id    {:?}", store.acp_session(&session));

    // The reads this connection answers: the pickers learn the agent's own modes, models and
    // commands from the session it opened, so they are asked while that session is open.
    println!();
    println!("reads:");
    for path in [BOOT_LIST, "/api/agent", "/api/model", "/api/provider", "/api/command", "/api/info", "/api/vcs/status"] {
        match agent.read(path) {
            Ok(value) => println!("  {path:<18} {}", trim(&value, 200)),
            Err(error) => println!("  {path:<18} {error}"),
        }
    }
    if let Ok(value) = agent.read("/api/agent") {
        let ids: Vec<&str> = value["data"].as_array().into_iter().flatten().filter_map(|row| row["id"].as_str()).collect();
        println!("  agent ids {}", ids.join(", "));
    }

    // The provider's own mode is never shown, only kept on a value that can run tools (§7).
    println!();
    println!("provider mode (the decision a session open makes, on opencode's shape)");
    for current in ["plan", "build"] {
        let view = View::new("opencode", "");
        view.set_config_options(&[mode_option(current)]);
        println!("  {current:<5} → open forces {:?}", view.tool_mode());
    }

    println!();
    println!("store     after one turn");
    show(&store, &session);
    agent.shutdown();

    // Phase 2: a relaunch. The store remembers the agent's session, so the agent replays it.
    println!();
    println!("reopen    a fresh connection, same store");
    let second = open(provider, &directory, Arc::clone(&store) as Arc<dyn SessionStore>)?;
    let inbox = second.subscribe(wake());
    let path = second.reopen(&session).map_err(|error| format!("reopen failed: {error}"))?;
    println!("path      {path:?}");
    let replayed = listen(&second, &inbox, REPLAY_WINDOW, false);
    println!("replay    {replayed} events shown (the store already has them)");
    println!("state     {:?}", second.state().label());
    println!();
    println!("store     after the reopened session replayed");
    show(&store, &session);
    second.shutdown();

    // Phase 3: no store of the agent's id, so the session is seeded from the recap instead.
    println!();
    println!("reopen    an in-memory store, which knows no ACP session");
    let memory = Arc::new(Memory::default());
    let third = open(provider, &directory, Arc::clone(&memory) as Arc<dyn SessionStore>)?;
    let path = third.reopen(&session).map_err(|error| format!("reopen failed: {error}"))?;
    println!("path      {path:?}");
    println!("state     {:?}", third.state().label());
    println!("seeded    {}", matches!(path, Reopen::Seeded));
    third.shutdown();

    Ok(())
}

fn open(provider: &str, directory: &std::path::Path, store: Arc<dyn SessionStore>) -> Result<AcpAgent, String> {
    AcpAgent::open(Config {
        provider: provider.to_owned(),
        directory: directory.to_path_buf(),
        store,
        mcp: None,
        mcp_descriptor: None,
        mcp_stdio_descriptor: None,
        command: None,
        client: ClientInfo::new("larry-learn", "0.1.0"),
    })
    .map_err(|error| format!("cannot open the agent: {error}"))
}

fn wake() -> Waker {
    Arc::new(|| {})
}

/// Prints what the agent says, and returns how many `Incoming::Event`s it made.
///
/// `until_idle` runs the phase to the end of its turn (a prompt was sent); otherwise it watches
/// for `window` and stops.
fn listen(agent: &AcpAgent, inbox: &std::sync::mpsc::Receiver<Incoming>, window: Duration, until_idle: bool) -> usize {
    let deadline = Instant::now() + window;
    let mut events = 0;
    let mut turn = false;
    while Instant::now() < deadline {
        if let Ok(message) = inbox.recv_timeout(Duration::from_millis(500)) {
            match message {
                Incoming::Event { ty, data } => {
                    events += 1;
                    print_event(&ty, &data);
                }
                Incoming::Status(note) => println!("status    {note}"),
                Incoming::Failed(error) => println!("failed    {error}"),
                Incoming::SendFailed { session, id, error } => println!("send-failed {session} {id}: {error}"),
                other => println!("incoming  {}", kind_of(&other)),
            }
        }
        let state = agent.state();
        if matches!(state, State::Prompting { .. }) {
            turn = true;
        }
        if is_terminal(&state) || (until_idle && turn && matches!(state, State::Ready { .. })) {
            break;
        }
    }
    events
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

/// opencode's `mode` config option as it sends it: a `mode`-category select of build/plan.
fn mode_option(current: &str) -> SessionConfigOption {
    SessionConfigOption::select(
        "mode",
        "Mode",
        current.to_owned(),
        vec![
            SessionConfigSelectOption::new("build", "Build"),
            SessionConfigSelectOption::new("plan", "Plan"),
        ],
    )
    .category(SessionConfigOptionCategory::Mode)
}

/// The app's boot read: top-level, live sessions, newest first.
const BOOT_LIST: &str = "/api/session?parentID=null&archived=false&order=desc&limit=500";

/// What the store answers for one session: the top-level list the sidebar shows, the messages the
/// timeline folds, and how many event lines the file holds (the duplicate check after a replay).
fn show(store: &Store, session: &str) {
    let list = store.list_query("parentID=null&archived=false&order=desc&limit=500");
    let rows = list["data"].as_array().cloned().unwrap_or_default();
    let ids: Vec<String> = rows.iter().map(|row| row["id"].as_str().unwrap_or_default().to_owned()).collect();
    println!("  list      {} top-level: {}", rows.len(), ids.join(", "));
    let page = store.page_query(session, "limit=50&order=asc");
    let messages = page["data"].as_array().cloned().unwrap_or_default();
    println!("  messages  {}", messages.len());
    for message in &messages {
        println!("            {}", one_line(message));
    }
    // The file itself: a replay that appended again would show more event lines the second time.
    let lines = store
        .get(session)
        .and_then(|row| row["path"].as_str().map(str::to_owned))
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    let mut events = 0;
    let mut metadata = 0;
    for line in lines.lines().filter(|line| !line.trim().is_empty()) {
        match serde_json::from_str::<Value>(line) {
            Ok(value) if value["type"] == "event" => events += 1,
            _ => metadata += 1,
        }
    }
    println!("  file      {events} event lines, {metadata} header/metadata lines");
}

/// One folded message on one line: its kind and its text.
fn one_line(message: &Value) -> String {
    let kind = message["type"].as_str().unwrap_or("?");
    let texts: Vec<&str> = message["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part["text"].as_str())
        .collect();
    format!("{kind:<10} {}", texts.join(" ").replace('\n', " "))
}

fn is_terminal(state: &State) -> bool {
    matches!(state, State::Failed { .. } | State::Closed)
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

/// The store the seeded phase needs: every event kept in memory, no ACP id to reopen.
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
