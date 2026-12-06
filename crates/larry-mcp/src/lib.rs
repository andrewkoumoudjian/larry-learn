//! Larry Learn's MCP server: the `learn_*` tools that carry the pedagogy, a blocking `learn_ask`
//! answered by the app's question dock, and the ACP `McpServer` descriptors an agent session is
//! created with.
//!
//! Transports are the official Rust SDK's (`rmcp`): Streamable HTTP on loopback for the app, stdio
//! for providers that only accept stdio MCP servers. The SDK is tokio-based; this crate's surface is
//! synchronous and the runtime lives on a thread of its own, so the app never has to be async:
//!
//! ```text
//! let mcp = LarryMcp::start(Config::new(root, SessionScope::new(subject_dir, "ses_1")))?;
//! let descriptor = mcp.acp_server_descriptor();      // into session/new's mcpServers
//! // the dock polls mcp.pending_questions() and answers them:
//! mcp.answer_question(&id, Answer { selected: vec!["b".into()], ..Default::default() });
//! ```
//!
//! Every learner-facing rule lives in `larry-library` (`evidence::can_raise`, `SkillMap::raise`,
//! `SkillMap::apply_evidence`, `Plan::validate`) so the tool, the UI and the demo cannot drift apart.

#![forbid(unsafe_code)]

mod ask;
mod error;
mod http;
mod server;
mod session;
mod source;
mod state;
mod stdio;
mod tools;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

pub use ask::{AnswerError, LearnerIo, PendingQuestion, QuestionRegistry, Settled, State as QuestionState};
pub use error::{Error, Result};
/// The question types are `larry-library`'s (SOCRATIC.md §3.3), re-exported so the app has one import.
pub use larry_library::ask::{Answer, AskKind, ChoiceOption, Move, Question, QuestionView};
pub use server::INSTRUCTIONS;
pub use session::{SessionKey, SessionScope};
/// The subject knowledge base and its ingest jobs, for the app's own Sources tab: the same
/// process-wide registry `learn_source_ingest` uses, so the panel sees the jobs the tool started.
pub use source::{Job, KbSource, Sources, sources};

use ask::DEFAULT_ASK_TIMEOUT;
use state::{Bridge, Server};

/// The MCP server's name, as ACP and `tools/list` show it.
pub const SERVER_NAME: &str = "larry";

/// Environment variables the stdio descriptor passes to the child process.
pub mod env {
    /// The library root.
    pub const LIBRARY_ROOT: &str = "LARRY_MCP_LIBRARY_ROOT";
    /// The subject directory the tools write.
    pub const SUBJECT_DIR: &str = "LARRY_MCP_SUBJECT_DIR";
    /// The objective slug, when the session is pinned to one.
    pub const OBJECTIVE: &str = "LARRY_MCP_OBJECTIVE";
    /// The ACP session id evidence entries carry.
    pub const SESSION: &str = "LARRY_MCP_SESSION";
    /// The session token (also the bridge's credential).
    pub const SESSION_TOKEN: &str = "LARRY_MCP_SESSION_TOKEN";
    /// The app's question bridge URL for `learn_ask`.
    pub const BRIDGE: &str = "LARRY_MCP_BRIDGE";
}

/// What the app passes to [`LarryMcp::start`].
pub struct Config {
    /// The library root (`~/LarryLearn` by default; the `larry.libraryRoot` setting).
    pub library_root: PathBuf,
    /// The session's subject directory and ACP id. The first scope registered is the default.
    pub scope: SessionScope,
    /// Where the HTTP endpoint listens; `127.0.0.1:0` (an ephemeral port) by default.
    pub bind: Option<SocketAddr>,
    /// How long `learn_ask` waits for the learner; ten minutes by default.
    pub ask_timeout: Option<Duration>,
    /// An app that answers questions itself, for fixtures or a headless run.
    pub learner: Option<Arc<dyn LearnerIo>>,
    /// The token this server registers its first session under. Generated when absent; a stdio
    /// child passes the token its descriptor carried.
    pub token: Option<String>,
}

impl Config {
    pub fn new(library_root: impl Into<PathBuf>, scope: SessionScope) -> Self {
        Self { library_root: library_root.into(), scope, bind: None, ask_timeout: None, learner: None, token: None }
    }

    pub fn with_ask_timeout(mut self, timeout: Duration) -> Self {
        self.ask_timeout = Some(timeout);
        self
    }

    pub fn with_learner(mut self, learner: Arc<dyn LearnerIo>) -> Self {
        self.learner = Some(learner);
        self
    }
}

/// One registered session: its token, its scope, and the descriptors an ACP `session/new` needs.
#[derive(Clone, Debug)]
pub struct SessionHandle {
    /// The bearer token that identifies this session.
    token: String,
    scope: SessionScope,
    library_root: PathBuf,
    /// `http://127.0.0.1:<port>/mcp`, when the app's server is running.
    endpoint: Option<String>,
    /// `http://127.0.0.1:<port>/v1/ask`, for a stdio child's questions.
    bridge: Option<String>,
}

impl SessionHandle {
    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn scope(&self) -> &SessionScope {
        &self.scope
    }

    /// The MCP endpoint's URL, when this server runs over HTTP.
    pub fn endpoint(&self) -> Option<&str> {
        self.endpoint.as_deref()
    }

    /// The ACP `McpServer` for `session/new`'s `mcpServers`: the HTTP variant while the app's
    /// endpoint is running, else the stdio variant for this executable.
    pub fn acp_server_descriptor(&self) -> Value {
        match &self.endpoint {
            Some(_) => self.acp_http_descriptor(),
            None => {
                let command = std::env::current_exe().unwrap_or_else(|_| PathBuf::from(SERVER_NAME));
                self.acp_stdio_descriptor(&command, &["--larry-mcp-stdio".to_owned()])
            }
        }
    }

    /// The ACP `McpServer` for the HTTP transport, with the session token in its headers.
    pub fn acp_http_descriptor(&self) -> Value {
        json!({
            "type": "http",
            "name": SERVER_NAME,
            "url": self.endpoint.clone().unwrap_or_default(),
            "headers": [
                { "name": "Authorization", "value": format!("Bearer {}", self.token) },
                { "name": "X-Larry-Session", "value": self.token },
            ],
        })
    }

    /// The ACP `McpServer` for the stdio transport: `command` is the app's executable, which serves
    /// the same tools when started with `args` and the environment below.
    pub fn acp_stdio_descriptor(&self, command: &Path, args: &[String]) -> Value {
        let mut entries = vec![
            json!({ "name": env::LIBRARY_ROOT, "value": self.library_root.display().to_string() }),
            json!({ "name": env::SUBJECT_DIR, "value": self.scope.subject_dir.display().to_string() }),
            json!({ "name": env::SESSION, "value": self.scope.session_id }),
            json!({ "name": env::SESSION_TOKEN, "value": self.token }),
        ];
        if let Some(objective) = &self.scope.objective {
            entries.push(json!({ "name": env::OBJECTIVE, "value": objective }));
        }
        if let Some(bridge) = &self.bridge {
            entries.push(json!({ "name": env::BRIDGE, "value": bridge }));
        }
        json!({
            "name": SERVER_NAME,
            "command": command.display().to_string(),
            "args": args,
            "env": entries,
        })
    }
}

enum Mode {
    Http,
    Stdio,
}

/// The learn_* MCP server, as the app owns it: start it, hand a descriptor to `session/new`, answer
/// questions from the dock, stop it.
pub struct LarryMcp {
    server: Arc<Server>,
    mode: Mode,
    default: SessionHandle,
    http: Option<http::Running>,
}

impl LarryMcp {
    /// Starts the loopback Streamable HTTP server (an ephemeral port unless `bind` says otherwise)
    /// and registers `config.scope` as the default session.
    pub fn start(config: Config) -> Result<Self> {
        let server = build_server(&config);
        let token = server.sessions.adopt(config.token.clone(), config.scope.clone());
        let server = Arc::new(server);
        let bind = config.bind.unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 0)));
        let running = http::start(server.clone(), bind)?;
        let base = running.base_url();
        let default = SessionHandle {
            token,
            scope: config.scope,
            library_root: config.library_root,
            endpoint: Some(format!("{base}/mcp")),
            bridge: Some(format!("{base}/v1/ask")),
        };
        Ok(Self { server, mode: Mode::Http, default, http: Some(running) })
    }

    /// Builds a stdio-mode server for one session (the child process half): no HTTP endpoint, and
    /// `learn_ask` proxied to the app's bridge.
    pub fn stdio(config: Config, bridge: Option<String>) -> Result<Self> {
        let mut server = build_server(&config);
        server.bridge = bridge.clone().map(Bridge::new);
        let token = server.sessions.adopt(config.token.clone(), config.scope.clone());
        let server = Arc::new(server);
        let default = SessionHandle {
            token,
            scope: config.scope,
            library_root: config.library_root,
            endpoint: None,
            bridge,
        };
        Ok(Self { server, mode: Mode::Stdio, default, http: None })
    }

    /// Serves MCP on stdin/stdout until the agent closes the stream. Blocks the calling thread; used
    /// by the app's `--larry-mcp-stdio` entry point.
    ///
    /// When the parent app passed a bridge URL (`http://127.0.0.1:<port>/v1/ask`), this proxies
    /// every tool call to the parent app's HTTP `LarryMcp` server instead of running a split-brain
    /// local `Server`.
    pub fn serve_stdio(&self) -> Result<()> {
        let session = SessionKey { token: self.default.token.clone(), scope: self.default.scope.clone() };
        let proxy_base = self
            .default
            .bridge
            .as_deref()
            .map(|url| url.trim_end_matches('/').strip_suffix("/v1/ask").unwrap_or(url).to_owned())
            .filter(|base| !base.is_empty());
        stdio::serve(self.server.clone(), session, proxy_base)
    }

    /// `http://127.0.0.1:<port>`, when serving HTTP.
    pub fn base_url(&self) -> Option<String> {
        self.http.as_ref().map(http::Running::base_url)
    }

    /// The default session's handle.
    pub fn default_session(&self) -> &SessionHandle {
        &self.default
    }

    /// Registers another ACP session and returns the handle to describe it with.
    pub fn session(&self, scope: SessionScope) -> SessionHandle {
        let token = self.server.sessions.adopt(None, scope.clone());
        SessionHandle {
            token,
            scope,
            library_root: self.server.library_root.clone(),
            endpoint: self.default.endpoint.clone(),
            bridge: self.default.bridge.clone(),
        }
    }

    /// Points `token`'s session at `session_id`, once the app knows which session the agent opened
    /// (`session/new` names it; the descriptor is made before that, so it carries none).
    pub fn bind_session(&self, token: &str, session_id: &str) -> bool {
        self.server.sessions.set_session(token, session_id)
    }

    /// The ACP `McpServer` for the default session: what `session/new` puts in `mcpServers`.
    pub fn acp_server_descriptor(&self) -> Value {
        self.default.acp_server_descriptor()
    }

    /// The stdio variant for the default session, for a provider that only accepts stdio servers.
    pub fn acp_stdio_descriptor(&self, command: &Path, args: &[String]) -> Value {
        self.default.acp_stdio_descriptor(command, args)
    }

    /// The question dock's registry: poll [`QuestionRegistry::pending`], answer or cancel.
    pub fn questions(&self) -> &QuestionRegistry {
        &self.server.questions
    }

    /// The questions waiting for the learner, oldest first: learner-safe views only.
    pub fn pending_questions(&self) -> Vec<PendingQuestion> {
        self.server.questions.pending()
    }

    /// Answers question `id`. Fails when it is unknown, already settled, or does not answer the
    /// question that is on screen (a choice without a selection, an empty free answer).
    pub fn answer_question(&self, id: &str, answer: Answer) -> std::result::Result<(), AnswerError> {
        self.server.questions.answer(id, answer)
    }

    /// Cancels question `id` (the learner dismissed the dock).
    pub fn cancel_question(&self, id: &str) -> bool {
        self.server.questions.cancel(id)
    }

    /// Forgets a settled question.
    pub fn dismiss_question(&self, id: &str) -> bool {
        self.server.questions.dismiss(id)
    }

    /// Whether the server was started for HTTP (the app) or stdio (a child process).
    pub fn is_http(&self) -> bool {
        matches!(self.mode, Mode::Http)
    }

    /// Stops the server: cancels pending questions and joins the HTTP thread.
    pub fn stop(&mut self) {
        self.server.questions.close();
        if let Some(http) = &mut self.http {
            http.stop();
        }
    }
}

impl Drop for LarryMcp {
    fn drop(&mut self) {
        self.stop();
    }
}

fn build_server(config: &Config) -> Server {
    let mut server = Server::new(config.library_root.clone());
    server.ask_timeout = config.ask_timeout.unwrap_or(DEFAULT_ASK_TIMEOUT);
    server.learner = config.learner.clone();
    server
}
