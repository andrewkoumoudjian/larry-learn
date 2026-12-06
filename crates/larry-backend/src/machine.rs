//! One ACP connection's state machine (AGENTS.md: no implicit state machines).
//!
//! One [`State`] whose variants carry only what is true in them, one [`Event`] for everything that
//! can happen to a connection, one `step(&mut State, Event) -> Vec<Effect>` — and effects are
//! **returned**, never performed here. The caller (`agent.rs`) runs them against
//! `larry_acp::AcpClient` and feeds the outcomes back as events.
//!
//! ```text
//! Idle ──Spawn──▶ Spawning ──Spawned──▶ Initializing ──SessionOpened──▶ Ready
//!                    │                      │                             │  ▲
//!                    │ ProcessExited        │ ProcessExited               │  │ PromptFinished
//!                    ▼                      ▼                             ▼  │
//!                 Failed ◀──────────────────┘                        Prompting
//! ```
//!
//! The two rules worth stating twice: one turn is in flight at a time (§3.5: ACP has no prompt
//! queue, so Larry serialises turns), and a prompt is refused — not written to the pipe — unless
//! the connection is `Ready` for that same session (`larry-acp` refuses it too, in its own phase
//! machine; this one is the app-facing half).

use larry_acp::schema::StopReason;

/// Where one agent connection is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Nothing started: no process, no session.
    Idle,
    /// The process was asked for and has not answered yet.
    Spawning,
    /// `initialize` was sent; the session it will drive is being opened.
    Initializing,
    /// A session is open and idle: a prompt may be sent.
    Ready {
        /// The session this connection drives (the app's id for it).
        session: String,
    },
    /// A turn is in flight. ACP blocks `session/prompt` until `PromptResponse`, so this is the
    /// one state in which a prompt may not be written.
    Prompting {
        /// The session the turn belongs to.
        session: String,
        /// The turn number the prompt handle returned.
        turn: u64,
    },
    /// The connection cannot be used: the process died, the protocol refused `initialize`, or the
    /// agent never opened a session.
    Failed {
        /// What went wrong, in the words the app shows.
        reason: String,
    },
    /// Shut down, deliberately or because the process is gone and nothing will restart it.
    Closed,
}

/// Everything that can happen to a connection.
#[derive(Debug, Clone)]
pub enum Event {
    /// The app asks for the connection to start.
    Spawn,
    /// The process is running.
    Spawned,
    /// `initialize` was answered.
    Initialized,
    /// `session/new` (or `session/load`) was answered, for the app's session `session`.
    SessionOpened {
        /// The app's id for the session that opened.
        session: String,
    },
    /// The app asks for a turn.
    Prompt {
        /// The app's session the turn belongs to.
        session: String,
        /// This connection's turn number, counting from 1.
        turn: u64,
    },
    /// The app asks to stop the running turn.
    Cancel {
        /// The app's session to stop.
        session: String,
    },
    /// `session/prompt` came back: the turn is over.
    PromptFinished {
        /// The app's session the turn belonged to.
        session: String,
        /// The turn number the prompt handle returned.
        turn: u64,
        /// Why the agent stopped.
        stop: StopReason,
    },
    /// The agent process is gone.
    ProcessExited {
        /// Its exit code, when the platform has one.
        code: Option<i32>,
        /// The tail of what it wrote to stderr.
        stderr_tail: String,
    },
    /// The protocol broke: an unreadable reply, a refused request, a transport failure.
    ProtocolError {
        /// What went wrong, in the SDK's or `larry-acp`'s words.
        detail: String,
    },
    /// The app closes the connection.
    Shutdown,
}

/// What the caller must do after a transition: I/O, a status line, a redraw. Returned, never
/// performed inside [`step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Start the agent process and its worker thread.
    Spawn,
    /// Send `initialize`.
    Initialize,
    /// Open the session the app asked for (`session/new`, or `session/load` when reopening).
    OpenSession,
    /// Send `session/prompt` for `turn`. The call returns at once; `PromptFinished` ends the turn.
    SendPrompt {
        /// The app's session the turn belongs to.
        session: String,
        /// This connection's turn number.
        turn: u64,
    },
    /// Send `session/cancel`; the turn ends with `PromptFinished(Cancelled)`.
    Cancel {
        /// The app's session to stop.
        session: String,
    },
    /// Tear the process down.
    Shutdown,
    /// Tell the app what the connection is doing now (a status line, or the failure's reason).
    Announce {
        /// The line to show.
        note: String,
    },
}

impl State {
    /// The state's name, for a log or a status line.
    pub fn label(&self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Spawning => "spawning",
            State::Initializing => "initializing",
            State::Ready { .. } => "ready",
            State::Prompting { .. } => "prompting",
            State::Failed { .. } => "failed",
            State::Closed => "closed",
        }
    }

    /// Whether a prompt may be sent right now.
    pub fn open(&self) -> bool {
        matches!(self, State::Ready { .. })
    }
}

/// One transition: the new state (if it changed) and the effects to run, in order.
pub fn step(state: &mut State, event: Event) -> Vec<Effect> {
    let (next, effects) = match (&*state, event) {
        (State::Idle, Event::Spawn) | (State::Failed { .. }, Event::Spawn) => {
            (Some(State::Spawning), vec![Effect::Spawn])
        }
        (State::Spawning, Event::Spawned) => (Some(State::Initializing), vec![Effect::Initialize]),
        (State::Initializing, Event::Initialized) => (None, vec![Effect::OpenSession]),
        (State::Initializing, Event::SessionOpened { session }) => {
            (Some(State::Ready { session }), vec![announce("connected")])
        }
        // One process serves every session of its subject: between turns, it may open another.
        (State::Ready { .. }, Event::SessionOpened { session }) => (Some(State::Ready { session }), Vec::new()),
        (State::Ready { session }, Event::Prompt { session: asked, turn }) if *session == asked => {
            let prompting = State::Prompting { session: session.clone(), turn };
            (Some(prompting), vec![Effect::SendPrompt { session: asked, turn }])
        }
        (State::Ready { .. }, Event::Prompt { session, .. }) => {
            (None, vec![announce(&format!("refused a turn for another session ({session})"))])
        }
        (State::Prompting { turn, .. }, Event::Prompt { turn: asked, .. }) => {
            (None, vec![announce(&format!("a turn is already running (turn {turn}); dropped turn {asked}"))])
        }
        (State::Prompting { session, .. }, Event::PromptFinished { session: asked, .. }) if *session == asked => {
            (Some(State::Ready { session: session.clone() }), vec![announce("idle")])
        }
        (State::Prompting { session, .. }, Event::PromptFinished { turn, .. }) => {
            (None, vec![announce(&format!("ignored the end of turn {turn}: {session} is not running it"))])
        }
        (State::Prompting { session, .. }, Event::Cancel { session: asked }) if *session == asked => {
            (None, vec![Effect::Cancel { session: asked }])
        }
        (State::Prompting { session, .. } | State::Ready { session }, Event::Cancel { session: asked }) => {
            (None, vec![announce(&format!("nothing to cancel in {session} (asked for {asked})"))])
        }
        (State::Idle | State::Spawning | State::Initializing, Event::Prompt { session, .. }) => {
            (None, vec![announce(&format!("no session is open yet for {session}"))])
        }
        (State::Spawning | State::Initializing | State::Ready { .. } | State::Prompting { .. }, Event::ProcessExited { code, stderr_tail }) => {
            let reason = closed_reason(code, &stderr_tail);
            (Some(State::Failed { reason: reason.clone() }), vec![announce(&reason)])
        }
        // Nothing can be negotiated any more: the connection is failed, not merely reported.
        (State::Spawning | State::Initializing, Event::ProtocolError { detail }) => {
            (Some(State::Failed { reason: detail.clone() }), vec![announce(&detail)])
        }
        // §3: a connection that already opened its session stays usable after a protocol error
        // unless the transport itself closed, so it is reported and nothing is torn down.
        (State::Ready { .. } | State::Prompting { .. }, Event::ProtocolError { detail }) => {
            (None, vec![announce(&detail)])
        }
        (_, Event::Shutdown) => (Some(State::Closed), vec![Effect::Shutdown]),
        _ => (None, Vec::new()),
    };
    if let Some(next) = next {
        *state = next;
    }
    effects
}

fn announce(note: &str) -> Effect {
    Effect::Announce { note: note.to_owned() }
}

fn closed_reason(code: Option<i32>, stderr_tail: &str) -> String {
    match code {
        Some(code) => format!("the agent exited with {code}: {}", tail(stderr_tail)),
        None => format!("the agent exited: {}", tail(stderr_tail)),
    }
}

fn tail(stderr_tail: &str) -> String {
    let trimmed = stderr_tail.trim();
    if trimmed.is_empty() {
        "no output".to_owned()
    } else {
        trimmed.lines().last().unwrap_or(trimmed).to_owned()
    }
}
