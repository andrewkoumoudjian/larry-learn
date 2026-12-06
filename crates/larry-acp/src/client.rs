//! The synchronous facade the app talks to.
//!
//! [`AcpClient`] has no async surface at all: each method pushes a [`Command`] onto a channel,
//! waits for that command's reply with the provider's timeout, and returns. Events come out of the
//! [`std::sync::mpsc::Receiver<AcpEvent>`] handed out by [`AcpClient::spawn`].

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent_client_protocol::v1::schema::{
    ClientCapabilities, ContentBlock, Implementation, InitializeRequest, McpServer,
    PermissionOptionId, RequestId, RequestPermissionOutcome, SelectedPermissionOutcome, SessionId,
    SessionModeId,
};
use futures::channel::mpsc;

use crate::error::AcpError;
use crate::events::{AcpEvent, InitializeOutcome, PromptHandle, SessionMeta};
use crate::providers::ProviderSpec;
use crate::state::{ClosedReason, State};
use crate::worker::{Command, Reply, ReplySender, Shared};

/// How long a call waits by default; agents bootstrap slowly on a cold start (a plugin-heavy
/// `opencode acp` takes tens of seconds to build its instance before answering `session/new`).
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

/// How long [`AcpClient::shutdown`] waits for the agent to exit on its own before killing it.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Who is connecting: the name and version Larry reports to the agent in `initialize`.
#[derive(Debug, Clone)]
pub struct ClientInfo {
    /// The client's program name, as it appears in the agent's logs.
    pub name: String,
    /// The client's version.
    pub version: String,
    /// A human-readable title, when the agent shows one.
    pub title: Option<String>,
}

impl ClientInfo {
    /// Larry Learn, as an agent sees it.
    #[must_use]
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            title: None,
        }
    }

    /// Add the human-readable title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    fn implementation(&self) -> Implementation {
        let mut implementation = Implementation::new(self.name.clone(), self.version.clone());
        implementation.title = self.title.clone();
        implementation
    }
}

/// A connection to one agent process.
///
/// Dropping the client shuts the agent down.
pub struct AcpClient {
    commands: mpsc::UnboundedSender<Command>,
    shared: Arc<Shared>,
    child: Arc<Mutex<std::process::Child>>,
    stderr_tail: Arc<Mutex<String>>,
    timeout: Duration,
    turns: AtomicU64,
}

impl std::fmt::Debug for AcpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcpClient")
            .field("state", &self.state())
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl AcpClient {
    /// Spawn the provider's command and start the worker thread.
    ///
    /// The returned receiver is the app's only view of the agent's output; keep it and drain it.
    ///
    /// # Errors
    ///
    /// Returns [`AcpError::Spawn`] when the process cannot be started.
    pub fn spawn(
        spec: ProviderSpec,
        info: ClientInfo,
    ) -> Result<(Self, std::sync::mpsc::Receiver<AcpEvent>), AcpError> {
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        let shared = Arc::new(Shared::new(State::Starting, event_tx));

        let on_exit = {
            let shared = Arc::clone(&shared);
            move |code: Option<i32>, stderr_tail: String| {
                drop(shared.advance(crate::state::Transition::Closed {
                    reason: ClosedReason::Exited { code, stderr_tail },
                }));
            }
        };
        let spawned = crate::transport::spawn(&spec, on_exit)?;

        let (command_tx, command_rx) = mpsc::unbounded();
        let initialize = InitializeRequest::new(crate::ProtocolVersion::V1)
            .client_capabilities(default_capabilities())
            .client_info(info.implementation());
        crate::worker::start(
            spawned.reader,
            spawned.writer,
            command_rx,
            Arc::clone(&shared),
            initialize,
        );

        let client = Self {
            commands: command_tx,
            shared,
            child: spawned.child,
            stderr_tail: spawned.stderr_tail,
            timeout: spec.request_timeout,
            turns: AtomicU64::new(0),
        };
        Ok((client, event_rx))
    }

    /// Send `initialize` and return what the agent negotiated.
    ///
    /// # Errors
    ///
    /// [`AcpError::Phase`] if it was already answered, [`AcpError::Timeout`], or the transport error.
    pub fn initialize(&self) -> Result<InitializeOutcome, AcpError> {
        match self.call("initialize", |reply| Command::Initialize { reply })? {
            Reply::Initialized(outcome) => Ok(*outcome),
            _ => Err(unexpected("initialize")),
        }
    }

    /// Send `session/new` for `cwd` and make it the open session.
    ///
    /// # Errors
    ///
    /// [`AcpError::Phase`] before `initialize` or during a turn, [`AcpError::Timeout`], or the
    /// agent's refusal (for example `auth_required`).
    pub fn new_session(
        &self,
        cwd: impl Into<PathBuf>,
        mcp_servers: Vec<McpServer>,
    ) -> Result<SessionMeta, AcpError> {
        let cwd = cwd.into();
        match self.call("session/new", |reply| Command::NewSession {
            cwd,
            mcp_servers,
            reply,
        })? {
            Reply::Session(meta) => Ok(meta),
            _ => Err(unexpected("session/new")),
        }
    }

    /// Send `session/load`, which replays a session the agent still remembers.
    ///
    /// # Errors
    ///
    /// [`AcpError::Phase`] when the agent does not advertise `loadSession`, before `initialize`, or
    /// during a turn; [`AcpError::Timeout`]; or the agent's refusal.
    pub fn load_session(
        &self,
        session_id: impl Into<SessionId>,
        cwd: impl Into<PathBuf>,
        mcp_servers: Vec<McpServer>,
    ) -> Result<SessionMeta, AcpError> {
        let session_id = session_id.into();
        let cwd = cwd.into();
        match self.call("session/load", |reply| Command::LoadSession {
            session_id,
            cwd,
            mcp_servers,
            reply,
        })? {
            Reply::Session(meta) => Ok(meta),
            _ => Err(unexpected("session/load")),
        }
    }

    /// Send `session/prompt` and return at once; the [`StopReason`](crate::schema::StopReason)
    /// arrives as [`AcpEvent::PromptFinished`].
    ///
    /// # Errors
    ///
    /// [`AcpError::Phase`] with no session or while another turn runs, or [`AcpError::Timeout`] if
    /// the request cannot be written.
    pub fn prompt(
        &self,
        session_id: impl Into<SessionId>,
        prompt: Vec<ContentBlock>,
    ) -> Result<PromptHandle, AcpError> {
        let session_id = session_id.into();
        let turn = self.turns.fetch_add(1, Ordering::Relaxed) + 1;
        match self.call("session/prompt", |reply| Command::Prompt {
            session_id,
            prompt,
            turn,
            reply,
        })? {
            Reply::Prompt(handle) => Ok(handle),
            _ => Err(unexpected("session/prompt")),
        }
    }

    /// Send `session/cancel`, a notification, so the current turn ends with `Cancelled`.
    ///
    /// # Errors
    ///
    /// [`AcpError::Phase`] when the connection is closed, or [`AcpError::Timeout`].
    pub fn cancel(&self, session_id: impl Into<SessionId>) -> Result<(), AcpError> {
        let session_id = session_id.into();
        self.call("session/cancel", |reply| Command::Cancel {
            session_id,
            reply,
        })
        .map(|_| ())
    }

    /// Send `session/set_mode`.
    ///
    /// # Errors
    ///
    /// [`AcpError::Phase`] with no session, [`AcpError::Timeout`], or the agent's refusal.
    pub fn set_mode(
        &self,
        session_id: impl Into<SessionId>,
        mode_id: impl Into<SessionModeId>,
    ) -> Result<(), AcpError> {
        let session_id = session_id.into();
        let mode_id = mode_id.into();
        self.call("session/set_mode", |reply| Command::SetMode {
            session_id,
            mode_id,
            reply,
        })
        .map(|_| ())
    }

    /// Send `session/set_config_option` (model, reasoning effort, …).
    ///
    /// # Errors
    ///
    /// [`AcpError::Phase`] with no session, [`AcpError::Timeout`], or the agent's refusal.
    pub fn set_config_option(
        &self,
        session_id: impl Into<SessionId>,
        config_id: impl Into<agent_client_protocol::v1::schema::SessionConfigId>,
        value: agent_client_protocol::v1::schema::SessionConfigOptionValue,
    ) -> Result<(), AcpError> {
        let session_id = session_id.into();
        let config_id = config_id.into();
        self.call("session/set_config_option", |reply| {
            Command::SetConfigOption {
                session_id,
                config_id,
                value,
                reply,
            }
        })
        .map(|_| ())
    }

    /// Answer an agent's `session/request_permission`.
    ///
    /// # Errors
    ///
    /// [`AcpError::Transport`] when no request with that id is pending (it was already answered, or
    /// the agent withdrew it).
    pub fn respond_permission(
        &self,
        request_id: RequestId,
        outcome: RequestPermissionOutcome,
    ) -> Result<(), AcpError> {
        self.call("session/request_permission", |reply| {
            Command::RespondPermission {
                request_id,
                outcome,
                reply,
            }
        })
        .map(|_| ())
    }

    /// Allow a permission request by option id, the usual answer for an "allow" choice.
    ///
    /// # Errors
    ///
    /// As [`AcpClient::respond_permission`].
    pub fn allow(
        &self,
        request_id: RequestId,
        option_id: impl Into<PermissionOptionId>,
    ) -> Result<(), AcpError> {
        self.respond_permission(
            request_id,
            RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option_id)),
        )
    }

    /// Refuse a permission request.
    ///
    /// # Errors
    ///
    /// As [`AcpClient::respond_permission`].
    pub fn deny(&self, request_id: RequestId) -> Result<(), AcpError> {
        self.respond_permission(request_id, RequestPermissionOutcome::Cancelled)
    }

    /// The connection's phase right now.
    #[must_use]
    pub fn state(&self) -> State {
        self.shared.snapshot()
    }

    /// The stderr tail captured so far.
    #[must_use]
    pub fn stderr_tail(&self) -> String {
        self.stderr_tail
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    /// Stop the agent: ask the worker to end the connection, give the process a moment to exit,
    /// then kill it.
    pub fn shutdown(&self) {
        drop(self.commands.unbounded_send(Command::Shutdown));
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        while Instant::now() < deadline {
            if crate::transport::has_exited(&self.child) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        crate::transport::kill(&self.child);
    }

    /// The directory of the open session, for a caller that wants to read or write files there.
    #[must_use]
    pub fn session_cwd(&self) -> Option<PathBuf> {
        self.shared
            .with_state(|state| state.session().map(|session| session.cwd.clone()))
    }

    fn call(
        &self,
        what: &'static str,
        build: impl FnOnce(ReplySender) -> Command,
    ) -> Result<Reply, AcpError> {
        let (reply, answers) = std::sync::mpsc::channel();
        if self.commands.unbounded_send(build(reply)).is_err() {
            return Err(AcpError::WorkerGone);
        }
        match answers.recv_timeout(self.timeout) {
            Ok(outcome) => outcome,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(AcpError::Timeout {
                what,
                after: self.timeout,
            }),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(AcpError::WorkerGone),
        }
    }
}

impl Drop for AcpClient {
    fn drop(&mut self) {
        // The worker ends when its command sender closes; the child must not outlive us either way.
        drop(self.commands.unbounded_send(Command::Shutdown));
        crate::transport::kill(&self.child);
    }
}

fn unexpected(what: &'static str) -> AcpError {
    AcpError::Transport(format!("the worker answered {what} with a different reply"))
}

/// The capabilities Larry advertises: both file methods, no terminal.
fn default_capabilities() -> ClientCapabilities {
    ClientCapabilities::new()
        .fs(
            agent_client_protocol::v1::schema::FileSystemCapabilities::new()
                .read_text_file(true)
                .write_text_file(true),
        )
        .terminal(false)
}
