//! One subject's ACP connection, started on first use.
//!
//! The registry builds a [`Server`](opencode_kit::client::Server) for every subject while the
//! window starts, and an `opencode acp` process takes about a second to answer `initialize`: the
//! server therefore holds a [`Lazy`] backend, and the process starts on the first read, write or
//! stream (with a prewarm on a thread of its own, so the first prompt never waits for it).
//!
//! A backend that could not start answers `Unsupported` rather than panicking: the app's error
//! path already draws `WireKind::Unsupported` as a surface the backend does not serve.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use larry_backend::agent::{AcpAgent, Config};
use opencode_kit::client::{Backend, Incoming, Request, Write};
use opencode_kit::wire_error::{WireError, WireKind};
use rune::Waker;
use serde_json::Value;

/// A subject's agent, as the server registry holds it: idle until something asks.
pub(crate) struct Lazy {
    config: Config,
    slot: Mutex<Slot>,
}

/// Where the connection is: not started, started, or failed with the reason.
enum Slot {
    Idle,
    Ready(Arc<AcpAgent>),
    Failed(String),
}

impl Lazy {
    pub(crate) fn new(config: Config) -> Lazy {
        Lazy { config, slot: Mutex::new(Slot::Idle) }
    }

    /// Starts the agent on a thread of its own, so the first prompt (or the launch's first read)
    /// finds it ready. A failure is remembered and reported by the first real call.
    pub(crate) fn prewarm(self: &Arc<Self>) {
        let this = Arc::clone(self);
        if let Err(error) = std::thread::Builder::new().name("larry-acp-warm".into()).spawn(move || {
            drop(this.get());
        }) {
            eprintln!("larry: could not start the thread that warms the agent ({error})");
        }
    }

    /// The connection, started now if it wasn't.
    fn get(&self) -> Result<Arc<AcpAgent>, WireError> {
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        match &*slot {
            Slot::Ready(agent) => return Ok(Arc::clone(agent)),
            Slot::Failed(reason) => return Err(failed(reason)),
            Slot::Idle => {}
        }
        match AcpAgent::open(self.config.clone()) {
            Ok(agent) => {
                let agent = Arc::new(agent);
                *slot = Slot::Ready(Arc::clone(&agent));
                Ok(agent)
            }
            Err(error) => {
                let reason = error.to_string();
                eprintln!("larry: {} did not start: {reason}", self.config.provider);
                *slot = Slot::Failed(reason.clone());
                Err(failed(&reason))
            }
        }
    }
}

fn failed(reason: &str) -> WireError {
    WireError::new("ACP", "", WireKind::Other(format!("the agent did not start: {reason}")))
}

impl std::fmt::Debug for Lazy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lazy")
            .field("provider", &self.config.provider)
            .field("directory", &self.config.directory)
            .finish_non_exhaustive()
    }
}

impl Backend for Lazy {
    fn read(&self, path: &str) -> Result<Value, WireError> {
        self.get()?.read(path)
    }

    fn write(&self, method: &'static str, path: &str, body: Option<Value>) -> Result<Value, WireError> {
        self.get()?.write(method, path, body)
    }

    fn requests(&self) -> Sender<Request> {
        match self.get() {
            Ok(agent) => agent.requests(),
            Err(_) => channel().0,
        }
    }

    fn writes(&self) -> Sender<Write> {
        match self.get() {
            Ok(agent) => agent.writes(),
            Err(_) => channel().0,
        }
    }

    fn subscribe(&self, wake: Waker) -> Receiver<Incoming> {
        match self.get() {
            Ok(agent) => agent.subscribe(wake),
            Err(_) => channel().1,
        }
    }

    fn base(&self) -> &str {
        // The identity is the server's (`Server::with_backend`); this one only names the lane.
        "acp"
    }
}
