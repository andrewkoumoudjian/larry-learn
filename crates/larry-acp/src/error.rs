//! Errors: what a call can fail with, and why a call was refused in this phase.

use std::time::Duration;

use crate::state::ClosedReason;

/// Anything an [`AcpClient`](crate::AcpClient) call can fail with.
#[derive(Debug)]
pub enum AcpError {
    /// The provider binary could not be started.
    Spawn {
        /// The command line that was attempted.
        command: String,
        /// The io error's text.
        detail: String,
    },
    /// A pipe or file operation failed.
    Io(std::io::Error),
    /// The worker did not answer in time. The request may still complete; its reply is dropped.
    Timeout {
        /// What was being waited for.
        what: &'static str,
        /// How long was waited.
        after: Duration,
    },
    /// The call is not legal in the connection's current phase.
    Phase(PhaseError),
    /// The SDK connection reported an error (transport closed, malformed reply, handler failure).
    Transport(String),
    /// The agent process is gone.
    Exited {
        /// The exit code, when the platform reported one.
        code: Option<i32>,
        /// The last lines the agent wrote to stderr.
        stderr_tail: String,
    },
    /// No provider of that name is installed.
    NotInstalled(String),
    /// The worker thread is gone, so nothing can be sent to the agent.
    WorkerGone,
}

impl std::fmt::Display for AcpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn { command, detail } => {
                write!(f, "could not start `{command}`: {detail}")
            }
            Self::Io(error) => write!(f, "io error: {error}"),
            Self::Timeout { what, after } => {
                write!(f, "{what} did not answer within {after:?}")
            }
            Self::Phase(phase) => write!(f, "{phase}"),
            Self::Transport(detail) => write!(f, "acp connection error: {detail}"),
            Self::Exited { code, stderr_tail } => match code {
                Some(code) => write!(
                    f,
                    "agent exited with status {code}; stderr tail:\n{stderr_tail}"
                ),
                None => write!(f, "agent exited; stderr tail:\n{stderr_tail}"),
            },
            Self::NotInstalled(name) => write!(f, "no provider named `{name}` is installed"),
            Self::WorkerGone => write!(f, "the acp worker thread is gone"),
        }
    }
}

impl std::error::Error for AcpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Phase(phase) => Some(phase),
            _ => None,
        }
    }
}

impl From<std::io::Error> for AcpError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<PhaseError> for AcpError {
    fn from(phase: PhaseError) -> Self {
        Self::Phase(phase)
    }
}

/// Why the connection state machine refused a transition.
///
/// Every variant is a call made in a phase where the protocol would not accept it, so the message
/// says what the connection was doing instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhaseError {
    /// `initialize` was called twice.
    AlreadyInitialized,
    /// A session call arrived before `initialize` was answered.
    NotInitialized,
    /// A prompt (or a session call that needs the same slot) arrived with no session yet.
    NoSession,
    /// A second prompt arrived while one is still in flight; one turn per session at a time.
    PromptInFlight,
    /// A turn's result arrived when no turn was running.
    NoPromptInFlight,
    /// The session id does not match the session this connection holds.
    SessionMismatch {
        /// The session this connection holds.
        expected: String,
        /// The session the call named.
        asked: String,
    },
    /// The agent does not advertise the capability the call needs (`session/load`, for one).
    Unsupported {
        /// The capability that is missing.
        what: &'static str,
    },
    /// The connection is closed; nothing more can be sent.
    Closed(ClosedReason),
}

impl std::fmt::Display for PhaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyInitialized => write!(f, "initialize was already answered"),
            Self::NotInitialized => write!(f, "the agent has not been initialized yet"),
            Self::NoSession => write!(f, "there is no session yet"),
            Self::PromptInFlight => write!(f, "a prompt turn is already in flight"),
            Self::NoPromptInFlight => write!(f, "no prompt turn is in flight"),
            Self::SessionMismatch { expected, asked } => {
                write!(f, "session {asked} is not the open session {expected}")
            }
            Self::Unsupported { what } => write!(f, "the agent does not support {what}"),
            Self::Closed(reason) => write!(f, "the connection is closed ({reason})"),
        }
    }
}

impl std::error::Error for PhaseError {}
