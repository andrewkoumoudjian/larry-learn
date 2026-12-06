//! The worker: one thread that owns the SDK connection and the state machine.
//!
//! Everything async about Larry's ACP client lives here. The thread builds the SDK connection over
//! the agent's pipes, registers the client-side handlers (session updates, file requests, permission
//! requests) and then runs the command loop, all driven by a single-threaded
//! [`futures::executor::LocalPool`]. Commands arrive as [`Command`] values, replies leave through
//! their own channel, and events leave through [`Shared::emit`].
//!
//! The state machine is consulted before every send: [`handle`] asks [`Shared::advance`] for the
//! effects of a transition and runs them, so the SDK never sees a call the protocol would refuse.

use std::sync::{Arc, Mutex};

use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, InitializeRequest, LoadSessionRequest, McpServer,
    NewSessionRequest, PromptRequest, ReadTextFileRequest, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SessionConfigOptionValue, SessionId,
    SessionModeId, SessionNotification, SetSessionConfigOptionRequest, SetSessionModeRequest,
    WriteTextFileRequest,
};
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::{Agent, ByteStreams, Client, Error as SdkError, Responder, V1};
use futures::channel::{mpsc, oneshot};
use futures::executor::LocalPool;
use futures::StreamExt;

use crate::error::{AcpError, PhaseError};
use crate::events::{AcpEvent, InitializeOutcome, PromptHandle, SessionMeta};
use crate::pipes::{ChannelReader, ChannelWriter};
use crate::state::{Effect, State, Transition, step};

/// The reply to one command.
pub(crate) enum Reply {
    /// Nothing to return.
    Done,
    /// `initialize` was answered.
    Initialized(Box<InitializeOutcome>),
    /// A session was created or loaded.
    Session(SessionMeta),
    /// A prompt turn was written; its stop reason comes later as an event.
    Prompt(PromptHandle),
}

/// What the app asks the worker to do.
pub(crate) enum Command {
    /// Send `initialize`.
    Initialize { reply: ReplySender },
    /// Send `session/new`.
    NewSession {
        cwd: std::path::PathBuf,
        mcp_servers: Vec<McpServer>,
        reply: ReplySender,
    },
    /// Send `session/load`.
    LoadSession {
        session_id: SessionId,
        cwd: std::path::PathBuf,
        mcp_servers: Vec<McpServer>,
        reply: ReplySender,
    },
    /// Send `session/prompt`.
    Prompt {
        session_id: SessionId,
        prompt: Vec<ContentBlock>,
        turn: u64,
        reply: ReplySender,
    },
    /// Send `session/cancel`.
    Cancel {
        session_id: SessionId,
        reply: ReplySender,
    },
    /// Send `session/set_mode`.
    SetMode {
        session_id: SessionId,
        mode_id: SessionModeId,
        reply: ReplySender,
    },
    /// Send `session/set_config_option`.
    SetConfigOption {
        session_id: SessionId,
        config_id: agent_client_protocol::v1::schema::SessionConfigId,
        value: SessionConfigOptionValue,
        reply: ReplySender,
    },
    /// Answer a pending `session/request_permission`.
    RespondPermission {
        request_id: agent_client_protocol::v1::schema::RequestId,
        outcome: RequestPermissionOutcome,
        reply: ReplySender,
    },
    /// Stop the command loop and let the connection end.
    Shutdown,
}

/// One command's reply slot.
pub(crate) type ReplySender = std::sync::mpsc::Sender<Result<Reply, AcpError>>;

/// What the worker and the app's facade share: the phase, the event channel, the pending
/// permission requests.
pub(crate) struct Shared {
    state: Mutex<State>,
    events: std::sync::mpsc::Sender<AcpEvent>,
    permissions: Mutex<Vec<(agent_client_protocol::v1::schema::RequestId, oneshot::Sender<RequestPermissionOutcome>)>>,
}

impl Shared {
    pub(crate) fn new(state: State, events: std::sync::mpsc::Sender<AcpEvent>) -> Self {
        Self {
            state: Mutex::new(state),
            events,
            permissions: Mutex::new(Vec::new()),
        }
    }

    /// A copy of the current phase, for the app.
    pub(crate) fn snapshot(&self) -> State {
        lock(&self.state).clone()
    }

    /// Run something against the phase under the lock.
    pub(crate) fn with_state<R>(&self, read: impl FnOnce(&State) -> R) -> R {
        read(&lock(&self.state))
    }

    /// Publish one event; a dropped receiver is not an error, the app simply stopped listening.
    pub(crate) fn emit(&self, event: AcpEvent) {
        drop(self.events.send(event));
    }

    /// Move the machine and apply the events it emits, handing back the effects still to run.
    pub(crate) fn advance(&self, transition: Transition) -> Result<Vec<Effect>, PhaseError> {
        let effects = {
            let mut state = lock(&self.state);
            step(&mut state, transition)?
        };
        let mut pending = Vec::new();
        for effect in effects {
            match effect {
                Effect::Emit(event) => self.emit(event),
                other => pending.push(other),
            }
        }
        Ok(pending)
    }

    fn add_permission(
        &self,
        request_id: agent_client_protocol::v1::schema::RequestId,
        sender: oneshot::Sender<RequestPermissionOutcome>,
    ) {
        lock(&self.permissions).push((request_id, sender));
    }

    fn take_permission(
        &self,
        request_id: &agent_client_protocol::v1::schema::RequestId,
    ) -> Option<oneshot::Sender<RequestPermissionOutcome>> {
        let mut permissions = lock(&self.permissions);
        permissions
            .iter()
            .position(|(id, _)| id == request_id)
            .map(|index| permissions.remove(index).1)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Start the worker thread: the connection, its handlers, and the command loop.
pub(crate) fn start(
    reader: ChannelReader,
    writer: ChannelWriter,
    commands: mpsc::UnboundedReceiver<Command>,
    shared: Arc<Shared>,
    init: InitializeRequest,
) {
    drop(
        std::thread::Builder::new()
            .name("larry-acp-worker".into())
            .spawn(move || run(reader, writer, commands, shared, init)),
    );
}

fn run(
    reader: ChannelReader,
    writer: ChannelWriter,
    commands: mpsc::UnboundedReceiver<Command>,
    shared: Arc<Shared>,
    init: InitializeRequest,
) {
    let updates = Arc::clone(&shared);
    let reads = Arc::clone(&shared);
    let writes = Arc::clone(&shared);
    let permissions = Arc::clone(&shared);
    let loop_shared = Arc::clone(&shared);

    let connection = Client
        .v1()
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                ignore(updates.advance(Transition::Update {
                    session_id: notification.session_id,
                    update: notification.update,
                }));
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: ReadTextFileRequest, responder: Responder<_, V1>, _cx| {
                let cwd = reads.with_state(|state| {
                    state
                        .session_cwd(&request.session_id)
                        .map(std::path::Path::to_path_buf)
                });
                let result = match cwd {
                    Some(cwd) => crate::fsguard::read_text_file(&cwd, &request),
                    None => Err(format!("unknown session: {}", request.session_id)),
                };
                match result {
                    Ok(response) => responder.respond(response)?,
                    Err(detail) => responder.respond_with_error(jsonrpc_error(detail))?,
                }
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: WriteTextFileRequest, responder: Responder<_, V1>, _cx| {
                let cwd = writes.with_state(|state| {
                    state
                        .session_cwd(&request.session_id)
                        .map(std::path::Path::to_path_buf)
                });
                let result = match cwd {
                    Some(cwd) => crate::fsguard::write_text_file(&cwd, &request),
                    None => Err(format!("unknown session: {}", request.session_id)),
                };
                match result {
                    Ok(response) => responder.respond(response)?,
                    Err(detail) => responder.respond_with_error(jsonrpc_error(detail))?,
                }
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder: Responder<_, V1>, cx: ConnectionTo<Agent>| {
                let request_id = responder.id().clone();
                let (sender, decision) = oneshot::channel();
                permissions.add_permission(request_id.clone(), sender);
                ignore(permissions.advance(Transition::PermissionRequested {
                    request_id,
                    request,
                }));
                // The app answers from its own thread; this task waits for it and replies, so the
                // dispatch loop keeps serving updates in the meantime.
                cx.spawn(async move {
                    let outcome = decision.await.unwrap_or(RequestPermissionOutcome::Cancelled);
                    responder.respond(RequestPermissionResponse::new(outcome))?;
                    Ok(())
                })?;
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        );

    let mut pool = LocalPool::new();
    let outcome = pool.run_until(connection.connect_with(
        ByteStreams::new(writer, reader),
        move |cx: ConnectionTo<Agent>| async move {
            command_loop(cx, commands, loop_shared.clone(), init).await;
            Ok(())
        },
    ));
    if let Err(error) = outcome {
        let detail = error.to_string();
        ignore(shared.advance(Transition::Closed {
            reason: crate::state::ClosedReason::Failed(detail.clone()),
        }));
        shared.emit(AcpEvent::ProtocolError { detail });
    }
}

/// Serve commands until shutdown or until the app drops the sender.
async fn command_loop(
    cx: ConnectionTo<Agent>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    shared: Arc<Shared>,
    init: InitializeRequest,
) {
    while let Some(command) = commands.next().await {
        if !handle(&cx, command, &shared, &init).await {
            break;
        }
    }
}

/// Run one command. Returns false when the loop should stop.
async fn handle(
    cx: &ConnectionTo<Agent>,
    command: Command,
    shared: &Arc<Shared>,
    init: &InitializeRequest,
) -> bool {
    let (transition, reply) = match command {
        Command::Initialize { reply } => (Transition::InitializeRequested, reply),
        Command::NewSession {
            cwd,
            mcp_servers,
            reply,
        } => (
            Transition::NewSessionRequested { cwd, mcp_servers },
            reply,
        ),
        Command::LoadSession {
            session_id,
            cwd,
            mcp_servers,
            reply,
        } => (
            Transition::LoadSessionRequested {
                session_id,
                cwd,
                mcp_servers,
            },
            reply,
        ),
        Command::Prompt {
            session_id,
            prompt,
            turn,
            reply,
        } => (
            Transition::PromptRequested {
                session_id,
                prompt,
                turn,
            },
            reply,
        ),
        Command::Cancel { session_id, reply } => (Transition::CancelRequested { session_id }, reply),
        Command::SetMode {
            session_id,
            mode_id,
            reply,
        } => (
            Transition::SetModeRequested {
                session_id,
                mode_id,
            },
            reply,
        ),
        Command::SetConfigOption {
            session_id,
            config_id,
            value,
            reply,
        } => (
            Transition::SetConfigOptionRequested {
                session_id,
                config_id,
                value,
            },
            reply,
        ),
        Command::RespondPermission {
            request_id,
            outcome,
            reply,
        } => (
            Transition::PermissionAnswered {
                request_id,
                outcome,
            },
            reply,
        ),
        Command::Shutdown => return false,
    };

    let effects = match shared.advance(transition) {
        Ok(effects) => effects,
        Err(phase) => {
            drop(reply.send(Err(AcpError::Phase(phase))));
            return true;
        }
    };
    let has_slow_rpc = effects.iter().any(|effect| {
        matches!(
            effect,
            Effect::Initialize
                | Effect::NewSession { .. }
                | Effect::LoadSession { .. }
                | Effect::SetMode { .. }
                | Effect::SetConfigOption { .. }
        )
    });
    if has_slow_rpc {
        // Spawn slow RPCs onto the connection executor so `command_loop` stays responsive to
        // `Cancel`, `RespondPermission`, and `Shutdown` while a 180 s request is in flight.
        let cx_task = cx.clone();
        let shared_task = Arc::clone(shared);
        let init_task = init.clone();
        let spawned = cx.spawn(async move {
            let mut outcome = Ok(Reply::Done);
            for effect in effects {
                outcome = perform(&cx_task, effect, &shared_task, &init_task).await;
                if outcome.is_err() {
                    break;
                }
            }
            drop(reply.send(outcome));
            Ok(())
        });
        if let Err(error) = spawned {
            // Connection already closed.
            drop(error);
        }
        return true;
    }
    let mut outcome = Ok(Reply::Done);
    for effect in effects {
        outcome = perform(cx, effect, shared, init).await;
        if outcome.is_err() {
            break;
        }
    }
    drop(reply.send(outcome));
    true
}

/// Perform the SDK call an effect asks for, and step the machine when it settles.
async fn perform(
    cx: &ConnectionTo<Agent>,
    effect: Effect,
    shared: &Arc<Shared>,
    init: &InitializeRequest,
) -> Result<Reply, AcpError> {
    match effect {
        Effect::Emit(event) => {
            shared.emit(event);
            Ok(Reply::Done)
        }
        Effect::Initialize => {
            let response = match cx.send_request(init.clone()).block_task().await {
                Ok(response) => response,
                Err(error) => {
                    let detail = error.to_string();
                    ignore(shared.advance(Transition::InitializeFailed {
                        detail: detail.clone(),
                    }));
                    return Err(AcpError::Transport(detail));
                }
            };
            let protocol_version = response.protocol_version;
            if protocol_version != crate::ProtocolVersion::V1 {
                let detail = format!(
                    "the agent answered protocol version {protocol_version}; this client speaks 1"
                );
                ignore(shared.advance(Transition::InitializeFailed {
                    detail: detail.clone(),
                }));
                return Err(AcpError::Transport(detail));
            }
            let outcome = InitializeOutcome {
                protocol_version,
                agent_capabilities: response.agent_capabilities.clone(),
                agent_info: response.agent_info.clone(),
                auth_methods: response.auth_methods.clone(),
            };
            ignore(shared.advance(Transition::Initialized {
                agent: Box::new(response.agent_capabilities),
            }));
            Ok(Reply::Initialized(Box::new(outcome)))
        }
        Effect::NewSession { cwd, mcp_servers } => {
            let request = NewSessionRequest::new(cwd.clone()).mcp_servers(mcp_servers);
            match cx.send_request(request).block_task().await {
                Ok(response) => {
                    let meta = SessionMeta {
                        session_id: response.session_id,
                        cwd,
                        modes: response.modes,
                        config_options: response.config_options,
                    };
                    ignore(shared.advance(Transition::SessionOpened(meta.clone())));
                    Ok(Reply::Session(meta))
                }
                Err(error) => fail_session(shared, "session/new", &error),
            }
        }
        Effect::LoadSession {
            session_id,
            cwd,
            mcp_servers,
        } => {
            let request = LoadSessionRequest::new(session_id.clone(), cwd.clone())
                .mcp_servers(mcp_servers);
            match cx.send_request(request).block_task().await {
                Ok(response) => {
                    let meta = SessionMeta {
                        // `session/load` answers without repeating the id: it is the one asked for.
                        session_id,
                        cwd,
                        modes: response.modes,
                        config_options: response.config_options,
                    };
                    ignore(shared.advance(Transition::SessionOpened(meta.clone())));
                    Ok(Reply::Session(meta))
                }
                Err(error) => fail_session(shared, "session/load", &error),
            }
        }
        Effect::Prompt {
            session_id,
            prompt,
            turn,
        } => {
            let sent = cx.send_request(PromptRequest::new(session_id.clone(), prompt));
            let request_id = sent.id().clone();
            let settled = Arc::clone(shared);
            let spawned = cx.spawn(async move {
                match sent.block_task().await {
                    Ok(response) => {
                        ignore(settled.advance(Transition::PromptSettled {
                            stop_reason: response.stop_reason,
                        }));
                    }
                    Err(error) => {
                        ignore(settled.advance(Transition::PromptFailed {
                            detail: error.to_string(),
                        }));
                    }
                }
                Ok(())
            });
            if let Err(error) = spawned {
                ignore(shared.advance(Transition::PromptFailed {
                    detail: error.to_string(),
                }));
                return Err(AcpError::Transport(error.to_string()));
            }
            Ok(Reply::Prompt(PromptHandle {
                session_id,
                turn,
                request_id,
            }))
        }
        Effect::Cancel { session_id } => {
            cx.send_notification(CancelNotification::new(session_id))
                .map_err(sdk_failure)?;
            Ok(Reply::Done)
        }
        Effect::SetMode {
            session_id,
            mode_id,
        } => {
            cx.send_request(SetSessionModeRequest::new(session_id.clone(), mode_id.clone()))
                .block_task()
                .await
                .map_err(sdk_failure)?;
            ignore(shared.advance(Transition::ModeChanged {
                session_id,
                mode_id,
            }));
            Ok(Reply::Done)
        }
        Effect::SetConfigOption {
            session_id,
            config_id,
            value,
        } => {
            let response = cx
                .send_request(SetSessionConfigOptionRequest::new(
                    session_id.clone(),
                    config_id,
                    value,
                ))
                .block_task()
                .await
                .map_err(sdk_failure)?;
            let effects = shared.advance(Transition::ConfigOptionsChanged {
                session_id,
                options: response.config_options,
            });
            if let Ok(emitted) = effects {
                for effect in emitted {
                    if let Effect::Emit(event) = effect {
                        shared.emit(event);
                    }
                }
            }
            Ok(Reply::Done)
        }
        Effect::RespondPermission {
            request_id,
            outcome,
        } => match shared.take_permission(&request_id) {
            Some(decision) => {
                drop(decision.send(outcome));
                Ok(Reply::Done)
            }
            None => Err(AcpError::Transport(format!(
                "no permission request is pending for id {request_id}"
            ))),
        },
    }
}

fn fail_session(
    shared: &Arc<Shared>,
    method: &str,
    error: &SdkError,
) -> Result<Reply, AcpError> {
    let detail = format!("{method} failed: {error}");
    ignore(shared.advance(Transition::SessionFailed {
        detail: detail.clone(),
    }));
    Err(AcpError::Transport(detail))
}

fn sdk_failure(error: SdkError) -> AcpError {
    AcpError::Transport(error.to_string())
}

fn jsonrpc_error(detail: String) -> SdkError {
    SdkError::new(agent_client_protocol::ErrorCode::INVALID_PARAMS, detail)
}

fn ignore(result: Result<Vec<Effect>, PhaseError>) {
    if let Err(phase) = result {
        // A phase error here means the connection is already closed; nothing to do.
        drop(phase);
    }
}
