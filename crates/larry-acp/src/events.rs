//! What the agent tells the app.
//!
//! One enum, one channel: the app reads [`AcpEvent`] values and never touches the SDK. Every
//! `session/update` variant the protocol defines reaches the app as
//! [`AcpEvent::SessionUpdate`] carrying the typed [`SessionUpdate`] — including
//! `agent_message_chunk`, `user_message_chunk`, `agent_thought_chunk`, `tool_call`,
//! `tool_call_update`, `plan`, `available_commands_update`, `current_mode_update` and
//! `config_option_update`. Wrapping the schema enum rather than re-declaring its variants keeps
//! the coverage exact as the schema grows.

use agent_client_protocol::v1::schema::{
    AgentCapabilities, AuthMethod, Implementation, RequestPermissionRequest, SessionConfigOption,
    SessionId, SessionModeState, SessionUpdate, StopReason,
};
use agent_client_protocol::v1::schema::RequestId;

/// Everything the connection reports to the app.
#[derive(Debug, Clone)]
pub enum AcpEvent {
    /// One `session/update` notification. The variant inside [`SessionUpdate`] says what changed;
    /// see [`update_kind`] for its wire name.
    SessionUpdate {
        /// The session the update belongs to.
        session_id: SessionId,
        /// The update itself, untouched by this crate.
        update: SessionUpdate,
    },
    /// The agent asked permission for a tool call. Answer it with
    /// [`AcpClient::respond_permission`](crate::AcpClient::respond_permission) using this
    /// `request_id`; the turn stays blocked until the answer arrives.
    PermissionRequest {
        /// The agent's request id, which the answer must repeat.
        request_id: RequestId,
        /// The tool call and the options the agent offers.
        request: RequestPermissionRequest,
    },
    /// The prompt turn ended. This is the only event that carries a [`StopReason`].
    PromptFinished {
        /// The session the turn belonged to.
        session_id: SessionId,
        /// The turn number the prompt handle returned.
        turn: u64,
        /// Why the turn ended.
        stop_reason: StopReason,
    },
    /// The agent process is gone: an exit code when the platform has one, plus the last lines it
    /// wrote to stderr (trimmed to a bounded tail).
    ProcessExited {
        /// The exit code, absent when a signal ended the process.
        code: Option<i32>,
        /// The captured tail of the agent's stderr.
        stderr_tail: String,
    },
    /// The protocol broke: an unreadable reply, a refused request, a transport failure. The
    /// connection stays usable unless the transport itself closed.
    ProtocolError {
        /// What went wrong, in the SDK's or this crate's words.
        detail: String,
    },
}

impl AcpEvent {
    /// A short name for the event's variant, for logs and the smoke example.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::SessionUpdate { update, .. } => update_kind(update),
            Self::PermissionRequest { .. } => "permission_request",
            Self::PromptFinished { .. } => "prompt_finished",
            Self::ProcessExited { .. } => "process_exited",
            Self::ProtocolError { .. } => "protocol_error",
        }
    }
}

/// The `sessionUpdate` wire name of an update, or `"unknown"` for a variant newer than this crate.
#[must_use]
pub fn update_kind(update: &SessionUpdate) -> &'static str {
    match update {
        SessionUpdate::UserMessageChunk(_) => "user_message_chunk",
        SessionUpdate::AgentMessageChunk(_) => "agent_message_chunk",
        SessionUpdate::AgentThoughtChunk(_) => "agent_thought_chunk",
        SessionUpdate::ToolCall(_) => "tool_call",
        SessionUpdate::ToolCallUpdate(_) => "tool_call_update",
        SessionUpdate::Plan(_) => "plan",
        SessionUpdate::PlanUpdate(_) => "plan_update",
        SessionUpdate::PlanRemoved(_) => "plan_removed",
        SessionUpdate::AvailableCommandsUpdate(_) => "available_commands_update",
        SessionUpdate::CurrentModeUpdate(_) => "current_mode_update",
        SessionUpdate::ConfigOptionUpdate(_) => "config_option_update",
        SessionUpdate::SessionInfoUpdate(_) => "session_info_update",
        SessionUpdate::UsageUpdate(_) => "usage_update",
        SessionUpdate::Notice(_) => "notice",
        SessionUpdate::CompactionUpdate(_) => "compaction_update",
        SessionUpdate::CompactionSummaryChunk(_) => "compaction_summary_chunk",
        SessionUpdate::SubagentUpdate(_) => "subagent_update",
        SessionUpdate::SessionMessage(_) => "session_message",
        SessionUpdate::SessionMessageChunk(_) => "session_message_chunk",
        _ => "unknown",
    }
}

/// What `initialize` negotiated, before any session exists.
#[derive(Debug, Clone)]
pub struct InitializeOutcome {
    /// The protocol version the agent answered with; the connection requires v1.
    pub protocol_version: crate::ProtocolVersion,
    /// What the agent can do: `loadSession`, prompt content types, MCP transports.
    pub agent_capabilities: AgentCapabilities,
    /// The agent's name and version, when it sent one.
    pub agent_info: Option<Implementation>,
    /// Ways to authenticate; empty when the agent needs none.
    pub auth_methods: Vec<AuthMethod>,
}

impl InitializeOutcome {
    /// Whether the agent can replay a session with `session/load`.
    #[must_use]
    pub fn can_load_session(&self) -> bool {
        self.agent_capabilities.load_session
    }

    /// Whether the agent supports Streamable HTTP MCP servers (`agentCapabilities.mcpCapabilities.http`).
    #[must_use]
    pub fn supports_mcp_http(&self) -> bool {
        self.agent_capabilities.mcp_capabilities.http
    }
}

/// A live session: the id the agent assigned, and the state it started in.
#[derive(Debug, Clone)]
pub struct SessionMeta {
    /// The id every later call names.
    pub session_id: SessionId,
    /// The directory the session was created for; file requests are confined to it.
    pub cwd: std::path::PathBuf,
    /// The modes the agent offers (`Learn`, `Drill`, … once Larry maps them), if it sent any.
    pub modes: Option<SessionModeState>,
    /// Config options such as model or reasoning effort, if the agent exposes them.
    pub config_options: Option<Vec<SessionConfigOption>>,
}

/// The handle [`AcpClient::prompt`](crate::AcpClient::prompt) returns: the turn is written, its
/// [`StopReason`] arrives later as [`AcpEvent::PromptFinished`].
#[derive(Debug, Clone)]
pub struct PromptHandle {
    /// The session the turn belongs to.
    pub session_id: SessionId,
    /// This connection's turn number, counting from 1, repeated in the finished event.
    pub turn: u64,
    /// The JSON-RPC id of `session/prompt`, useful in logs.
    pub request_id: RequestId,
}
