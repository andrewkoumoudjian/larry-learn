//! Which agent each subject runs, and the server that connects to it.
//!
//! The registry is built on first use and kept in step with the library: a subject created while
//! the app runs gets its server at once ([`refresh`], which the library calls), and a subject whose
//! tutor agent the person changes ([`set_agent`]) gets a new one. Each change bumps the servers'
//! version, so the runtime lists the new set on its next frame (`servers::runtime::sync`).
//!
//! The app's own server is Larry's home: an agent connection at the library root that nothing
//! starts until a prompt is sent there. It is never the local OpenCode service, whose projects are
//! the person's code, not their courses.
//!
//! The agents are `larry_acp::providers::KNOWN` (the same list T3 Code offers: Claude Code, Codex,
//! OpenCode, Gemini, Antigravity, Mistral Vibe, Goose), found on the person's own terminal `PATH`
//! (`larry_acp::shell_path`), plus whatever `<config>/larry-agents.json` adds or overrides.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use larry_acp::providers::{self, KNOWN};
use larry_backend::agent::{AcpAgent, ClientInfo, Config as AgentConfig};
use larry_backend::read::SessionStore;
use larry_backend::store::Store;
use larry_mcp::{LarryMcp, SessionScope};
use opencode_kit::client::Server;
use opencode_kit::servers::ServerKey;
use opencode_servers::ServerConn;
use serde_json::Value;

use super::{Subject, library_root, live, subjects};

/// How an agent takes the `larry` MCP server (`docs/larry/BACKEND_SEAM.md` §7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mcp {
    /// `LarryMcp::acp_server_descriptor`: the app's loopback Streamable HTTP server.
    Http,
    /// `LarryMcp::acp_stdio_descriptor`: this binary, started with `--larry-mcp-stdio`. Every ACP
    /// agent takes stdio, so an agent not known to take HTTP gets this.
    Stdio,
}

/// One agent a subject can run, as the picker shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    /// On this machine (its CLI, and what speaks ACP for it).
    pub installed: bool,
    /// What to run to install it, for a row that is not.
    pub install: String,
    /// What to run to sign it in.
    pub sign_in: String,
    /// A hand-written command line from `larry-agents.json`, else the registry's launch.
    command: Option<Vec<String>>,
    mcp: Mcp,
}

/// One subject's connection.
struct Entry {
    subject: Subject,
    agent: String,
    server: Server,
    backend: Arc<AcpAgent>,
    /// The subject's MCP session, which [`bind_session`] points at the session it is running.
    token: String,
}

struct Registry {
    home: Server,
    entries: Vec<Entry>,
    agents: Vec<Agent>,
    default: String,
    mcp: Option<Arc<LarryMcp>>,
}

thread_local! {
    /// Built once, on the first ask: starting agents is not something a fixture run does.
    static REGISTRY: RefCell<Option<Registry>> = const { RefCell::new(None) };
}

fn with<R>(body: impl FnOnce(&mut Registry) -> R) -> Option<R> {
    REGISTRY.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = build();
        }
        slot.as_mut().map(body)
    })
}

/// The app's own server under Larry: the home connection at the library root.
pub fn own() -> Option<Server> {
    with(|registry| registry.home.clone())
}

/// Every subject's agent, as a listed server beside the app's own.
pub fn listed() -> Vec<(ServerKey, ServerConn, String, Server)> {
    with(|registry| {
        registry.entries.iter().map(|entry| (ServerKey::new(&entry.server.base), conn(&entry.subject, &entry.server), entry.subject.title.clone(), entry.server.clone())).collect()
    })
    .unwrap_or_default()
}

/// The key of `slug`'s server, when the registry has it.
pub fn server_of(slug: &str) -> Option<ServerKey> {
    with(|registry| registry.entries.iter().find(|entry| entry.subject.slug == slug).map(|entry| ServerKey::new(&entry.server.base))).flatten()
}

/// The app's MCP server, while the library has one: what the question dock polls for
/// `learn_ask`'s pending questions. `None` in a fixture, a story or a run with no library.
pub fn mcp() -> Option<Arc<LarryMcp>> {
    with(|registry| registry.mcp.clone()).flatten()
}

/// Every agent Larry can run, installed ones first, in the registry's order.
pub fn agents() -> Vec<Agent> {
    with(|registry| {
        let mut agents = registry.agents.clone();
        agents.sort_by_key(|agent| !agent.installed);
        agents
    })
    .unwrap_or_default()
}

/// The agent `slug` runs: its own choice, else the default.
pub fn agent_of(slug: &str) -> Option<Agent> {
    with(|registry| {
        let id = registry.entries.iter().find(|entry| entry.subject.slug == slug).map_or_else(|| registry.default.clone(), |entry| entry.agent.clone());
        registry.agents.iter().find(|agent| agent.id == id).cloned()
    })
    .flatten()
}

/// Starts `slug`'s agent now, so the first prompt of a session finds it ready.
pub fn warm(slug: &str) {
    with(|registry| {
        if let Some(entry) = registry.entries.iter().find(|entry| entry.subject.slug == slug) {
            entry.backend.warm();
        }
    });
}

/// Saves `agent` as the tutor `subject_dir` runs (its `subject.json`), and gives the subject a
/// connection to it. Sessions already written stay in the subject's store and open with the new
/// agent (seeded with their recap).
pub fn set_agent(subject_dir: &Path, agent: &str) -> Result<(), String> {
    write_field(subject_dir, "agent", agent)?;
    refresh();
    Ok(())
}

/// Records the learner's course folder in the subject's `subject.json` (`"materials"`): the
/// folder the tutor's first session goes through for sources (`larry_pedagogy::sources_setup`).
pub fn set_materials(subject_dir: &Path, folder: &Path) -> Result<(), String> {
    write_field(subject_dir, "materials", &folder.display().to_string())
}

/// One string field of `subject.json`, the rest of the file as it was, written atomically.
fn write_field(subject_dir: &Path, key: &str, text: &str) -> Result<(), String> {
    let file = subject_dir.join("subject.json");
    let body = std::fs::read_to_string(&file).map_err(|error| error.to_string())?;
    let mut value: Value = serde_json::from_str(&body).map_err(|error| error.to_string())?;
    value[key] = Value::String(text.to_owned());
    let pretty = serde_json::to_string_pretty(&value).map_err(|error| error.to_string())?;
    larry_core::paths::write_atomic_str(&file, &(pretty + "\n")).map_err(|error| error.to_string())
}

/// Brings the registry in step with the library: a connection for each subject that has none (a
/// subject just created), a new one for a subject whose agent changed, none for one archived.
pub fn refresh() {
    let changed = REGISTRY.with_borrow_mut(|slot| {
        let Some(registry) = slot.as_mut() else {
            *slot = build();
            return slot.is_some();
        };
        let Some(root) = library_root() else { return false };
        let now = subjects(&root);
        let before: Vec<(String, String)> = registry.entries.iter().map(|entry| (entry.subject.slug.clone(), entry.agent.clone())).collect();
        let mut kept = Vec::new();
        for subject in now {
            let agent = chosen(&subject, registry);
            let at = registry.entries.iter().position(|entry| entry.subject.dir == subject.dir && entry.agent == agent);
            match at {
                Some(at) => {
                    let mut entry = registry.entries.remove(at);
                    entry.subject = subject;
                    kept.push(entry);
                }
                None => kept.push(entry(registry, subject, &agent)),
            }
        }
        for gone in registry.entries.drain(..) {
            let backend = gone.backend;
            if let Err(err) = std::thread::Builder::new().name("acp-shutdown".to_owned()).spawn(move || backend.shutdown()) {
                eprintln!("larry: spawn acp-shutdown failed: {err}");
            }
        }
        registry.entries = kept;
        let after: Vec<(String, String)> = registry.entries.iter().map(|entry| (entry.subject.slug.clone(), entry.agent.clone())).collect();
        before != after
    });
    if changed {
        super::super::changed();
    }
}

/// Points `directory`'s MCP session at `session`, the real one: evidence records this id
/// (`docs/larry/PLAN.md` §3.1), and the descriptor could not carry it. False when no subject's
/// agent runs there.
pub fn bind_session(directory: &str, session: &str) -> bool {
    if session.is_empty() {
        return false;
    }
    with(|registry| {
        let Some(entry) = registry.entries.iter().find(|entry| super::same_dir(&entry.subject.dir, directory)) else {
            return false;
        };
        registry.mcp.as_ref().is_some_and(|mcp| mcp.bind_session(&entry.token, session))
    })
    .unwrap_or(false)
}

fn build() -> Option<Registry> {
    if !live() {
        return None;
    }
    let root = library_root()?;
    std::fs::create_dir_all(&root).ok()?;
    let (agents, default) = table();
    let mcp = match LarryMcp::start(larry_mcp::Config::new(&root, SessionScope::new(root.clone(), String::new()))) {
        Ok(mcp) => Some(Arc::new(mcp)),
        Err(error) => {
            eprintln!("larry: the MCP server did not start, so agents get no learn_* tools ({error})");
            None
        }
    };
    let mut registry = Registry { home: Server::with_backend("acp-home", Arc::new(home_backend(&root, &agents, &default))), entries: Vec::new(), agents, default, mcp };
    for subject in subjects(&root) {
        let agent = chosen(&subject, &registry);
        let entry = entry(&registry, subject, &agent);
        registry.entries.push(entry);
    }
    Some(registry)
}

/// The home connection: the library root, the default agent, no `larry` tools (no subject).
fn home_backend(root: &Path, agents: &[Agent], default: &str) -> AcpAgent {
    let agent = agents.iter().find(|agent| agent.id == default);
    let config = AgentConfig {
        provider: default.to_owned(),
        directory: root.to_path_buf(),
        store: Arc::new(Store::open(root.to_path_buf())) as Arc<dyn SessionStore>,
        mcp: None,
        mcp_descriptor: None,
        mcp_stdio_descriptor: None,
        command: agent.and_then(|agent| agent.command.clone()),
        client: client_info(),
    };
    open(config)
}

fn entry(registry: &Registry, subject: Subject, agent_id: &str) -> Entry {
    let agent = registry.agents.iter().find(|agent| agent.id == agent_id);
    let mcp_kind = agent.map_or(Mcp::Stdio, |agent| agent.mcp);
    let (http_descriptor, stdio_descriptor, token) = match &registry.mcp {
        Some(mcp) => descriptors(mcp, &subject, mcp_kind),
        None => (None, None, String::new()),
    };
    let config = AgentConfig {
        provider: agent_id.to_owned(),
        directory: subject.dir.clone(),
        store: Arc::new(Store::open(subject.dir.clone())) as Arc<dyn SessionStore>,
        mcp: None,
        mcp_descriptor: http_descriptor,
        mcp_stdio_descriptor: stdio_descriptor,
        command: agent.and_then(|agent| agent.command.clone()),
        client: client_info(),
    };
    let backend = Arc::new(open(config));
    let base = format!("acp:{agent_id}:{}", subject.slug);
    let server = Server::with_backend(&base, Arc::clone(&backend) as Arc<dyn opencode_kit::client::Backend>);
    Entry { subject, agent: agent_id.to_owned(), server, backend, token }
}

fn open(config: AgentConfig) -> AcpAgent {
    // `open` starts nothing (the process waits for the first prompt or `warm`), so it cannot fail.
    match AcpAgent::open(config) {
        Ok(agent) => agent,
        Err(error) => unreachable!("AcpAgent::open starts no process: {error}"),
    }
}

fn client_info() -> ClientInfo {
    ClientInfo::new("larry-learn", env!("CARGO_PKG_VERSION")).title("Larry Learn")
}

/// The agent `subject` runs: its `subject.json` `agent` when that one is known, else the default.
fn chosen(subject: &Subject, registry: &Registry) -> String {
    let own = std::fs::read_to_string(subject.dir.join("subject.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value["agent"].as_str().map(str::to_owned))
        .filter(|id| registry.agents.iter().any(|agent| agent.id == *id));
    own.unwrap_or_else(|| registry.default.clone())
}

/// Every agent, and the default: `larry-agents.json`'s `default` when it is installed, else the
/// first installed of Claude Code, Codex, Antigravity, Gemini, OpenCode, Mistral Vibe, else OpenCode (whose missing install the first prompt then explains).
fn table() -> (Vec<Agent>, String) {
    let path = larry_acp::shell_path::user_path();
    let mut agents: Vec<Agent> = KNOWN
        .iter()
        .map(|known| Agent {
            id: known.id.to_owned(),
            name: known.name.to_owned(),
            installed: providers::is_installed(known, Some(path)),
            install: known.install.to_owned(),
            sign_in: known.sign_in.to_owned(),
            command: None,
            mcp: if known.mcp_http { Mcp::Http } else { Mcp::Stdio },
        })
        .collect();
    let mut default = None;
    if let Some(file) = crate::dirs::config().map(|dir| dir.join("larry-agents.json"))
        && let Ok(text) = std::fs::read_to_string(&file)
    {
        match merge(&mut agents, &text) {
            Ok(named) => default = named,
            Err(error) => eprintln!("larry: {} is not an agent config: {error}", file.display()),
        }
    }
    let default = default
        .filter(|id| agents.iter().any(|agent| agent.id == *id && agent.installed))
        // Otherwise the installed agent a learner is likeliest to be signed in to and to tutor
        // well with, rather than whichever the table happens to list first.
        .or_else(|| {
            ["claude", "codex", "agy", "gemini", "opencode", "vibe"]
                .iter()
                .find(|id| agents.iter().any(|agent| agent.id == **id && agent.installed))
                .map(|id| (*id).to_owned())
        })
        .or_else(|| agents.iter().find(|agent| agent.installed).map(|agent| agent.id.clone()))
        .unwrap_or_else(|| "opencode".to_owned());
    (agents, default)
}

/// Reads `{ "default": "claude", "providers": [{ "id", "name", "command": ["…"], "mcp": "stdio" }] }`
/// over the table: a known id takes the file's command and transport, a new id joins the list.
fn merge(agents: &mut Vec<Agent>, text: &str) -> Result<Option<String>, String> {
    let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let path = larry_acp::shell_path::user_path();
    for row in value["providers"].as_array().into_iter().flatten() {
        let Some(id) = row["id"].as_str().filter(|id| !id.is_empty()) else { continue };
        let command: Vec<String> = row["command"].as_array().into_iter().flatten().filter_map(|part| part.as_str().map(str::to_owned)).collect();
        let mcp = match row["mcp"].as_str() {
            Some("http") => Some(Mcp::Http),
            Some("stdio") => Some(Mcp::Stdio),
            _ => None,
        };
        let found = command.first().is_some_and(|bin| {
            let explicit = PathBuf::from(bin);
            if explicit.components().count() > 1 { explicit.is_file() } else { providers::find_on_path(bin, Some(path)).is_some() }
        });
        match agents.iter_mut().find(|agent| agent.id == id) {
            Some(agent) => {
                if !command.is_empty() {
                    agent.command = Some(command);
                    agent.installed = found;
                }
                if let Some(mcp) = mcp {
                    agent.mcp = mcp;
                }
            }
            None if !command.is_empty() => agents.push(Agent {
                id: id.to_owned(),
                name: row["name"].as_str().unwrap_or(id).to_owned(),
                installed: found,
                install: String::new(),
                sign_in: String::new(),
                command: Some(command),
                mcp: mcp.unwrap_or(Mcp::Stdio),
            }),
            None => {}
        }
    }
    Ok(value["default"].as_str().filter(|id| !id.is_empty()).map(str::to_owned))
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

/// One subject's `(http, stdio)` `mcpServers` entries and its session token: when HTTP is allowed
/// both descriptors are passed so `larry-backend` negotiates from `initialize`'s
/// `agentCapabilities.mcpCapabilities.http` and falls back to stdio automatically.
fn descriptors(mcp: &LarryMcp, subject: &Subject, kind: Mcp) -> (Option<Value>, Option<Value>, String) {
    let handle = mcp.session(SessionScope::new(subject.dir.clone(), String::new()));
    let token = handle.token().to_owned();
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("opencode-desktop"));
    let stdio = handle.acp_stdio_descriptor(&exe, &["--larry-mcp-stdio".to_owned()]);
    match kind {
        Mcp::Http => (Some(handle.acp_server_descriptor()), Some(stdio), token),
        Mcp::Stdio => (None, Some(stdio), token),
    }
}
