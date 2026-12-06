//! The ACP backend: one agent connection behind `opencode_kit::client::Backend`.
//!
//! Three threads, all started here and all channel-fed, so the Rune UI only ever sees channels and
//! plain values (`docs/larry/BACKEND_SEAM.md` §3.2, §4 "WP-B"):
//!
//! - the **pump** drains `larry_acp`'s `Receiver<AcpEvent>`, runs each event through
//!   [`Translator`], appends what it makes to the [`SessionStore`] and fans it out to every
//!   subscriber as `Incoming::Event { ty, data }` (the same fan-out `client/hub.rs` does for the
//!   HTTP backend);
//! - the **write lane** drains the `Sender<Write>` the app got from [`Backend::writes`] and turns
//!   each write into ACP calls (`write.rs`);
//! - the **request lane** answers the `Sender<Request>` from [`Backend::requests`] out of the store
//!   and the router (`read.rs`).
//!
//! The connection's phases are [`crate::machine`]'s explicit state machine; this file only runs the
//! effects it returns.

use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use larry_acp::schema::{EnvVariable, McpServer, McpServerStdio};
use larry_acp::providers::ProviderSpec;
pub use larry_acp::ClientInfo;
use larry_acp::{AcpClient, AcpEvent, SessionId, providers};
use opencode_kit::client::{Backend, Incoming, Request, Write};
use opencode_kit::model::{self, Pending as PendingModel};
use opencode_kit::wire_error::{WireError, WireKind};
use rune::Waker;
use serde_json::Value;

use crate::machine::{self, Event, State};
use crate::pending::{Ask, Pending};
use crate::read::{Reader, SessionStore, View};
use crate::translate::Translator;
use crate::write::Link;
pub use crate::write::Reopen;

/// The `larry` MCP server, launched as a subprocess: stdio is the only transport every agent
/// supports (§7: Vibe's MCP is stdio only), so Larry always offers it that way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpCommand {
    /// The bridge binary.
    pub command: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// Environment variables it needs.
    pub env: Vec<(String, String)>,
}

/// What to open: which agent, in which subject directory, over which store.
#[derive(Clone)]
pub struct Config {
    /// The provider's registry id (`opencode`, `vibe`, `gemini`, …), also this backend's identity.
    pub provider: String,
    /// The subject directory: `session/new`'s cwd, and the folder every path is confined to.
    pub directory: PathBuf,
    /// Where sessions are indexed and transcripts appended (WP-C).
    pub store: Arc<dyn SessionStore>,
    /// The `larry` MCP server, when the app serves one.
    pub mcp: Option<McpCommand>,
    /// The `session/new` `mcpServers` entry the app composed (`LarryMcp::acp_server_descriptor`),
    /// either transport: an agent that takes MCP over HTTP gets the loopback one, and a stdio-only
    /// agent gets the `--larry-mcp-stdio` child (§7). Taken as it is; `None` builds [`Self::mcp`].
    pub mcp_descriptor: Option<Value>,
    /// Optional stdio `mcpServers` fallback descriptor (`LarryMcp::acp_stdio_descriptor`): when
    /// both `mcp_descriptor` (HTTP) and this stdio descriptor are provided, `initialize`'s
    /// `agentCapabilities.mcpCapabilities.http` negotiates which transport to send to `session/new`.
    pub mcp_stdio_descriptor: Option<Value>,
    /// A hand-written launch for `provider` — the binary, then its arguments — from the app's agent
    /// config. `None` takes the registry's ([`providers::detect`]).
    pub command: Option<Vec<String>>,
    /// Who the agent thinks it is talking to.
    pub client: ClientInfo,
}

/// Everything one connection shares between its three threads.
#[derive(Clone)]
pub(crate) struct Lane {
    pub(crate) provider: String,
    pub(crate) directory: PathBuf,
    /// The agent process, once started: see [`Conn`].
    pub(crate) conn: Arc<Mutex<Conn>>,
    /// What starts it.
    pub(crate) launch: Arc<LaunchInfo>,
    pub(crate) translator: Arc<Mutex<Translator>>,
    pub(crate) pending: Arc<Pending>,
    pub(crate) view: Arc<View>,
    pub(crate) store: Arc<dyn SessionStore>,
    pub(crate) fan: Arc<Mutex<Fan>>,
    pub(crate) machine: Arc<Mutex<State>>,
    pub(crate) mcp_http: Option<McpServer>,
    pub(crate) mcp_stdio: Option<McpServer>,
    /// The session the agent has open, as the app's id and the agent's (data, not phase).
    pub(crate) link: Arc<Mutex<Link>>,
    /// This connection's turn numbers, one per prompt sent.
    pub(crate) turn: Arc<AtomicU64>,
    /// The recap a fresh ACP session is seeded with, until the app's next prompt carries it
    /// (§3.5 "preamble replay", [`crate::write::Reopen::Seeded`]).
    pub(crate) recap: Arc<Mutex<Option<String>>>,
    /// A session opened ahead of the first prompt ([`AcpAgent::warm`]), not yet any app session's:
    /// its config options fill the model and effort pickers before anything is sent, and the first
    /// prompt takes it instead of waiting on a `session/new` of its own.
    pub(crate) standby: Arc<Mutex<Option<larry_acp::SessionMeta>>>,
}

/// The agent process as the lane holds it. Its phase is [`State`]'s; this is only the handle.
pub(crate) enum Conn {
    /// Nothing running: not started yet, or the last one failed or exited.
    Down,
    /// Running and initialized.
    Up {
        client: Arc<AcpClient>,
        /// Whether the agent can replay a session with `session/load` (`initialize`'s
        /// `agentCapabilities.loadSession`, §7): the difference between reopening and reseeding.
        can_load: bool,
        /// Whether the agent advertised Streamable HTTP MCP support (`mcpCapabilities.http`).
        mcp_http: bool,
    },
}

/// What a lane needs to start its agent.
pub(crate) struct LaunchInfo {
    command: Option<Vec<String>>,
    client: ClientInfo,
}

/// One agent connection.
pub struct AcpAgent {
    lane: Lane,
    reader: Reader,
    /// The lanes the app was handed. A `Sender` is `Send` but not `Sync`, so they sit behind a
    /// mutex for [`Backend`]'s `Send + Sync` (the same reason `HttpBackend` keeps its `Wired` one).
    lanes: Mutex<Lanes>,
    base: String,
}

/// The channels the app's own workers read from.
struct Lanes {
    requests: Sender<Request>,
    writes: Sender<Write>,
}

impl AcpAgent {
    /// Spawns `config.provider`'s agent in `config.directory` and negotiates its capabilities.
    ///
    /// The session itself opens on the app's first write (`session/new` is slow on a cold,
    /// plugin-heavy agent, and only the app knows which session it is opening).
    ///
    /// # Errors
    ///
    /// A [`WireError`] when the provider is not installed, the process cannot be spawned, or it
    /// refuses `initialize`.
    pub fn open(config: Config) -> Result<AcpAgent, WireError> {
        let directory = config.directory.clone();
        let (mcp_http, mcp_stdio) = servers(&config);
        let view = Arc::new(View::new(&config.provider, &directory.display().to_string()));
        let pending = Arc::new(Pending::new());
        let store = config.store;
        let fan = Arc::new(Mutex::new(Fan::default()));
        let translator = Arc::new(Mutex::new(Translator::new(Arc::clone(&view))));

        // The process starts on the first write that needs it ([`Lane::client`]), or on
        // [`AcpAgent::warm`]: reads come from the store and never wait for an agent, and an agent
        // that is missing or signed out is reported on the prompt that needed it.
        let lane = Lane {
            provider: config.provider.clone(),
            directory,
            conn: Arc::new(Mutex::new(Conn::Down)),
            launch: Arc::new(LaunchInfo { command: config.command.clone(), client: config.client.clone() }),
            translator: Arc::clone(&translator),
            pending: Arc::clone(&pending),
            view: Arc::clone(&view),
            store: Arc::clone(&store),
            fan: Arc::clone(&fan),
            machine: Arc::new(Mutex::new(State::Idle)),
            mcp_http,
            mcp_stdio,
            link: Arc::new(Mutex::new(Link::default())),
            turn: Arc::new(AtomicU64::new(0)),
            recap: Arc::new(Mutex::new(None)),
            standby: Arc::new(Mutex::new(None)),
        };
        let reader = Reader::new(Arc::clone(&store), Arc::clone(&view), Arc::clone(&pending));

        let (requests, request_rx) = channel();
        let (writes, write_rx) = channel();

        spawn("acp-write-lane", lane.clone(), move |lane| lane.write_lane(write_rx));
        spawn("acp-request-lane", (reader.clone(), Arc::clone(&fan)), move |(reader, fan)| {
            request_lane(request_rx, reader, fan)
        });

        Ok(AcpAgent { lane, reader, lanes: Mutex::new(Lanes { requests, writes }), base: format!("acp:{}", config.provider) })
    }

    /// Starts the agent now, on a thread of its own, so the first prompt finds it ready. A failure
    /// is kept for that prompt to report (and retried by it).
    pub fn warm(&self) {
        spawn("acp-warm", self.lane.clone(), |lane| lane.prepare());
    }

    /// The connection's phase right now.
    pub fn state(&self) -> State {
        self.lane.machine.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Every event, appended to the store as it went (WP-C's side of "store events, fold on read").
    pub fn store(&self) -> Arc<dyn SessionStore> {
        Arc::clone(&self.lane.store)
    }

    /// Brings the app's session `session` back onto this connection (§3.5 "preamble replay"):
    /// `session/load` when the agent advertises it, else a fresh `session/new` seeded from the
    /// store's recap. See [`Reopen`].
    ///
    /// # Errors
    ///
    /// A [`WireError`] when the connection cannot open a session now (a turn is running, the agent
    /// failed or is gone) or the agent refuses both calls.
    pub fn reopen(&self, session: &str) -> Result<Reopen, WireError> {
        self.lane.reopen(session)
    }

    /// Stops the agent: the process ends, and no event follows.
    pub fn shutdown(&self) {
        {
            let mut state = self.lane.machine.lock().unwrap_or_else(PoisonError::into_inner);
            drop(machine::step(&mut state, Event::Shutdown));
        }
        if let Conn::Up { client, .. } = &*self.lane.conn.lock().unwrap_or_else(PoisonError::into_inner) {
            client.shutdown();
        }
    }
}

impl std::fmt::Debug for AcpAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcpAgent")
            .field("base", &self.base)
            .field("state", &self.state().label())
            .field("provider", &self.lane.provider)
            .finish_non_exhaustive()
    }
}

impl Backend for AcpAgent {
    fn read(&self, path: &str) -> Result<Value, WireError> {
        self.reader.read(path)
    }

    fn write(&self, method: &'static str, path: &str, body: Option<Value>) -> Result<Value, WireError> {
        self.lane.route(method, path, body)
    }

    fn requests(&self) -> Sender<Request> {
        self.lanes.lock().unwrap_or_else(PoisonError::into_inner).requests.clone()
    }

    fn writes(&self) -> Sender<Write> {
        self.lanes.lock().unwrap_or_else(PoisonError::into_inner).writes.clone()
    }

    fn subscribe(&self, wake: Waker) -> Receiver<Incoming> {
        self.lane.fan().subscribe(wake)
    }

    fn base(&self) -> &str {
        &self.base
    }
}

impl Lane {
    /// The running agent, started now when it is not: the process, `initialize`, and the pump that
    /// reads its events. A start that fails leaves the connection `Failed` with a reason a person
    /// can act on ([`explain`]); the next call tries again (they may have installed or signed in).
    pub(crate) fn client(&self) -> Result<Arc<AcpClient>, String> {
        let mut conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        let alive = !matches!(*self.state(), State::Failed { .. } | State::Closed | State::Idle);
        if let Conn::Up { client, .. } = &*conn
            && alive
        {
            return Ok(Arc::clone(client));
        }
        *conn = Conn::Down;
        drop(machine::step(&mut self.state(), Event::Spawn));
        let failed = |lane: &Lane, raw: String| {
            let reason = explain(&lane.provider, &raw);
            drop(machine::step(&mut lane.state(), Event::ProtocolError { detail: reason.clone() }));
            eprintln!("larry-backend: {} did not start: {raw}", lane.provider);
            Err(reason)
        };
        let spec = match launch(&self.launch.command, &self.provider, &self.directory) {
            Ok(spec) => spec,
            Err(raw) => return failed(self, raw),
        };
        let (client, events) = match AcpClient::spawn(spec, self.launch.client.clone()) {
            Ok(pair) => pair,
            Err(error) => return failed(self, error.to_string()),
        };
        drop(machine::step(&mut self.state(), Event::Spawned));
        let outcome = match client.initialize() {
            Ok(outcome) => outcome,
            Err(error) => {
                client.shutdown();
                return failed(self, error.to_string());
            }
        };
        if let Some(info) = &outcome.agent_info {
            // The composer's chip reads `<agent> / <model>` (`Claude Code / Opus 5.5`): the
            // agent's own human title, else a known name, else its id.
            self.view.set_agent(&agent_title(info.title.as_deref(), &info.name), &info.version);
        }
        drop(machine::step(&mut self.state(), Event::Initialized));
        let client = Arc::new(client);
        *conn = Conn::Up {
            client: Arc::clone(&client),
            can_load: outcome.can_load_session(),
            mcp_http: outcome.supports_mcp_http(),
        };
        drop(conn);
        spawn("acp-pump", Pump { lane: self.clone() }, move |pump| pump.run(events));
        Ok(client)
    }

    /// Whether the running agent replays sessions (`session/load`).
    pub(crate) fn can_load(&self) -> bool {
        matches!(&*self.conn.lock().unwrap_or_else(PoisonError::into_inner), Conn::Up { can_load: true, .. })
    }

    /// The `mcpServers` list for `session/new` / `session/load`, negotiated from `initialize`'s
    /// `mcpCapabilities.http`: HTTP when the agent supports it and an HTTP descriptor was supplied,
    /// otherwise stdio fallback when available.
    pub(crate) fn mcp_servers(&self) -> Vec<McpServer> {
        let supports_http = matches!(
            &*self.conn.lock().unwrap_or_else(PoisonError::into_inner),
            Conn::Up { mcp_http: true, .. }
        );
        if supports_http
            && let Some(http) = &self.mcp_http
        {
            return vec![http.clone()];
        }
        if let Some(stdio) = &self.mcp_stdio {
            return vec![stdio.clone()];
        }
        self.mcp_http.iter().cloned().collect()
    }

    /// This connection's subscribers.
    pub(crate) fn fan(&self) -> MutexGuard<'_, Fan> {
        self.fan.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The translator, for a caller translating on the write lane.
    pub(crate) fn translator(&self) -> MutexGuard<'_, Translator> {
        self.translator.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// WP-C's on-disk store, when this connection was given one: only it knows the agent's ACP id
    /// for a session and the recap a fresh agent session is seeded with
    /// (`Store::acp_session`, `Store::replay_preamble`). A store without those hooks reopens
    /// without a recap, which is what the in-memory one does.
    pub(crate) fn disk(&self) -> Option<&crate::store::Store> {
        let store: &dyn std::any::Any = self.store.as_ref();
        store.downcast_ref::<crate::store::Store>()
    }

    /// The connection's phase, for a caller that must know whether a turn may start.
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.machine.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands `batch` to the store and to every subscriber, woken once.
    pub(crate) fn deliver(&self, batch: Vec<Incoming>) {
        if batch.is_empty() {
            return;
        }
        for message in &batch {
            if let Incoming::Event { ty, data } = message {
                let session = data["sessionID"].as_str().unwrap_or_default();
                self.record(session, ty, data);
            }
        }
        self.fan().send(&batch);
    }

    /// Appends one event to the store, unless the agent is replaying a `session/load` for that
    /// session: those lines are already on disk, and a second copy would fold into the transcript
    /// twice (§3.5).
    pub(crate) fn record(&self, session: &str, ty: &str, data: &Value) {
        let replayed = self.translator().replaying_app(session);
        if !replayed {
            self.store.append(session, ty, data);
        }
    }

    /// The app's writes, one after another, on their own thread: a write may block on a slow agent
    /// (`session/new` on a cold opencode), which is exactly why it is not the UI's.
    fn write_lane(&self, writes: Receiver<Write>) {
        while let Ok(write) = writes.recv() {
            self.dispatch(write);
        }
    }
}

/// The subscribers a connection's events go to.
#[derive(Default)]
pub(crate) struct Fan {
    subs: Vec<Sub>,
}

struct Sub {
    tx: Sender<Incoming>,
    wake: Waker,
}

impl Fan {
    /// Everything this connection says from now on, with `wake` called once per batch.
    pub(crate) fn subscribe(&mut self, wake: Waker) -> Receiver<Incoming> {
        let (tx, rx) = channel();
        self.subs.push(Sub { tx, wake });
        rx
    }

    /// Every message to every subscriber still listening.
    fn send(&mut self, batch: &[Incoming]) {
        self.subs.retain(|sub| {
            let mut sent = false;
            for message in batch {
                if sub.tx.send(message.clone()).is_err() {
                    return false;
                }
                sent = true;
            }
            if sent {
                (sub.wake)();
            }
            true
        });
    }
}

/// The pump thread: `AcpEvent` in, `Incoming` out, and every event stored on its way past.
struct Pump {
    lane: Lane,
}

impl Pump {
    fn run(&self, events: Receiver<AcpEvent>) {
        while let Ok(event) = events.recv() {
            let mut batch = Vec::new();
            match event {
                AcpEvent::SessionUpdate { session_id, update } => {
                    let translated = self.lane.translator().update(&session_id, &update);
                    self.batch(translated, &mut batch);
                }
                AcpEvent::PermissionRequest { request_id, request } => {
                    let app = self.lane.translator().app_session(&request.session_id);
                    match self.lane.pending.request(&app, request_id.clone(), &request) {
                        Ask::Person(data) => {
                            self.lane.record(&app, "permission.asked", &data);
                            batch.push(Incoming::Event { ty: "permission.asked".to_owned(), data });
                        }
                        Ask::Auto(outcome) => {
                            // An earlier "always" answers this one (§3.5 keeps it for the process).
                            if let Ok(client) = self.lane.client() {
                                drop(client.respond_permission(request_id, outcome));
                            }
                        }
                    }
                }
                AcpEvent::PromptFinished { session_id, turn, stop_reason } => {
                    let app = self.lane.translator().app_session(&session_id);
                    self.lane.view.set_running(None);
                    self.lane.pending.forget(&app);
                    {
                        let mut state = self.lane.state();
                        drop(machine::step(&mut state, Event::PromptFinished { session: app, turn, stop: stop_reason }));
                    }
                    let translated = self.lane.translator().finished(&session_id, stop_reason);
                    self.batch(translated, &mut batch);
                }
                AcpEvent::ProcessExited { code, stderr_tail } => {
                    self.lane.view.set_running(None);
                    let _ = self.lane.standby.lock().unwrap_or_else(PoisonError::into_inner).take();
                    let detail = format!("the agent exited: {}", tail(&stderr_tail));
                    let effects = {
                        let mut state = self.lane.state();
                        machine::step(&mut state, Event::ProcessExited { code, stderr_tail })
                    };
                    self.announce(effects, &mut batch);
                    self.fail_turns(&detail, &mut batch);
                }
                AcpEvent::ProtocolError { detail } => {
                    self.lane.view.set_running(None);
                    let _ = self.lane.standby.lock().unwrap_or_else(PoisonError::into_inner).take();
                    let effects = {
                        let mut state = self.lane.state();
                        machine::step(&mut state, Event::ProtocolError { detail: detail.clone() })
                    };
                    self.announce(effects, &mut batch);
                    self.fail_turns(&detail, &mut batch);
                }
            }
            self.lane.deliver(batch);
        }
    }

    fn batch(&self, translated: Vec<(String, Value)>, batch: &mut Vec<Incoming>) {
        for (ty, data) in translated {
            batch.push(Incoming::Event { ty, data });
        }
    }

    /// The machine's status lines, as the app reads them.
    fn announce(&self, effects: Vec<machine::Effect>, batch: &mut Vec<Incoming>) {
        for effect in effects {
            if let machine::Effect::Announce { note } = effect {
                batch.push(Incoming::Status(note));
            }
        }
    }

    /// Ends every turn whose agent is gone, so the app stops showing a run that cannot finish.
    fn fail_turns(&self, detail: &str, batch: &mut Vec<Incoming>) {
        let sessions: Vec<String> = self.lane.translator().acp_sessions();
        for acp in sessions {
            let id = SessionId::new(acp.clone());
            let translated = self.lane.translator().failed(&id, detail);
            self.batch(translated, batch);
        }
    }
}

/// The request lane: the app's reads, answered from the store and the router (`read.rs`).
fn request_lane(requests: Receiver<Request>, reader: Reader, fan: Arc<Mutex<Fan>>) {
    let send = |message: Incoming| {
        let mut fan = fan.lock().unwrap_or_else(PoisonError::into_inner);
        fan.send(std::slice::from_ref(&message));
    };
    while let Ok(request) = requests.recv() {
        match request {
            Request::Session(id) | Request::Info(id) => send(Incoming::Info(parse_session(&reader, &id))),
            Request::Lookup(id) => match reader.read(&format!("/api/session/{id}")) {
                Ok(value) => send(Incoming::Info(model::parse_session(value.get("data").unwrap_or(&value)))),
                // A miss says so quietly: a session named in a message may not be this backend's.
                Err(_) => send(Incoming::LookupMissing(id)),
            },
            Request::Sessions => match reader.read(&sessions_path(None)) {
                Ok(value) => send(Incoming::Sessions(model::parse_sessions(&value))),
                Err(error) => send(Incoming::Failed(error)),
            },
            Request::Children(parent) => match reader.read(&sessions_path(Some(&parent))) {
                Ok(value) => send(Incoming::Children { parent, sessions: model::parse_sessions(&value) }),
                Err(error) => send(Incoming::Failed(error)),
            },
            Request::Pending { session, directory, epoch } => {
                let permissions = reader.read(&format!("/api/session/{session}/permission")).map(|value| parse_pending(&value, true));
                let forms = reader.read(&format!("/api/session/{session}/form")).map(|value| parse_pending(&value, false));
                send(Incoming::Pending { session, directory, epoch, permissions, forms });
            }
            Request::Active => match reader.read("/api/session/active") {
                Ok(value) => send(Incoming::Active(list_of_strings(&value))),
                Err(error) => send(Incoming::ActiveFailed(error)),
            },
            Request::Projects => match reader.read("/api/project") {
                Ok(value) => send(Incoming::Projects(model::parse_projects(&value))),
                Err(error) => send(Incoming::Failed(error)),
            },
            Request::DefaultDirectory => match reader.read("/api/location") {
                Ok(value) => send(Incoming::DefaultDirectory(value["data"]["directory"].as_str().unwrap_or_default().to_owned())),
                Err(error) => send(Incoming::Failed(error)),
            },
            Request::Flags { directory, req } => {
                let outcome = opencode_kit::client::FlagsOutcome::Loaded {
                    canonical: directory,
                    flags: std::collections::BTreeMap::new(),
                };
                send(Incoming::Flags { directory: None, req, outcome });
            }
            Request::Inbox(session) => send(Incoming::Inbox { session, items: Vec::new() }),
            Request::Worktrees { project, .. } => send(Incoming::Worktrees { project, directories: Vec::new(), managed: Vec::new() }),
            Request::Branches { directory, search } => send(Incoming::Branches {
                directory,
                search,
                result: Err(WireError::new("GET", "/api/vcs/branch", WireKind::Unsupported)),
            }),
        }
    }
}

fn parse_session(reader: &Reader, id: &str) -> model::SessionInfo {
    match reader.read(&format!("/api/session/{id}")) {
        Ok(value) => model::parse_session(value.get("data").unwrap_or(&value)),
        Err(_) => model::SessionInfo { id: id.to_owned(), ..Default::default() },
    }
}

fn parse_pending(value: &Value, permission: bool) -> Vec<PendingModel> {
    let rows = value["data"].as_array().cloned().unwrap_or_default();
    rows.iter()
        .filter_map(|row| if permission { model::parse_permission(row) } else { model::parse_form(row) })
        .collect()
}

fn list_of_strings(value: &Value) -> Vec<String> {
    let data = value.get("data").unwrap_or(value);
    if let Some(map) = data.as_object() {
        return map.keys().cloned().collect();
    }
    data.as_array().into_iter().flatten().filter_map(|row| row.as_str().map(str::to_owned)).collect()
}

fn sessions_path(parent: Option<&str>) -> String {
    match parent {
        Some(parent) => format!("/api/session?parentID={parent}"),
        None => "/api/session".to_owned(),
    }
}

/// The agent's launch: the app's own command line where it named one, else the registry's.
fn launch(command: &Option<Vec<String>>, provider: &str, directory: &std::path::Path) -> Result<ProviderSpec, String> {
    match command.as_deref().filter(|argv| !argv.is_empty()) {
        Some([command, args @ ..]) => {
            // A bare name is looked up on the person's own `PATH`, which the agent also gets.
            let path = larry_acp::shell_path::user_path();
            let Some(found) = providers::find_on_path(command, Some(path)).or_else(|| {
                let explicit = std::path::Path::new(command);
                (explicit.components().count() > 1 && explicit.is_file()).then(|| explicit.to_path_buf())
            }) else {
                return Err(format!("not installed: {command} is not on PATH"));
            };
            let mut spec = ProviderSpec::custom(found).cwd(directory.to_path_buf()).env("PATH", path.to_string_lossy());
            for arg in args {
                spec = spec.arg(arg.clone());
            }
            Ok(spec)
        }
        _ => providers::detect(provider, None).map(|spec| spec.cwd(directory.to_path_buf())).map_err(|error| format!("not installed: {error}")),
    }
}

/// A start or `session/new` failure in words a person can act on: what to install, or what to run
/// to sign in, for the agents Larry knows (`larry_acp::providers::KNOWN`).
pub fn explain(provider: &str, raw: &str) -> String {
    let known = providers::known(provider);
    let name = known.map_or(provider, |known| known.name);
    let lower = raw.to_ascii_lowercase();
    let auth = ["auth", "sign in", "signin", "log in", "login", "unauthorized", "401", "credential", "api key", "api_key"].iter().any(|word| lower.contains(word));
    match known {
        Some(known) if lower.starts_with("not installed") || lower.contains("no such file") || lower.contains("not found") => {
            format!("{name} isn't installed. Install it with `{}`, then send again.", known.install)
        }
        Some(known) if auth => format!("{name} needs you to sign in. Run `{}` in a terminal, sign in, then send again.", known.sign_in),
        _ if auth => format!("{name} needs you to sign in, then send again. ({})", raw.trim()),
        _ => format!("{name} couldn't start: {}", raw.trim()),
    }
}

/// The `(http, stdio)` `mcpServers` entries `session/new` chooses between after `initialize`
/// reports `mcpCapabilities.http`.
fn servers(config: &Config) -> (Option<McpServer>, Option<McpServer>) {
    let mut http = None;
    let mut stdio = config.mcp.clone().map(stdio_server);
    if let Some(descriptor) = &config.mcp_descriptor {
        match serde_json::from_value::<McpServer>(descriptor.clone()) {
            Ok(server @ McpServer::Stdio(_)) => stdio = Some(server),
            Ok(server) => http = Some(server),
            Err(error) => eprintln!("larry-backend: the larry MCP descriptor is not an ACP `mcpServers` entry: {error}"),
        }
    }
    if let Some(descriptor) = &config.mcp_stdio_descriptor {
        match serde_json::from_value::<McpServer>(descriptor.clone()) {
            Ok(server) => stdio = Some(server),
            Err(error) => eprintln!("larry-backend: the larry stdio MCP descriptor is not an ACP `mcpServers` entry: {error}"),
        }
    }
    (http, stdio)
}

fn stdio_server(mcp: McpCommand) -> McpServer {
    let env: Vec<EnvVariable> = mcp.env.iter().map(|(name, value)| EnvVariable::new(name.clone(), value.clone())).collect();
    McpServer::Stdio(McpServerStdio::new("larry", mcp.command.clone()).args(mcp.args).env(env))
}

fn spawn<S: Send + 'static>(name: &str, shared: S, body: impl FnOnce(S) + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.to_owned()).spawn(move || body(shared)) {
        eprintln!("larry-backend: couldn't spawn {name}: {error}");
    }
}

fn tail(stderr_tail: &str) -> String {
    let lines: Vec<&str> = stderr_tail.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    if lines.is_empty() {
        return "no output".to_owned();
    }
    let start = lines.len().saturating_sub(6);
    let joined = lines[start..].join(" | ");
    if joined.chars().count() <= 400 {
        joined
    } else {
        let mut out: String = joined.chars().take(399).collect();
        out.push('…');
        out
    }
}

/// The name a learner knows an agent by: `agentInfo.title` when the agent sends one, else the
/// product name behind a well-known ACP adapter id, else the id itself.
fn agent_title(title: Option<&str>, name: &str) -> String {
    if let Some(title) = title.map(str::trim).filter(|title| !title.is_empty()) {
        return title.to_owned();
    }
    let id = name.to_ascii_lowercase();
    let known = [
        ("claude", "Claude Code"),
        ("codex", "Codex"),
        ("opencode", "OpenCode"),
        ("gemini", "Gemini CLI"),
        ("vibe", "Mistral Vibe"),
        ("mistral", "Mistral Vibe"),
        ("goose", "Goose"),
        ("agy", "Antigravity"),
        ("cursor", "Cursor"),
        ("copilot", "GitHub Copilot"),
        ("qwen", "Qwen Code"),
        ("kimi", "Kimi CLI"),
        ("amp", "Amp"),
    ];
    known.iter().find(|(key, _)| id.contains(key)).map_or_else(|| name.to_owned(), |(_, title)| (*title).to_owned())
}
