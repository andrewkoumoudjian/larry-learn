//! The seam between the app and the agent backend behind it (`docs/larry/BACKEND_SEAM.md` §3).
//!
//! The app already reads a backend through exactly three types — [`Request`] (reads), [`Write`]
//! (commands) and [`Incoming`] (replies plus a stream of `Event { ty, data }` envelopes) — plus one
//! raw-path read, [`Server::get`]. So the seam is not a new domain model: it is [`Server`] itself,
//! a handle onto a [`Backend`]. Today's OpenCode HTTP client is one backend ([`HttpBackend`]); an
//! ACP agent is another, whose whole job is to answer the same `/api/...` paths (§3.3) and to
//! translate ACP `session/update` notifications into the `session.*` events `Transcript::apply_from`
//! already applies (§3.4). Every `Server::get`/`write`/`send`/`projects`/`pending` keeps its
//! signature, so no call site outside this crate changes.
//!
//! A path a backend doesn't answer is [`WireKind::Unsupported`], typed, so a hidden surface reads
//! as unsupported rather than as a network failure. What only a URL can answer — `exchange`,
//! `is_local`, `reachable`, `addr`, the event stream's socket and the certificate store
//! (`net_trust::agent_config_for`) — is reached only through [`Backend::http`], so an identity like
//! `acp:opencode:7f3a` is never parsed as one.
//!
//! [`WireKind::Unsupported`]: crate::wire_error::WireKind::Unsupported

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use rune::Waker;
use serde_json::Value;

use super::{HttpBackend, Incoming, Request, Server, Write};
use crate::wire_error::WireError;

/// Everything the app needs from an agent backend: one raw read, one raw write, and a stream.
pub trait Backend: std::fmt::Debug + Send + Sync {
    /// `GET path`'s JSON in OpenCode's shape (`/api/session`, `/api/project`, `/api/agent`, …).
    fn read(&self, path: &str) -> Result<Value, WireError>;

    /// `method path [body]`, in OpenCode's shape. Empty answers are `Value::Null`.
    fn write(&self, method: &'static str, path: &str, body: Option<Value>) -> Result<Value, WireError>;

    /// The read lane's answers.
    fn requests(&self) -> Sender<Request>;

    /// The write lane's lane.
    fn writes(&self) -> Sender<Write>;

    /// Every event and reply from now on, woken once per batch.
    fn subscribe(&self, wake: Waker) -> Receiver<Incoming>;

    /// Identity: `http://127.0.0.1:4096`, or `acp:opencode:7f3a`.
    fn base(&self) -> &str;

    /// The HTTP client behind this backend, when it is one.
    ///
    /// The calls that can only be a URL's go through it, so a backend whose identity is not a URL
    /// answers `None` here — and every one of those calls says so in words
    /// ([`WireKind::Unsupported`](crate::wire_error::WireKind::Unsupported)) instead of reading
    /// `acp:` as a scheme.
    fn http(&self) -> Option<&HttpBackend> {
        None
    }
}

impl Server {
    /// This server's backend.
    pub(crate) fn backend(&self) -> &dyn Backend {
        self.backend.as_ref()
    }

    /// The HTTP client behind this server, when it has one ([`Backend::http`]).
    pub(crate) fn http(&self) -> Option<&HttpBackend> {
        self.backend.http()
    }

    /// Starts this connection's event stream, the first time it is asked for: `idle` is how long it
    /// may stay silent before it is reopened.
    ///
    /// The HTTP backend's stream is a thread (a page task, in the browser) over a socket, whose
    /// lanes call this server's own reads and writes, so it is started here, with `self`. Another
    /// backend runs its stream itself ([`Backend::subscribe`]), so there is nothing to start.
    pub(super) fn open(&self, wake: &Waker, idle: Duration) {
        if let Some(http) = self.http() {
            http.open(self, wake, idle);
        }
    }

    /// [`Self::open`] and this connection's read and write lanes too, all answering into the one
    /// inbox [`Backend::subscribe`] reads: what `connect` needs. A window that reads replies on its
    /// own inbox (`connect_workers`) asks for none.
    pub(super) fn open_lanes(&self, wake: &Waker, idle: Duration) {
        if let Some(http) = self.http() {
            http.open_lanes(self, wake, idle);
        }
    }
}

/// A backend of `base` as `backend`: an ACP agent, say, whose identity is `acp:<provider>` and
/// never a URL.
impl Server {
    pub fn with_backend(base: &str, backend: Arc<dyn Backend>) -> Server {
        Server { base: base.to_owned(), auth: None, media_refs: false, backend }
    }
}
