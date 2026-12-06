//! The connection's phases, as one explicit state machine.
//!
//! Every message this crate sends to an agent is produced here: a caller hands
//! [`step`] a [`Transition`], the machine either refuses it with a [`PhaseError`] or moves and
//! returns the [`Effect`]s to run. That is the whole point of the module — a prompt cannot be
//! written before a session exists, a second turn cannot start while one is in flight, and nothing
//! can be sent once the process has exited, because those states have no transition that produces
//! the effect.

use std::path::{Path, PathBuf};

use agent_client_protocol::v1::schema::{
    AgentCapabilities, ContentBlock, McpServer, RequestId, RequestPermissionOutcome,
    RequestPermissionRequest, SessionConfigId, SessionConfigOption, SessionConfigOptionValue,
    SessionId, SessionModeId, SessionModeState, SessionUpdate, StopReason,
};

use crate::error::PhaseError;
use crate::events::{AcpEvent, SessionMeta};

/// Why the connection stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClosedReason {
    /// The app asked to shut down; the child was told and reaped.
    Shutdown,
    /// The agent process exited.
    Exited {
        /// The exit code, absent when a signal ended it.
        code: Option<i32>,
        /// The captured tail of its stderr.
        stderr_tail: String,
    },
    /// The protocol failed and could not continue.
    Failed(String),
}

impl std::fmt::Display for ClosedReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Shutdown => write!(f, "shut down"),
            Self::Exited { code, .. } => match code {
                Some(code) => write!(f, "the agent exited with status {code}"),
                None => write!(f, "the agent exited"),
            },
            Self::Failed(detail) => write!(f, "the connection failed: {detail}"),
        }
    }
}

/// The open session: the agent's id, the directory it was opened for, and the state it reported.
#[derive(Debug, Clone)]
pub struct SessionState {
    /// The id every later call names.
    pub id: SessionId,
    /// The directory the session works in; file requests are confined to it.
    pub cwd: PathBuf,
    /// Modes the agent offers, with its current one.
    pub modes: Option<SessionModeState>,
    /// Config options (model, reasoning effort, …), when the agent exposes them.
    pub config_options: Option<Vec<SessionConfigOption>>,
}

impl SessionState {
    /// The session a `session/new` or `session/load` reply described.
    #[must_use]
    pub fn new(meta: SessionMeta) -> Self {
        Self {
            id: meta.session_id,
            cwd: meta.cwd,
            modes: meta.modes,
            config_options: meta.config_options,
        }
    }
}

/// Where the connection is. Each variant carries only what is true there.
#[derive(Debug, Clone)]
pub enum State {
    /// The process was spawned; `initialize` has not been sent.
    Starting,
    /// `initialize` is in flight.
    Initializing,
    /// The agent answered `initialize`; no session exists yet.
    Ready {
        /// What the agent said it can do.
        agent: AgentCapabilities,
    },
    /// A session is open and no turn is running.
    Session {
        /// What the agent said it can do.
        agent: AgentCapabilities,
        /// The open session.
        session: SessionState,
    },
    /// A prompt turn is running; its `stopReason` has not arrived.
    Prompting {
        /// What the agent said it can do.
        agent: AgentCapabilities,
        /// The session the turn belongs to.
        session: SessionState,
        /// The turn number the prompt handle reported.
        turn: u64,
    },
    /// Nothing more can be sent.
    Closed {
        /// Why.
        reason: ClosedReason,
    },
}

impl State {
    /// The open session, if there is one.
    #[must_use]
    pub fn session(&self) -> Option<&SessionState> {
        match self {
            Self::Session { session, .. } | Self::Prompting { session, .. } => Some(session),
            _ => None,
        }
    }

    /// The directory the session with this id works in, for file-request confinement.
    #[must_use]
    pub fn session_cwd(&self, session_id: &SessionId) -> Option<&Path> {
        self.session()
            .filter(|session| &session.id == session_id)
            .map(|session| session.cwd.as_path())
    }

    /// Whether the connection is closed.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        matches!(self, Self::Closed { .. })
    }

    /// The phase's name, for logs and status lines.
    #[must_use]
    pub fn phase(&self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Initializing => "initializing",
            Self::Ready { .. } => "ready",
            Self::Session { .. } => "session",
            Self::Prompting { .. } => "prompting",
            Self::Closed { .. } => "closed",
        }
    }
}

/// Something the app asked for, or something the agent reported.
///
/// Callers never write to the agent directly: they describe the intent, and [`step`] decides.
#[derive(Debug, Clone)]
pub enum Transition {
    /// The app wants `initialize` sent.
    InitializeRequested,
    /// The agent answered `initialize`.
    Initialized {
        /// What it can do. Boxed because the capability tree is over a kilobyte and this
        /// transition happens once per connection.
        agent: Box<AgentCapabilities>,
    },
    /// `initialize` failed; the connection cannot continue.
    InitializeFailed {
        /// The SDK's or the transport's words.
        detail: String,
    },
    /// The app wants a new session.
    NewSessionRequested {
        /// The directory the session works in.
        cwd: PathBuf,
        /// MCP servers to pass to the agent.
        mcp_servers: Vec<McpServer>,
    },
    /// The app wants an existing session replayed with `session/load`.
    LoadSessionRequested {
        /// The session to load.
        session_id: SessionId,
        /// The directory that session works in.
        cwd: PathBuf,
        /// MCP servers to pass to the agent.
        mcp_servers: Vec<McpServer>,
    },
    /// The agent created or loaded a session.
    SessionOpened(SessionMeta),
    /// The session call failed.
    SessionFailed {
        /// The SDK's or the agent's words.
        detail: String,
    },
    /// The app wants a prompt turn.
    PromptRequested {
        /// The session to prompt.
        session_id: SessionId,
        /// The user's content blocks.
        prompt: Vec<ContentBlock>,
        /// The turn number the facade allocated.
        turn: u64,
    },
    /// The turn ended with a stop reason.
    PromptSettled {
        /// Why.
        stop_reason: StopReason,
    },
    /// The turn failed before a response arrived.
    PromptFailed {
        /// The SDK's or the transport's words.
        detail: String,
    },
    /// The app wants `session/cancel` sent.
    CancelRequested {
        /// The session to cancel.
        session_id: SessionId,
    },
    /// The app wants `session/set_mode` sent.
    SetModeRequested {
        /// The session whose mode changes.
        session_id: SessionId,
        /// The mode to switch to.
        mode_id: SessionModeId,
    },
    /// The agent confirmed `session/set_mode`.
    ModeChanged {
        /// The session whose mode changed.
        session_id: SessionId,
        /// The mode now in force.
        mode_id: SessionModeId,
    },
    /// The app wants `session/set_config_option` sent.
    SetConfigOptionRequested {
        /// The session whose option changes.
        session_id: SessionId,
        /// The option id.
        config_id: SessionConfigId,
        /// The new value.
        value: SessionConfigOptionValue,
    },
    /// The agent reported new config options (the reply to `session/set_config_option`).
    ConfigOptionsChanged {
        /// The session whose options changed.
        session_id: SessionId,
        /// The options now in force.
        options: Vec<SessionConfigOption>,
    },
    /// The agent asked permission for a tool call.
    PermissionRequested {
        /// The agent's request id, which the answer repeats.
        request_id: RequestId,
        /// What it asks for.
        request: RequestPermissionRequest,
    },
    /// The app answered a permission request.
    PermissionAnswered {
        /// The agent's request id.
        request_id: RequestId,
        /// The choice.
        outcome: RequestPermissionOutcome,
    },
    /// The agent sent a `session/update`.
    Update {
        /// The session it belongs to.
        session_id: SessionId,
        /// The update.
        update: SessionUpdate,
    },
    /// The connection stops.
    Closed {
        /// Why.
        reason: ClosedReason,
    },
}

/// What [`step`] decided has to happen.
///
/// `Emit` is applied wherever the event channel lives; the request variants are the SDK calls the
/// worker performs (awaiting the reply for all but [`Effect::Prompt`], which is spawned so that
/// `session/cancel` can still be written while the turn runs).
#[derive(Debug, Clone)]
#[expect(
    clippy::large_enum_variant,
    reason = "Emit is the streaming path: boxing every message chunk would allocate per token, and the other variants are moved once per call"
)]
pub enum Effect {
    /// Publish an event to the app.
    Emit(AcpEvent),
    /// Send `initialize`.
    Initialize,
    /// Send `session/new`.
    NewSession {
        /// The directory the session works in.
        cwd: PathBuf,
        /// MCP servers to pass to the agent.
        mcp_servers: Vec<McpServer>,
    },
    /// Send `session/load`.
    LoadSession {
        /// The session to load.
        session_id: SessionId,
        /// The directory that session works in.
        cwd: PathBuf,
        /// MCP servers to pass to the agent.
        mcp_servers: Vec<McpServer>,
    },
    /// Send `session/prompt` and await its `stopReason` in a spawned task.
    Prompt {
        /// The session to prompt.
        session_id: SessionId,
        /// The user's content blocks.
        prompt: Vec<ContentBlock>,
        /// The turn number.
        turn: u64,
    },
    /// Send `session/cancel`.
    Cancel {
        /// The session to cancel.
        session_id: SessionId,
    },
    /// Send `session/set_mode`.
    SetMode {
        /// The session whose mode changes.
        session_id: SessionId,
        /// The mode to switch to.
        mode_id: SessionModeId,
    },
    /// Send `session/set_config_option`.
    SetConfigOption {
        /// The session whose option changes.
        session_id: SessionId,
        /// The option id.
        config_id: SessionConfigId,
        /// The new value.
        value: SessionConfigOptionValue,
    },
    /// Answer the agent's `session/request_permission`.
    RespondPermission {
        /// The agent's request id.
        request_id: RequestId,
        /// The choice.
        outcome: RequestPermissionOutcome,
    },
}

/// Move the machine, or refuse.
///
/// # Errors
///
/// Returns the [`PhaseError`] that names why this call cannot happen now.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per transition is the readable shape for a state machine"
)]
pub fn step(state: &mut State, transition: Transition) -> Result<Vec<Effect>, PhaseError> {
    if let State::Closed { reason } = state {
        // Closing twice is harmless; anything else is a call into a dead connection.
        return match transition {
            Transition::Closed { .. } => Ok(Vec::new()),
            _ => Err(PhaseError::Closed(reason.clone())),
        };
    }

    match transition {
        Transition::InitializeRequested => match state {
            State::Starting => {
                *state = State::Initializing;
                Ok(vec![Effect::Initialize])
            }
            _ => Err(PhaseError::AlreadyInitialized),
        },
        Transition::Initialized { agent } => match state {
            State::Initializing => {
                *state = State::Ready { agent: *agent };
                Ok(Vec::new())
            }
            _ => Err(PhaseError::AlreadyInitialized),
        },
        Transition::InitializeFailed { detail } => {
            let reason = ClosedReason::Failed(detail.clone());
            *state = State::Closed {
                reason: reason.clone(),
            };
            Ok(vec![Effect::Emit(AcpEvent::ProtocolError { detail })])
        }
        Transition::NewSessionRequested { cwd, mcp_servers } => match state {
            State::Ready { .. } | State::Session { .. } => {
                Ok(vec![Effect::NewSession { cwd, mcp_servers }])
            }
            State::Starting | State::Initializing => Err(PhaseError::NotInitialized),
            State::Prompting { .. } => Err(PhaseError::PromptInFlight),
            State::Closed { reason } => Err(PhaseError::Closed(reason.clone())),
        },
        Transition::LoadSessionRequested {
            session_id,
            cwd,
            mcp_servers,
        } => match state {
            State::Ready { agent }
            | State::Session { agent, .. }
            | State::Prompting { agent, .. } => {
                if !agent.load_session {
                    return Err(PhaseError::Unsupported {
                        what: "session/load",
                    });
                }
                if let State::Prompting { .. } = state {
                    return Err(PhaseError::PromptInFlight);
                }
                Ok(vec![Effect::LoadSession {
                    session_id,
                    cwd,
                    mcp_servers,
                }])
            }
            State::Starting | State::Initializing => Err(PhaseError::NotInitialized),
            State::Closed { reason } => Err(PhaseError::Closed(reason.clone())),
        },
        Transition::SessionOpened(meta) => match state {
            State::Ready { agent } | State::Session { agent, .. } => {
                let agent = agent.clone();
                *state = State::Session {
                    agent,
                    session: SessionState::new(meta),
                };
                Ok(Vec::new())
            }
            State::Starting | State::Initializing => Err(PhaseError::NotInitialized),
            State::Prompting { .. } => Err(PhaseError::PromptInFlight),
            State::Closed { reason } => Err(PhaseError::Closed(reason.clone())),
        },
        Transition::SessionFailed { detail } => {
            Ok(vec![Effect::Emit(AcpEvent::ProtocolError { detail })])
        }
        Transition::PromptRequested {
            session_id,
            prompt,
            turn,
        } => match state {
            State::Session { agent, session } => {
                guard_session(&session_id, session)?;
                let agent = agent.clone();
                let session = session.clone();
                *state = State::Prompting {
                    agent,
                    session,
                    turn,
                };
                Ok(vec![Effect::Prompt {
                    session_id,
                    prompt,
                    turn,
                }])
            }
            State::Ready { .. } | State::Starting | State::Initializing => {
                Err(PhaseError::NoSession)
            }
            State::Prompting { .. } => Err(PhaseError::PromptInFlight),
            State::Closed { reason } => Err(PhaseError::Closed(reason.clone())),
        },
        Transition::PromptSettled { stop_reason } => match state {
            State::Prompting {
                agent,
                session,
                turn,
            } => {
                let event = AcpEvent::PromptFinished {
                    session_id: session.id.clone(),
                    turn: *turn,
                    stop_reason,
                };
                let agent = agent.clone();
                let session = session.clone();
                *state = State::Session { agent, session };
                Ok(vec![Effect::Emit(event)])
            }
            State::Session { .. } => Err(PhaseError::NoPromptInFlight),
            State::Starting | State::Initializing | State::Ready { .. } => {
                Err(PhaseError::NoSession)
            }
            State::Closed { reason } => Err(PhaseError::Closed(reason.clone())),
        },
        Transition::PromptFailed { detail } => {
            if let State::Prompting { agent, session, .. } = state {
                let agent = agent.clone();
                let session = session.clone();
                *state = State::Session { agent, session };
            }
            Ok(vec![Effect::Emit(AcpEvent::ProtocolError { detail })])
        }
        Transition::CancelRequested { session_id } => match state {
            State::Prompting { session, .. } => {
                guard_session(&session_id, session)?;
                Ok(vec![Effect::Cancel { session_id }])
            }
            // Nothing is running, so there is nothing to cancel.
            _ => Ok(Vec::new()),
        },
        Transition::SetModeRequested {
            session_id,
            mode_id,
        } => {
            session_mut(state, &session_id)?;
            Ok(vec![Effect::SetMode {
                session_id,
                mode_id,
            }])
        }
        Transition::ModeChanged {
            session_id,
            mode_id,
        } => {
            if let Ok(current) = session_mut(state, &session_id)
                && let Some(modes) = current.modes.as_mut()
            {
                modes.current_mode_id = mode_id;
            }
            Ok(Vec::new())
        }
        Transition::SetConfigOptionRequested {
            session_id,
            config_id,
            value,
        } => {
            session_mut(state, &session_id)?;
            Ok(vec![Effect::SetConfigOption {
                session_id,
                config_id,
                value,
            }])
        }
        Transition::ConfigOptionsChanged {
            session_id,
            options,
        } => {
            if let Some(session) = session_mut_current(state) {
                session.config_options = Some(options.clone());
            }
            Ok(vec![Effect::Emit(AcpEvent::SessionUpdate {
                session_id,
                update: SessionUpdate::ConfigOptionUpdate(
                    agent_client_protocol::v1::schema::ConfigOptionUpdate::new(options),
                ),
            })])
        }
        Transition::PermissionRequested { request_id, request } => Ok(vec![Effect::Emit(
            AcpEvent::PermissionRequest {
                request_id,
                request,
            },
        )]),
        Transition::PermissionAnswered {
            request_id,
            outcome,
        } => Ok(vec![Effect::RespondPermission {
            request_id,
            outcome,
        }]),
        Transition::Update { session_id, update } => {
            match &update {
                SessionUpdate::CurrentModeUpdate(current) => {
                    if let Some(session) = session_mut_current(state)
                        && let Some(modes) = session.modes.as_mut()
                    {
                        modes.current_mode_id = current.current_mode_id.clone();
                    }
                }
                SessionUpdate::ConfigOptionUpdate(changed) => {
                    if let Some(session) = session_mut_current(state) {
                        session.config_options = Some(changed.config_options.clone());
                    }
                }
                _ => {}
            }
            Ok(vec![Effect::Emit(AcpEvent::SessionUpdate {
                session_id,
                update,
            })])
        }
        Transition::Closed { reason } => {
            let event = match &reason {
                ClosedReason::Exited { code, stderr_tail } => Some(AcpEvent::ProcessExited {
                    code: *code,
                    stderr_tail: stderr_tail.clone(),
                }),
                ClosedReason::Shutdown | ClosedReason::Failed(_) => None,
            };
            *state = State::Closed { reason };
            Ok(event.map(Effect::Emit).into_iter().collect())
        }
    }
}

fn guard_session(asked: &SessionId, session: &SessionState) -> Result<(), PhaseError> {
    if &session.id == asked {
        Ok(())
    } else {
        Err(PhaseError::SessionMismatch {
            expected: session.id.0.to_string(),
            asked: asked.0.to_string(),
        })
    }
}

/// The session a session-scoped transition names, for the transitions that only need the id
/// check and no phase change.
fn session_mut<'a>(state: &'a mut State, asked: &SessionId) -> Result<&'a mut SessionState, PhaseError> {
    match state {
        State::Session { session, .. } | State::Prompting { session, .. } => {
            guard_session(asked, session)?;
            Ok(session)
        }
        State::Starting | State::Initializing | State::Ready { .. } | State::Closed { .. } => {
            Err(PhaseError::NoSession)
        }
    }
}

/// The open session, whatever phase it is in.
fn session_mut_current(state: &mut State) -> Option<&mut SessionState> {
    match state {
        State::Session { session, .. } | State::Prompting { session, .. } => Some(session),
        _ => None,
    }
}
