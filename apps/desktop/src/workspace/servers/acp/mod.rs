//! Larry's backend: one ACP agent per subject, as the app's own server and as listed servers
//! (`docs/larry/BACKEND_SEAM.md` §3.2, `docs/larry/INTEGRATION.md` "Seam and backend").
//!
//! A subject is one library folder (`<library root>/<slug>`, `docs/larry/PLAN.md` §3); it is the
//! `cwd` of the agent's `session/new`, so it is the natural identity of an agent connection. The
//! first subject is the window's own server (`"sidecar"`), and every other one joins the registry
//! as a listed server, with its own [`ServerKey`] (the backend's own `acp:<provider>:<slug>`).
//!
//! Three things the provider decides, from one small file (`<config>/larry-agents.json`):
//!
//! - **the command**: `opencode acp`, `vibe-acp`, `gemini --acp`, … Larry is an ACP *client*, and
//!   OpenCode is one provider among several (`PLAN.md` §1). A provider whose binary is missing is
//!   not offered; `opencode` is the default when it is on `PATH`.
//! - **the MCP transport**: agents that take MCP over HTTP get the app's loopback server
//!   (`LarryMcp::acp_server_descriptor`), and stdio-only ones — Mistral Vibe is (§7) — get the
//!   `--larry-mcp-stdio` child (`LarryMcp::acp_stdio_descriptor`), which this binary serves
//!   itself ([`serve_mcp_stdio_if_asked`]).
//! - **the store**: each subject's own `<subject>/sessions/*.jsonl`, which is also what
//!   `/api/session` is answered from (`larry_backend::store`).
//!
//! A mode is Larry's, never the provider's: [`preamble`] composes the text the first prompt of a
//! session carries (`larry_pedagogy::session_preamble`), and nothing here calls `session/set_mode`.

mod agent;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use larry_backend::agent::Config as AgentConfig;
use larry_backend::read::SessionStore;
use larry_backend::store::Store;
use larry_mcp::{LarryMcp, SessionScope, env};
use larry_pedagogy::{ActiveObjective, Mode, SessionContext};
use opencode_kit::client::Server;
use opencode_kit::servers::ServerKey;
use opencode_servers::ServerConn;
use serde_json::Value;

/// One subject: a library folder with a `subject.json`, which is one agent connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub slug: String,
    pub title: String,
    pub dir: PathBuf,
}

/// How an agent takes the `larry` MCP server (`docs/larry/BACKEND_SEAM.md` §7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mcp {
    /// `LarryMcp::acp_server_descriptor`: the app's loopback Streamable HTTP server.
    Http,
    /// `LarryMcp::acp_stdio_descriptor`: this binary, started with `--larry-mcp-stdio`.
    Stdio,
}

/// One ACP agent provider: what starts it and how it takes MCP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provider {
    pub id: String,
    pub command: Vec<String>,
    pub mcp: Mcp,
}

/// Everything this run's agents need: the provider, each subject's server, and the MCP server.
struct Registry {
    /// Subject 0 is the window's own server; the rest are listed beside it. The token is the
    /// subject's MCP session, which [`bind_session`] points at the session it is running.
    servers: Vec<(Subject, Server, String)>,
    /// The app's MCP server, while any subject has one.
    mcp: Option<Arc<LarryMcp>>,
}

thread_local! {
    /// Built once, on the first ask: starting agents is not something a fixture run does.
    static REGISTRY: RefCell<Option<Registry>> = const { RefCell::new(None) };
}

/// The app's own server under Larry: the first subject's agent, when this run has one.
pub fn own() -> Option<Server> {
    with(|registry| registry.servers.first().map(|(_, server, _)| server.clone())).flatten()
}

/// Every other subject's agent, as a listed server beside the app's own.
pub fn listed() -> Vec<(ServerKey, ServerConn, String, Server)> {
    with(|registry| {
        registry
            .servers
            .iter()
            .skip(1)
            .map(|(subject, server, _)| (ServerKey::new(&server.base), conn(subject, server), subject.title.clone(), server.clone()))
            .collect()
    })
    .unwrap_or_default()
}

/// The preamble a session in `directory` sends with its first prompt: the doctrine, the mode and
/// the session's context, never a provider mode (`SOCRATIC.md`, `PLAN.md` §1).
pub fn preamble(mode: &str, directory: &str) -> Option<String> {
    let mode = Mode::from_id(mode).unwrap_or(Mode::Learn);
    let root = library_root()?;
    let subject = subjects(&root).into_iter().find(|subject| same_dir(&subject.dir, directory))?;
    let objective = objective(&subject);
    let context = SessionContext {
        subject_title: subject.title.clone(),
        subject_slug: subject.slug.clone(),
        subject_dir: subject.dir.display().to_string(),
        library_root: root.display().to_string(),
        objective_title: objective.title.clone(),
        objective_slug: objective.slug.clone(),
        target_level: objective.target_level,
    };
    Some(larry_pedagogy::session_preamble(mode, &context))
}

/// `write` with Larry's session preamble in front of a new session's first prompt: a mode is the
/// instruction the first prompt carries, never a provider `set_mode` (`docs/larry/PLAN.md` §1,
/// `BACKEND_SEAM.md` §7). The picker's row for a Larry mode *is* the mode's id, so the agent a
/// prompt names is the mode its preamble is composed from.
pub fn framed(write: opencode_kit::client::Write) -> opencode_kit::client::Write {
    use opencode_kit::client::Write;
    match write {
        Write::Start { directory, mut prompt } => {
            let text = framed_text(&directory, prompt.agent.as_deref(), &prompt.text);
            prompt.text = text;
            Write::Start { directory, prompt }
        }
        Write::StartAs { session, directory, mut prompt } => {
            let text = framed_text(&directory, prompt.agent.as_deref(), &prompt.text);
            prompt.text = text;
            Write::StartAs { session, directory, prompt }
        }
        Write::Create { directory, text } => {
            let text = framed_text(&directory, None, &text);
            Write::Create { directory, text }
        }
        other => other,
    }
}

/// `text` under the preamble of `mode` in `directory`; a run without a library sends it as it is.
fn framed_text(directory: &str, mode: Option<&str>, text: &str) -> String {
    match preamble(mode.unwrap_or("learn"), directory) {
        Some(preamble) => {
            eprintln!("larry: the first prompt carries the {} preamble ({} bytes) in {directory}", mode.unwrap_or("learn"), preamble.len());
            format!("{preamble}\n\n{text}")
        }
        None => text.to_owned(),
    }
}

/// `--larry-mcp-stdio`: this process is the `larry` MCP server a stdio-only agent was given, and
/// nothing else — no window, no GPU (`serve_stdio` blocks until the agent closes the stream).
///
/// True when that is what this launch asked for. `main` calls it before anything starts, as the
/// descriptor's command line can only reach the app this way.
pub fn serve_mcp_stdio_if_asked() -> bool {
    if !std::env::args().any(|arg| arg == "--larry-mcp-stdio") {
        return false;
    }
    let tag = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let Some(subject) = tag(env::SUBJECT_DIR) else {
        eprintln!("larry: --larry-mcp-stdio needs {SUBJECT}", SUBJECT = env::SUBJECT_DIR);
        std::process::exit(2);
    };
    let subject = PathBuf::from(subject);
    let root = tag(env::LIBRARY_ROOT).map(PathBuf::from).or_else(library_root).unwrap_or_else(|| subject.clone());
    let mut scope = SessionScope::new(subject, tag(env::SESSION).map(|value| value.to_string_lossy().into_owned()).unwrap_or_default());
    if let Some(objective) = tag(env::OBJECTIVE) {
        scope = scope.with_objective(objective.to_string_lossy().into_owned());
    }
    let mut config = larry_mcp::Config::new(root, scope);
    config.token = tag(env::SESSION_TOKEN).map(|value| value.to_string_lossy().into_owned());
    let bridge = tag(env::BRIDGE).map(|value| value.to_string_lossy().into_owned());
    let served = match LarryMcp::stdio(config, bridge) {
        Ok(mcp) => mcp.serve_stdio(),
        Err(error) => Err(error),
    };
    match served {
        Ok(()) => std::process::exit(0),
        Err(error) => {
            eprintln!("larry: the stdio MCP server stopped: {error}");
            std::process::exit(1);
        }
    }
}

/// The library root: a user data folder, as every other folder this app writes is
/// (`crate::dirs`), moved whole by `RUNE_DIRS_ROOT` and overridable by `LARRY_LIBRARY_ROOT`.
pub fn library_root() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("LARRY_LIBRARY_ROOT").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(root));
    }
    crate::dirs::data().map(|data| data.join("library"))
}

fn with<R>(body: impl FnOnce(&Registry) -> R) -> Option<R> {
    REGISTRY.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = build();
        }
        slot.as_ref().map(body)
    })
}

/// The app's `larry` MCP server, while an agent is running: what the question dock polls for
/// `learn_ask`'s pending questions and answers them through (`LarryMcp::pending_questions`,
/// `answer_question`, `cancel_question`). `None` in a fixture, a story or a run with no library,
/// where no agent started and no question can be posed.
pub fn mcp() -> Option<Arc<LarryMcp>> {
    with(|registry| registry.mcp.clone()).flatten()
}

/// This run may start agents at all: a fixture, a story or a demo draws from its own data, and
/// starting `opencode acp` there would be a process nobody asked for.
fn live() -> bool {
    crate::arg("--fixture").is_none()
        && crate::arg("--playground").is_none()
        && !crate::stories::demo::requested()
        && (crate::flag("--live") || !crate::headless())
}

fn build() -> Option<Registry> {
    if !live() {
        return None;
    }
    let root = library_root()?;
    let provider = provider()?;
    let all = subjects(&root);
    let first = all.first()?;
    let mcp = mcp_server(&root, first);
    let servers = all
        .iter()
        .map(|subject| {
            // The subject's MCP `mcpServers` entry and the token it registers: `bind_session`
            // points that token at the session the agent opens.
            let (descriptor, token) = match &mcp {
                Some(mcp) => {
                    let (entry, token) = descriptor(mcp, subject, &provider);
                    (Some(entry), token)
                }
                None => (None, String::new()),
            };
            let config = AgentConfig {
                provider: provider.id.clone(),
                directory: subject.dir.clone(),
                store: Arc::new(Store::open(subject.dir.clone())) as Arc<dyn SessionStore>,
                mcp: None,
                mcp_descriptor: descriptor,
                command: Some(provider.command.clone()),
                client: larry_backend::agent::ClientInfo::new("larry-learn", env!("CARGO_PKG_VERSION")).title("Larry Learn"),
            };
            let base = format!("acp:{}:{}", provider.id, subject.slug);
            let backend = Arc::new(agent::Lazy::new(config));
            backend.prewarm();
            let server: Arc<dyn opencode_kit::client::Backend> = backend;
            (subject.clone(), Server::with_backend(&base, server), token)
        })
        .collect::<Vec<_>>();
    (!servers.is_empty()).then_some(Registry { servers, mcp })
}

/// The provider this run uses: the config's default when it is installed, else `opencode` when it
/// is on `PATH`, else the first provider that is.
fn provider() -> Option<Provider> {
    let providers = providers_config();
    let wanted = providers.default.clone();
    if let Some(found) = providers.list.iter().find(|p| p.id == wanted && installed(p)) {
        return Some(found.clone());
    }
    providers.list.iter().find(|p| p.id == "opencode" && installed(p)).or_else(|| providers.list.iter().find(|p| installed(p))).cloned()
}

/// The table a run starts with, and the app's own file over it.
fn providers_config() -> Providers {
    let mut providers = Providers::defaults();
    let Some(dir) = crate::dirs::config() else { return providers };
    let Ok(text) = std::fs::read_to_string(dir.join("larry-agents.json")) else { return providers };
    match providers.merge(&text) {
        Ok(()) => {}
        Err(error) => eprintln!("larry: {} is not an agent config: {error}", dir.join("larry-agents.json").display()),
    }
    providers
}

/// The agent list a run reads (`<config>/larry-agents.json`).
struct Providers {
    default: String,
    list: Vec<Provider>,
}

impl Providers {
    fn defaults() -> Providers {
        Providers {
            default: "opencode".to_owned(),
            list: vec![
                Provider { id: "opencode".to_owned(), command: vec!["opencode".to_owned(), "acp".to_owned()], mcp: Mcp::Http },
                Provider { id: "vibe".to_owned(), command: vec!["vibe-acp".to_owned()], mcp: Mcp::Stdio },
                Provider { id: "gemini".to_owned(), command: vec!["gemini".to_owned(), "--acp".to_owned()], mcp: Mcp::Http },
            ],
        }
    }

    /// Reads `{ "default": "opencode", "providers": [{ "id", "command": ["…"], "mcp" }] }` over the
    /// table above: a provider the file names keeps its place and takes the file's command.
    fn merge(&mut self, text: &str) -> Result<(), String> {
        let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if let Some(default) = value["default"].as_str().filter(|id| !id.is_empty()) {
            self.default = default.to_owned();
        }
        for row in value["providers"].as_array().into_iter().flatten() {
            let Some(id) = row["id"].as_str().filter(|id| !id.is_empty()) else { continue };
            let command: Vec<String> = row["command"].as_array().into_iter().flatten().filter_map(|part| part.as_str().map(str::to_owned)).collect();
            let mcp = match row["mcp"].as_str() {
                Some("stdio") => Mcp::Stdio,
                Some("http") => Mcp::Http,
                _ => Mcp::Http,
            };
            match self.list.iter_mut().find(|known| known.id == id) {
                Some(known) => {
                    if !command.is_empty() {
                        known.command = command;
                    }
                    known.mcp = mcp;
                }
                None if !command.is_empty() => self.list.push(Provider { id: id.to_owned(), command, mcp }),
                None => {}
            }
        }
        Ok(())
    }
}

/// Whether the provider's binary is here: an explicit path as it stands, else a `PATH` lookup.
fn installed(provider: &Provider) -> bool {
    let Some(bin) = provider.command.first() else { return false };
    let explicit = Path::new(bin);
    if explicit.components().count() > 1 {
        return explicit.is_file();
    }
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(bin).is_file()))
}

/// One `Listed`'s connection: an identity for the registry, never a URL it will call.
fn conn(subject: &Subject, server: &Server) -> ServerConn {
    ServerConn::Http {
        http: opencode_kit::servers::HttpBase::new(server.base.as_str()),
        auth_token: None,
        display_name: Some(subject.title.clone()),
        label: Some(subject.slug.clone()),
    }
}

/// The app's MCP server, when a subject has one: the loopback server every subject's `session/new`
/// describes through [`descriptor`].
fn mcp_server(root: &Path, first: &Subject) -> Option<Arc<LarryMcp>> {
    let scope = SessionScope::new(first.dir.clone(), String::new());
    match LarryMcp::start(larry_mcp::Config::new(root, scope)) {
        Ok(mcp) => Some(Arc::new(mcp)),
        Err(error) => {
            eprintln!("larry: the MCP server did not start, so agents get no learn_* tools ({error})");
            None
        }
    }
}

/// One subject's `session/new` `mcpServers` entry, over the transport its provider takes, and the
/// token that session's tools will carry.
///
/// The descriptor is made before the agent names its session, so the token's scope starts with no
/// session id: [`bind_session`] points it at the real one before a tool can run.
fn descriptor(mcp: &LarryMcp, subject: &Subject, provider: &Provider) -> (Value, String) {
    let handle = mcp.session(SessionScope::new(subject.dir.clone(), String::new()));
    let token = handle.token().to_owned();
    let entry = match provider.mcp {
        Mcp::Http => handle.acp_server_descriptor(),
        Mcp::Stdio => {
            let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("opencode-desktop"));
            handle.acp_stdio_descriptor(&exe, &["--larry-mcp-stdio".to_owned()])
        }
    };
    (entry, token)
}

/// Points `directory`'s MCP session at `session`, the real one: evidence records this id
/// (`docs/larry/PLAN.md` §3.1), and the descriptor could not carry it — the agent names its session
/// only at `session/new`, after the descriptor is made. False when no agent is running there.
pub fn bind_session(directory: &str, session: &str) -> bool {
    if session.is_empty() {
        return false;
    }
    with(|registry| {
        let found = registry.servers.iter().find(|(subject, ..)| same_dir(&subject.dir, directory));
        let Some((_, _, token)) = found else {
            return false;
        };
        registry.mcp.as_ref().is_some_and(|mcp| mcp.bind_session(token, session))
    })
    .unwrap_or(false)
}

/// `agent` as Larry offers it: one of the seven modes (its canonical id), else `learn`. A
/// provider's own agent — `build`, `plan`, a pick saved by the opencode path, or a fixture's — is
/// never a mode: the picker's rows, the chip and the prompt all name a mode
/// (`docs/larry/PLAN.md` §1, `BACKEND_SEAM.md` §7).
pub fn mode_agent(agent: &str) -> String {
    Mode::from_id(agent).unwrap_or(Mode::Learn).id().to_owned()
}

/// [`bind_session`] for a write the window is about to send: a new session names it in the write,
/// and a prompt on an open one names it alone (its directory comes from the session's row).
pub fn note_session(app: &crate::App, write: &opencode_kit::client::Write) {
    use opencode_kit::client::Write;
    match write {
        Write::StartAs { session, directory, .. } => {
            let _ = bind_session(directory, session);
        }
        Write::Send { session, .. } | Write::Prompt { session, .. } => {
            let directory = app.session(session).map(|info| info.directory.clone()).unwrap_or_default();
            let _ = bind_session(&directory, session);
        }
        _ => {}
    }
}

/// Every subject under the library root: a folder with a `subject.json`, by slug, then the
/// `library.json` order when the root names one.
fn subjects(root: &Path) -> Vec<Subject> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else { return out };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(text) = std::fs::read_to_string(dir.join("subject.json")) else { continue };
        let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
        let slug = value["slug"]
            .as_str()
            .filter(|slug| !slug.is_empty())
            .map(str::to_owned)
            .or_else(|| dir.file_name().and_then(|name| name.to_str()).map(str::to_owned))
            .unwrap_or_default();
        if slug.is_empty() {
            continue;
        }
        let title = value["title"].as_str().filter(|title| !title.is_empty()).map(str::to_owned).unwrap_or_else(|| slug.clone());
        out.push(Subject { slug, title, dir });
    }
    let order: Vec<String> = std::fs::read_to_string(root.join("library.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value["subjects"].as_array().cloned())
        .map(|rows| rows.iter().filter_map(|row| row.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    out.sort_by_key(|subject| (order.iter().position(|slug| *slug == subject.slug).unwrap_or(usize::MAX), subject.slug.clone()));
    out
}

/// The subject's active objective, as the preamble's header names it (`PLAN.md` §3).
fn objective(subject: &Subject) -> ActiveObjective {
    let file = subject.dir.join("subject.json");
    let named = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value["active_objective"].as_str().map(str::to_owned))
        .filter(|slug| !slug.is_empty());
    let Some(slug) = named else { return ActiveObjective::default() };
    let info = std::fs::read_to_string(subject.dir.join("objectives").join(&slug).join("objective.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null);
    ActiveObjective {
        title: info["title"].as_str().filter(|title| !title.is_empty()).map(str::to_owned).unwrap_or_else(|| slug.clone()),
        slug,
        target_level: u8::try_from(info["target_level"].as_u64().unwrap_or(0)).unwrap_or(0).min(5),
    }
}

fn same_dir(a: &Path, b: &str) -> bool {
    let b = Path::new(b.trim_end_matches('/'));
    a == b || a.canonicalize().ok().is_some_and(|a| b.canonicalize().is_ok_and(|b| a == b))
}
