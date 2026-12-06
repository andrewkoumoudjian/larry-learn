//! Larry Learn's Agent Client Protocol (ACP) client.
//!
//! Larry Learn drives each agent provider (`opencode acp`, `gemini --acp`, `vibe-acp`, …) as a
//! subprocess that speaks ACP — JSON-RPC 2.0 over newline-delimited stdio — exactly the way t3code
//! drives its providers. This crate owns that connection: spawning, the protocol, the event stream
//! and the phase machine that decides which calls are legal when.
//!
//! # Why the official SDK
//!
//! The protocol layer is the official Rust SDK, `agent-client-protocol` 5.6.1 (the one Zed's
//! `agent_servers` uses; it re-exports the `agent-client-protocol-schema` wire types). Hand-writing
//! the serde types and JSON-RPC envelopes was the alternative and was rejected: the schema moves
//! (v1 gained plan, config-option, subagent and compaction updates), the SDK's dispatch already
//! answers unhandled requests with JSON-RPC `-32601` and tracks request ids, and a private copy
//! would drift from the agents we actually talk to. The version is pinned with `=` so the
//! verified surface cannot move under us.
//!
//! # How the SDK is driven
//!
//! The SDK is async and expects to own one thread. Larry's UI is not:
//!
//! - [`AcpClient::spawn`] starts the agent with `std::process` (command, args, env and cwd are
//!   all configurable) and a worker thread that builds the SDK connection over the child's
//!   stdin/stdout. The worker owns a single-threaded [`futures::executor::LocalPool`]; no tokio
//!   runtime, reactor or timer enters the app.
//! - The app talks to [`AcpClient`], which is a plain synchronous facade. Its methods push a
//!   command onto an mpsc channel, wait for that command's reply with a timeout, and return.
//! - Everything the agent says arrives on the [`std::sync::mpsc::Receiver<AcpEvent>`] returned by
//!   [`AcpClient::spawn`], so the Rune UI only ever sees channels and plain values.
//!
//! Agent→client requests are handled on the worker thread, as the protocol requires:
//! `fs/read_text_file` and `fs/write_text_file` are implemented here and confined to the session's
//! cwd; `session/request_permission` is forwarded to the app as
//! [`AcpEvent::PermissionRequest`] and answered with [`AcpClient::respond_permission`]; terminal
//! methods are never advertised and are answered by the SDK with `-32601`.
//!
//! # Providers
//!
//! [`providers`] lists the agents Larry knows how to start, how to detect each one, and which were
//! actually exercised here: `opencode acp`, `gemini --acp` and `vibe-acp` were verified against
//! OpenCode 1.19.6, Gemini CLI 0.72.0 and Mistral Vibe 3.1.5; the Claude Code and Codex adapters
//! (`claude-code-acp`, `codex-acp`) are listed with their npm packages and marked unverified,
//! because neither adapter is installed on this machine.
//!
//! # Phases
//!
//! [`state`] holds the connection state machine: one [`State`] enum plus
//! `step(&mut State, Transition) -> Vec<Effect>`. Every protocol send goes through it, so a prompt
//! before a session exists, a second prompt while one is in flight, or anything at all after the
//! process died is refused with [`PhaseError`] instead of being written to a pipe.
//!
//! ```no_run
//! use larry_acp::{AcpClient, AcpEvent, ClientInfo, providers, schema::ContentBlock, schema::TextContent};
//!
//! # fn main() -> Result<(), larry_acp::AcpError> {
//! let provider = providers::detect("opencode", None)?.cwd("/path/to/subject");
//! let (client, events) = AcpClient::spawn(provider, ClientInfo::new("larry-learn", "0.1.0"))?;
//! let caps = client.initialize()?;
//! println!("agent {:?}", caps.agent_info.map(|info| info.name));
//! let session = client.new_session("/path/to/subject", Vec::new())?;
//! let handle = client.prompt(
//!     session.session_id,
//!     vec![ContentBlock::Text(TextContent::new("Reply with exactly: pong"))],
//! )?;
//! for event in events.iter() {
//!     if let AcpEvent::PromptFinished { stop_reason, .. } = event {
//!         println!("turn {} ended: {stop_reason:?}", handle.turn);
//!         break;
//!     }
//! }
//! client.shutdown();
//! # Ok(())
//! # }
//! ```
#![forbid(unsafe_code)]

mod client;
mod error;
mod events;
mod fsguard;
mod pipes;
mod state;
mod transport;
mod worker;

pub mod providers;
pub mod shell_path;

pub use client::{AcpClient, ClientInfo};
pub use error::{AcpError, PhaseError};
pub use events::{AcpEvent, InitializeOutcome, PromptHandle, SessionMeta, update_kind};
pub use state::{ClosedReason, Effect, SessionState, State, Transition};

/// The ACP v1 wire types, re-exported so an app depends on this crate alone for
/// [`ContentBlock`](schema::ContentBlock), [`SessionUpdate`](schema::SessionUpdate),
/// [`McpServer`](schema::McpServer) and friends.
pub use agent_client_protocol::v1::schema;
/// The protocol's version type: the connection requires [`ProtocolVersion::V1`].
pub use agent_client_protocol::schema::ProtocolVersion;

/// The session id type, which every call needs.
pub use agent_client_protocol::v1::schema::SessionId;
