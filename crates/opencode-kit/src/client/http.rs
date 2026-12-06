//! One HTTP connection's requests, and what counts as OpenCode's answer to them. A redirect is
//! never followed (OpenCode's API never sends one, so it's a captive portal or a proxy talking),
//! an error status is read rather than thrown (OpenCode's explanation is in its body), and an
//! answer only counts when it has the type OpenCode gives it: JSON for its API, a download for a
//! file's bytes. Anything else is a [`WireError`] that says what answered instead.
//!
//! This is the HTTP half of the seam (`client/backend.rs`, `docs/larry/BACKEND_SEAM.md` §3.2):
//! everything a URL and a socket need lives here, and the rest of the client asks for it through
//! [`Backend`] — or, where only a URL can answer, through [`Server`]'s shims at the bottom of this
//! file, which answer [`WireKind::Unsupported`] for a backend that isn't one rather than reading
//! an `acp:` identity as a URL.

use std::io::Read;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rune::Waker;
use rune::time::Instant;
use serde_json::Value;

use super::backend::Backend;
use super::{Expect, Incoming, ReadTiming, Request, Server, Write};
use crate::wire_error::{WireError, WireKind, explanation, is_json, transport};

/// A response as it came, its body read.
pub(crate) struct Answer {
    pub status: u16,
    pub content_type: String,
    pub location: Option<String>,
    pub body: Vec<u8>,
    /// When its headers were in.
    pub first_byte: Instant,
}

/// Standard inline body budget for multi-message session pages.
pub(crate) const MESSAGE_INLINE_LIMIT: u64 = 32 << 20;

/// Elevated inline body budget for an explicitly opened single-message fallback (`limit=1` or
/// `/message/<id>`) carrying many inline screenshot attachments when media refs aren't used.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const SINGLE_MESSAGE_INLINE_LIMIT: u64 = 256 << 20;
#[cfg(target_arch = "wasm32")]
pub(crate) const SINGLE_MESSAGE_INLINE_LIMIT: u64 = 64 << 20;

fn is_message_route(path: &str) -> bool {
    let route = path.split('?').next().unwrap_or(path);
    route.starts_with("/api/session/") && route.split('/').nth(4) == Some("message")
}

/// Inline reads are bounded *before* JSON decoding, including chunked and decompressed bodies.
fn inline_limit(path: &str) -> u64 {
    let route = path.split('?').next().unwrap_or(path);
    if route.starts_with("/api/fs/read/") { 16 << 20 }
    else if is_message_route(path) { MESSAGE_INLINE_LIMIT }
    else { 64 << 20 }
}

/// How long an idle kept-alive connection is reused: under the server's own keep-alive (5 s), so
/// a reused connection is never one the server has already closed.
const IDLE_REUSE: Duration = Duration::from_secs(4);

/// Whether `base` names this machine, where no proxy belongs: a `HTTP_PROXY` set for the web
/// would otherwise send the local server's (and a tunnel's) requests away.
pub(crate) fn loopback(base: &str) -> bool {
    let authority = base.trim().split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split_once(']').map_or(authority, |(h, _)| h)
    } else {
        authority.rsplit_once(':').map_or(authority, |(h, p)| if p.parse::<u16>().is_ok() { h } else { authority })
    };
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The agent a server's requests share (connections kept alive between them). A plain `http://`
/// base (the local server) reads no certificate store (`net_trust::agent_config_for`).
///
/// Reached only for a [`HttpBackend`]'s own base: reading the certificate store is a URL's
/// question, and an `acp:` identity is never asked it.
pub(crate) fn agent_for(base: &str) -> ureq::Agent {
    let config = net_trust::agent_config_for(base).http_status_as_error(false).max_redirects(0).max_idle_age(IDLE_REUSE);
    let config = if loopback(base) { config.proxy(None) } else { config };
    config.build().into()
}

/// The agent a request that isn't one of the backend's own is built on (a streamed upload's body).
/// A backend with no URL never makes one, and an agent with nothing configured fails its call
/// rather than reading an identity as a URL.
fn unattached_agent() -> &'static ureq::Agent {
    static LONE: OnceLock<ureq::Agent> = OnceLock::new();
    LONE.get_or_init(|| ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).build().into())
}

/// A call a backend that isn't a URL can't make.
fn not_a_url(method: &'static str, path: &str) -> WireError {
    WireError::new(method, path, WireKind::Unsupported)
}

/// One HTTP connection to one OpenCode server: its identity, its credentials, its kept-alive
/// connections and, once a [`Server`] opens them, its lanes and its event stream.
pub struct HttpBackend {
    pub(crate) base: String,
    pub(crate) auth: Option<String>,
    /// Reads may name media (`media:<hash>`) instead of carrying it inline
    /// ([`super::MEDIA_CAPABILITY`]).
    pub(crate) media_refs: bool,
    /// Its files aren't this machine's even on a loopback address (a WSL distro's server, an SSH
    /// tunnel), as Desktop treats a contributed server.
    pub(crate) remote_files: bool,
    /// Every request's connections, kept alive between them ([`agent_for`]), made on the first
    /// request ([`HttpBackend::agent`]).
    agent: OnceLock<ureq::Agent>,
    /// Its lanes and its stream, until a [`Server`] opens them.
    wired: Mutex<Wired>,
    /// Who reads what those lanes and that stream say ([`Backend::subscribe`]).
    subscribers: Arc<Mutex<Vec<Subscriber>>>,
}

impl std::fmt::Debug for HttpBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpBackend").field("base", &self.base).finish_non_exhaustive()
    }
}

impl HttpBackend {
    pub(crate) fn new(base: String, auth: Option<String>) -> HttpBackend {
        HttpBackend {
            base,
            auth,
            media_refs: false,
            remote_files: false,
            agent: OnceLock::new(),
            wired: Mutex::new(Wired::Cold),
            subscribers: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// The same connection with these settings, its kept-alive connections unbuilt.
    pub(crate) fn rebuilt(&self, auth: Option<String>, media_refs: bool, remote_files: bool) -> HttpBackend {
        HttpBackend { base: self.base.clone(), auth, media_refs, remote_files, ..HttpBackend::new(self.base.clone(), None) }
    }

    /// The agent every request of this connection shares, made on the first one: on a worker's
    /// thread, so an `https` server's first use reads the certificate store there, not where the
    /// server was named.
    pub(crate) fn agent(&self) -> &ureq::Agent {
        self.agent.get_or_init(|| agent_for(&self.base))
    }

    /// One request: `body` sent as JSON when there is one, `timeout` for the whole exchange.
    pub(crate) fn exchange(&self, method: &'static str, path: &str, body: Option<&[u8]>, timeout: Option<Duration>, headers: &[(&str, &str)]) -> Result<Answer, WireError> {
        self.exchange_with_limit(method, path, body, timeout, headers, inline_limit(path))
    }

    pub(crate) fn exchange_with_limit(&self, method: &'static str, path: &str, body: Option<&[u8]>, timeout: Option<Duration>, headers: &[(&str, &str)], limit: u64) -> Result<Answer, WireError> {
        let url = format!("{}{path}", self.base);
        let fail = |kind| WireError::new(method, path, kind);
        let a = self.agent();
        let sent = match (method, body) {
            ("GET", _) => self.dress(a.get(url), headers, timeout).call(),
            ("HEAD", _) => self.dress(a.head(url), headers, timeout).call(),
            ("DELETE", None) => self.dress(a.delete(url), headers, timeout).call(),
            ("DELETE", Some(b)) => self.dress(a.delete(url).force_send_body(), headers, timeout).header("Content-Type", "application/json").send(b),
            ("PATCH", b) => self.dress(a.patch(url), headers, timeout).header("Content-Type", "application/json").send(b.unwrap_or(&b"{}"[..])),
            ("PUT", b) => self.dress(a.put(url), headers, timeout).header("Content-Type", "application/json").send(b.unwrap_or(&b"{}"[..])),
            (_, b) => self.dress(a.post(url), headers, timeout).header("Content-Type", "application/json").send(b.unwrap_or(&b"{}"[..])),
        };
        let mut resp = sent.map_err(|e| fail(transport(e)))?;
        let first_byte = Instant::now();
        let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let (status, content_type, location) = (resp.status().as_u16(), header("content-type").unwrap_or_default(), header("location"));
        // An error's body is only its explanation: a little of it is enough.
        let length = header("content-length").and_then(|s| s.parse::<u64>().ok());
        let body = if method == "HEAD" {
            Vec::new()
        } else if status >= 300 {
            let mut bytes = Vec::new();
            // The status remains authoritative even if its explanation is oversized or cut short.
            resp.body_mut().as_reader().take(64 << 10).read_to_end(&mut bytes).ok();
            bytes
        } else if is_message_route(path) && is_json(&content_type) {
            // An indefinite or large page may be a single enormous tool text string. Probe up to
            // the inline tool text budget first so giant text outputs still refuse early into
            // PartialOutput without buffering the whole page, while inline screenshot payloads
            // proceed cleanly up to `limit`.
            let declared_large = length.is_some_and(|n| n > limit);
            let probe_budget = (2 << 20) + (64 << 10);
            let probe = match length {
                Some(n) if n <= limit && n <= probe_budget && header("content-encoding").is_none() => limit,
                Some(n) if n > limit => 8 << 10,
                _ => probe_budget,
            };
            let mut reader = resp.body_mut().as_reader();
            let mut bytes = Vec::new();
            #[cfg(not(target_arch="wasm32"))]
            let read = |e| fail(crate::wire_error::read_failure(e));
            #[cfg(target_arch="wasm32")]
            let read = |e:std::io::Error| fail(WireKind::Dropped(e.to_string()));
            (&mut reader).take(probe).read_to_end(&mut bytes).map_err(read)?;
            if bytes.len() as u64 == probe && let Some(kind) = super::output_head::partial(&bytes)
                && (declared_large || matches!(kind, WireKind::PartialOutput {at_least, ..} if at_least > 2 << 20)) {
                return Err(fail(kind));
            }
            if declared_large {return Err(fail(WireKind::TooLarge {limit,length}));}
            if bytes.len() as u64 == probe {
                reader.take(limit+1-probe).read_to_end(&mut bytes).map_err(read)?;
                if bytes.len() as u64 > limit {return Err(fail(super::output_head::partial(&bytes).unwrap_or(WireKind::TooLarge{limit,length:None})));}
            }
            bytes
        } else {
            if length.is_some_and(|n| n > limit) {
                return Err(fail(WireKind::TooLarge { limit, length }));
            }
            // ureq enforces the limit on decoded bytes, not just the advertised transfer length.
            resp.body_mut().with_config().limit(limit).read_to_vec().map_err(|e| fail(transport(e)))?
        };
        Ok(Answer { status, content_type, location, body, first_byte })
    }

    /// Adds this connection's credentials, `headers` and `timeout` to a request.
    pub(crate) fn dress<B>(&self, mut req: ureq::RequestBuilder<B>, headers: &[(&str, &str)], timeout: Option<Duration>) -> ureq::RequestBuilder<B> {
        if let Some(a) = &self.auth {
            req = req.header("Authorization", a);
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        req.config().timeout_global(timeout).build()
    }

    /// A GET of OpenCode's JSON within `timeout`.
    pub(crate) fn get_json(&self, path: &str, capabilities: Option<&str>, timeout: Duration) -> Result<(Value, ReadTiming), WireError> {
        let caps;
        let headers: &[(&str, &str)] = match capabilities {
            Some(c) => {
                caps = [("X-OpenCode-Capabilities", c)];
                &caps
            }
            None => &[],
        };
        let answer = self.exchange("GET", path, None, Some(timeout), headers)?;
        let first_byte = answer.first_byte;
        let (value, bytes, parsing) = answer.json("GET", path)?;
        Ok((value, ReadTiming { first_byte, bytes, parsing }))
    }

    /// `GET path`'s JSON as the server wrote it, unparsed (its keys in the server's order).
    pub(crate) fn text(&self, path: &str) -> Result<String, WireError> {
        let answer = self.exchange("GET", path, None, Some(Duration::from_secs(15)), &[])?;
        // Checked as JSON for whom it came from; handed back as the text it was.
        let text = String::from_utf8_lossy(&answer.body).into_owned();
        answer.json("GET", path).map(|_| text)
    }

    /// Raw bytes from `path` (such as `/api/fs/read/<path>?location[directory]=…`).
    pub(crate) fn get_bytes(&self, path: &str) -> Result<Vec<u8>, WireError> {
        self.exchange("GET", path, None, Some(Duration::from_secs(60)), &[])?.bytes("GET", path)
    }

    /// Raw bytes from `path` up to `limit` bytes (for explicit binary viewers such as Office
    /// documents whose payloads exceed the 16 MiB inline `/api/fs/read/` cap; matches official
    /// `packages/app/src/workspaces/files/artifact.ts` `MAX_MEDIA_BYTES`).
    pub(crate) fn get_bytes_with_limit(&self, path: &str, limit: u64) -> Result<Vec<u8>, WireError> {
        self.exchange_with_limit("GET", path, None, Some(Duration::from_secs(60)), &[], limit)?.bytes("GET", path)
    }

    /// `read`, waiting up to `timeout` for the answer: the capability header when this connection
    /// opted into media refs.
    pub(crate) fn read_refs_within(&self, path: &str, timeout: Duration) -> Result<Value, WireError> {
        self.get_json(path, self.media_refs.then_some(super::MEDIA_CAPABILITY), timeout).map(|(v, _)| v)
    }

    /// A plain read: no capability header.
    pub(crate) fn read_within(&self, path: &str, timeout: Duration) -> Result<Value, WireError> {
        self.get_json(path, None, timeout).map(|(v, _)| v)
    }

    /// A read that always names the media capability, whether or not this connection opted in
    /// (`Server::read_media_refs`): an explicitly opened session, or its inbox, asked for refs.
    pub(crate) fn read_always_refs_within(&self, path: &str, timeout: Duration) -> Result<Value, WireError> {
        self.get_json(path, Some(super::MEDIA_CAPABILITY), timeout).map(|(v, _)| v)
    }

    /// [`Self::read_refs_within`], with when its response started, its body size and when parsing
    /// started.
    pub(crate) fn read_refs_timed(&self, path: &str) -> Result<(Value, ReadTiming), WireError> {
        self.get_json(path, self.media_refs.then_some(super::MEDIA_CAPABILITY), Duration::from_secs(15))
    }

    /// Reads a session message page with optional `media:` ref negotiation (`explicit_open`) and
    /// optional elevated single-message body budget (`single_message`) for messages packed with
    /// inline screenshot results. Speculative background prefetches pass `explicit_open = false`
    /// so unvisited server locations are never initialized as a side effect of a read.
    pub(crate) fn read_message_page(&self, path: &str, explicit_open: bool, single_message: bool) -> Result<(Value, ReadTiming), WireError> {
        let caps;
        let headers: &[(&str, &str)] = if self.media_refs || explicit_open {
            caps = [("X-OpenCode-Capabilities", super::MEDIA_CAPABILITY)];
            &caps
        } else {
            &[]
        };
        let limit = if single_message { SINGLE_MESSAGE_INLINE_LIMIT } else { MESSAGE_INLINE_LIMIT };
        let timeout = if single_message { Duration::from_secs(60) } else { Duration::from_secs(30) };
        let answer = self.exchange_with_limit("GET", path, None, Some(timeout), headers, limit)?;
        let first_byte = answer.first_byte;
        let (value, bytes, parsing) = answer.json("GET", path)?;
        Ok((value, ReadTiming { first_byte, bytes, parsing }))
    }

    /// Reads a session message page with inline payloads (no `media:` ref capability header) for
    /// self-contained session exports; raises the body budget to `SINGLE_MESSAGE_INLINE_LIMIT`
    /// when `single_message` is true.
    pub(crate) fn read_inline_page(&self, path: &str, single_message: bool) -> Result<Value, WireError> {
        let limit = if single_message { SINGLE_MESSAGE_INLINE_LIMIT } else { MESSAGE_INLINE_LIMIT };
        self.exchange_with_limit("GET", path, None, Some(Duration::from_secs(60)), &[], limit)?
            .json("GET", path)
            .map(|(v, _, _)| v)
    }

    /// `write`, waiting up to `timeout` for the reply.
    pub(crate) fn write_within(&self, method: &'static str, path: &str, body: Option<Value>, timeout: Duration) -> Result<Value, WireError> {
        self.write_raw(method, path, body.map(|b| b.to_string().into_bytes()), Some(timeout))
    }

    /// A write that counts only when OpenCode answers it: never a redirect followed to a sign-in
    /// page, never a 200 that isn't OpenCode's JSON (`Answer::json`).
    pub(crate) fn write_raw(&self, method: &'static str, path: &str, body: Option<Vec<u8>>, timeout: Option<Duration>) -> Result<Value, WireError> {
        let answer = self.exchange(method, path, body.as_deref(), timeout, &[])?;
        Ok(answer.json(method, path)?.0)
    }

    /// A prompt's or command's POST (`body` already made, `Prompt::body_bytes`), taken only on an
    /// answer that proves OpenCode took it: OpenCode's JSON (`Answer::json`) of the shape
    /// `expect` names. Anything else is an error, so the prompt's outbox row stays.
    pub(crate) fn write_bytes(&self, path: &str, body: Vec<u8>, expect: Expect) -> Result<Value, WireError> {
        rune::marks::mark("net.sending");
        // `POST /api/session/:id/command` runs until completion (`packages/app/src/composer/submit.ts`);
        // only prompt admission carries the 15 s cap.
        let timeout = matches!(expect, Expect::Prompt(_)).then_some(Duration::from_secs(15));
        let answer = self.exchange("POST", path, Some(&body), timeout, &[])?;
        let status = answer.status;
        let (v, _, _) = answer.json("POST", path)?;
        expect.check(&v).map_err(|what| WireError::new("POST", path, WireKind::NotOpenCode { status, what }))?;
        Ok(v)
    }

    /// A quick TCP check, so a missing server falls back to the fixture without waiting.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn reachable(&self) -> bool {
        self.addr().is_some_and(|a| std::net::TcpStream::connect_timeout(&a, Duration::from_millis(250)).is_ok())
    }

    /// This connection's address, when its identity is a URL: a name is resolved once per ask.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn addr(&self) -> Option<std::net::SocketAddr> {
        let (scheme, rest) = self.base.split_once("://")?;
        let host = rest.split('/').next()?.replace("localhost", "127.0.0.1");
        if let Ok(a) = host.parse() {
            return Some(a);
        }
        // A name, as a remote server behind a tunnel has.
        let port = if scheme == "https" { 443 } else { 80 };
        let host = if host.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) { host } else { format!("{host}:{port}") };
        std::net::ToSocketAddrs::to_socket_addrs(&host).ok()?.next()
    }

    /// The server shares this machine's filesystem, so a local path means the same file there.
    pub(crate) fn is_local(&self) -> bool {
        if self.remote_files {
            return false;
        }
        let host = self.base.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("");
        let host = host.rsplit_once(':').map_or(host, |(h, _)| h);
        matches!(host, "127.0.0.1" | "localhost" | "[::1]")
    }
}

/// What has been started of one connection's background work: nothing until a [`Server`] opens it
/// (a lane calls the server's own reads and writes, so it cannot be made from a backend alone).
enum Wired {
    /// No thread runs for this connection.
    Cold,
    /// Its event stream reads into this inbox; no lane has been asked for.
    Streaming(Sender<Incoming>),
    /// Its event stream and both lanes answer into the same inbox.
    Live { requests: Sender<Request>, writes: Sender<Write> },
}

/// One reader of what a connection's lanes and stream say: its channel, and the waker it wakes
/// once per batch.
struct Subscriber {
    tx: Sender<Incoming>,
    wake: Waker,
}

impl Subscriber {
    /// Sends `batch`, waking once if anything went; false once it stopped listening.
    fn send(&self, batch: &[Incoming]) -> bool {
        let mut sent = false;
        for m in batch {
            if self.tx.send(m.clone()).is_err() {
                return false;
            }
            sent = true;
        }
        if sent {
            (self.wake)();
        }
        true
    }
}

impl HttpBackend {
    /// Starts the connection's event stream (once): `idle` is how long it may stay silent before it
    /// is reopened. Reached through `Server::open`.
    pub(crate) fn open(&self, server: &Server, wake: &Waker, idle: Duration) {
        self.start(server, wake, idle, false);
    }

    /// [`Self::open`] and the connection's read and write lanes too, all answering into the one
    /// inbox [`Backend::subscribe`] reads. Reached through `Server::open_lanes`, which is what
    /// `connect` is; a window reading replies on its own inbox (`connect_workers`) asks for none.
    pub(crate) fn open_lanes(&self, server: &Server, wake: &Waker, idle: Duration) {
        self.start(server, wake, idle, true);
    }

    fn start(&self, server: &Server, wake: &Waker, idle: Duration, lanes: bool) {
        let mut wired = self.wired.lock().unwrap_or_else(|e| e.into_inner());
        let (inbox, cold) = match &*wired {
            Wired::Live { .. } => return,
            Wired::Streaming(inbox) => (inbox.clone(), false),
            Wired::Cold => {
                let (inbox, answers) = channel();
                fan_out(answers, self.subscribers.clone());
                // The stream reads until its server stops answering: on a thread of its own here,
                // as a task on the page's event loop in the browser.
                #[cfg(not(target_arch = "wasm32"))]
                if let Err(e) = std::thread::Builder::new()
                    .name("opencode-events".into())
                    .spawn({
                        let (server, read, wake) = (server.clone(), inbox.clone(), wake.clone());
                        move || super::worker::read_events(&server, idle, &read, &wake)
                    })
                {
                    eprintln!("opencode-kit: couldn't spawn opencode-events thread: {e}");
                }
                #[cfg(target_arch = "wasm32")]
                super::worker::read_events(server, idle, &inbox, wake);
                (inbox, true)
            }
        };
        if cold {
            *wired = Wired::Streaming(inbox.clone());
        }
        if lanes {
            let (requests, writes) = super::worker::spawn_workers(server, &inbox, wake);
            *wired = Wired::Live { requests, writes };
        }
    }
}

/// What the lanes and the stream say, to every subscriber still listening, until the connection
/// stops; then their next send fails and they end too.
#[cfg(not(target_arch = "wasm32"))]
fn fan_out(answers: Receiver<Incoming>, subscribers: Arc<Mutex<Vec<Subscriber>>>) {
    if let Err(e) = std::thread::Builder::new().name("opencode-answers".into()).spawn(move || {
        while let Ok(first) = answers.recv() {
            let batch: Vec<Incoming> = std::iter::once(first).chain(answers.try_iter()).collect();
            let mut subs = subscribers.lock().unwrap_or_else(|e| e.into_inner());
            subs.retain(|sub| sub.send(&batch));
        }
    }) {
        eprintln!("opencode-kit: couldn't spawn opencode-answers thread: {e}");
    }
}

/// [`fan_out`] on the web, where Rune drains the connection's channel.
#[cfg(target_arch = "wasm32")]
fn fan_out(answers: Receiver<Incoming>, subscribers: Arc<Mutex<Vec<Subscriber>>>) {
    if let Err(e) = rune::task::serve("opencode-answers", answers, move |m| {
        let mut subs = subscribers.lock().unwrap_or_else(|e| e.into_inner());
        subs.retain(|sub| sub.send(std::slice::from_ref(&m)));
        std::ops::ControlFlow::Continue(())
    }) {
        eprintln!("opencode-kit: couldn't start opencode-answers task: {e}");
    }
}

/// A channel nobody answers: its receiver is gone, so a send fails at once rather than the message
/// going nowhere.
fn closed_lane<T>() -> Sender<T> {
    let (tx, rx) = channel();
    drop(rx);
    tx
}

impl Backend for HttpBackend {
    fn read(&self, path: &str) -> Result<Value, WireError> {
        self.read_within(path, Duration::from_secs(15))
    }

    fn write(&self, method: &'static str, path: &str, body: Option<Value>) -> Result<Value, WireError> {
        self.write_within(method, path, body, Duration::from_secs(15))
    }

    fn requests(&self) -> Sender<Request> {
        // A backend asked for a lane before a `Server` opened it has none to give: a closed channel
        // fails the caller's send rather than losing the request. `connect` opens first.
        match &*self.wired.lock().unwrap_or_else(|e| e.into_inner()) {
            Wired::Live { requests, .. } => requests.clone(),
            Wired::Cold | Wired::Streaming(_) => closed_lane(),
        }
    }

    fn writes(&self) -> Sender<Write> {
        match &*self.wired.lock().unwrap_or_else(|e| e.into_inner()) {
            Wired::Live { writes, .. } => writes.clone(),
            Wired::Cold | Wired::Streaming(_) => closed_lane(),
        }
    }

    fn subscribe(&self, wake: Waker) -> Receiver<Incoming> {
        let (tx, rx) = channel();
        self.subscribers.lock().unwrap_or_else(|e| e.into_inner()).push(Subscriber { tx, wake });
        rx
    }

    fn base(&self) -> &str {
        &self.base
    }

    fn http(&self) -> Option<&HttpBackend> {
        Some(self)
    }
}

impl Expect<'_> {
    /// Whether `v` proves the server took the write this expectation names, or `Err` with what came
    /// instead (`data.id`).
    pub(crate) fn check(self, v: &Value) -> Result<(), String> {
        match (self, v["data"]["id"].as_str()) {
            (Expect::Command, _) => Ok(()),
            (Expect::Prompt(Some(want)), Some(got)) if got != want => Err(format!("JSON naming message {got}, not {want}")),
            (Expect::Prompt(_), Some(_)) => Ok(()),
            (Expect::Prompt(_), None) => Err("JSON without the message's id (data.id)".into()),
        }
    }
}

/// The calls that can only be a URL's, as [`Server`]'s own: the HTTP client makes them, and a
/// backend that isn't one answers [`WireKind::Unsupported`] instead of reading its identity as a
/// URL.
impl Server {
    /// The agent a request that isn't one of the backend's own is built on (`Server::upload`).
    pub(crate) fn agent(&self) -> &ureq::Agent {
        match self.http() {
            Some(http) => http.agent(),
            None => unattached_agent(),
        }
    }

    /// Adds `headers` and `timeout` (and this server's credentials) to a request.
    pub(crate) fn dress<B>(&self, mut req: ureq::RequestBuilder<B>, headers: &[(&str, &str)], timeout: Option<Duration>) -> ureq::RequestBuilder<B> {
        if let Some(a) = &self.auth {
            req = req.header("Authorization", a);
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        req.config().timeout_global(timeout).build()
    }

    /// One request, as [`HttpBackend::exchange`].
    pub(crate) fn exchange(&self, method: &'static str, path: &str, body: Option<&[u8]>, timeout: Option<Duration>, headers: &[(&str, &str)]) -> Result<Answer, WireError> {
        match self.http() {
            Some(http) => http.exchange(method, path, body, timeout, headers),
            None => Err(not_a_url(method, path)),
        }
    }

    /// One request up to `limit` bytes, as [`HttpBackend::exchange_with_limit`].
    pub(crate) fn exchange_with_limit(&self, method: &'static str, path: &str, body: Option<&[u8]>, timeout: Option<Duration>, headers: &[(&str, &str)], limit: u64) -> Result<Answer, WireError> {
        match self.http() {
            Some(http) => http.exchange_with_limit(method, path, body, timeout, headers, limit),
            None => Err(not_a_url(method, path)),
        }
    }

    /// A GET of the backend's JSON: a URL's within `timeout`, another backend's as it answers.
    pub(crate) fn get_json(&self, path: &str, capabilities: Option<&str>, timeout: Duration) -> Result<(Value, ReadTiming), WireError> {
        match self.http() {
            Some(http) => http.get_json(path, capabilities, timeout),
            None => Ok((self.backend().read(path)?, ReadTiming::unwired())),
        }
    }

    /// A write whose body is bytes: a URL's within `timeout`, another backend's as JSON.
    pub(crate) fn write_raw(&self, method: &'static str, path: &str, body: Option<Vec<u8>>, timeout: Option<Duration>) -> Result<Value, WireError> {
        match self.http() {
            Some(http) => http.write_raw(method, path, body, timeout),
            None => self.backend().write(method, path, as_json(method, path, body)?),
        }
    }

    /// `GET path` of the backend's JSON within `timeout`, no capability header.
    pub fn get_within(&self, path: &str, timeout: Duration) -> Result<Value, WireError> {
        match self.http() {
            Some(http) => http.read_within(path, timeout),
            None => self.backend().read(path),
        }
    }

    /// Reads a session message page ([`HttpBackend::read_message_page`]).
    pub fn read_message_page(&self, path: &str, explicit_open: bool, single_message: bool) -> Result<(Value, ReadTiming), WireError> {
        match self.http() {
            Some(http) => http.read_message_page(path, explicit_open, single_message),
            None => Ok((self.read(path)?, ReadTiming::unwired())),
        }
    }

    /// Reads a session message page with inline payloads ([`HttpBackend::read_inline_page`]).
    pub(crate) fn read_inline_page(&self, path: &str, single_message: bool) -> Result<Value, WireError> {
        match self.http() {
            Some(http) => http.read_inline_page(path, single_message),
            None => self.read(path),
        }
    }

    /// Raw bytes from `path` up to `limit` bytes: a URL serves them, and nothing else does.
    pub fn get_bytes_with_limit(&self, path: &str, limit: u64) -> Result<Vec<u8>, WireError> {
        match self.http() {
            Some(http) => http.get_bytes_with_limit(path, limit),
            None => Err(not_a_url("GET", path)),
        }
    }

    /// Like [`Server::read`], waiting up to `timeout` for the answer.
    pub fn read_within(&self, path: &str, timeout: Duration) -> Result<Value, WireError> {
        match self.http() {
            Some(http) => http.read_refs_within(path, timeout),
            None => self.backend().read(path),
        }
    }

    /// Non-speculative message/inbox read for an explicitly opened session: always attaches
    /// `X-OpenCode-Capabilities: experimental-media-uri` so the server may return `media:<hash>`
    /// refs instead of multi-megabyte inline payloads (`packages/client/src/solid/data.ts`,
    /// matching `read_message_page(..., explicit_open = true, ...)`).
    pub fn read_media_refs(&self, path: &str) -> Result<Value, WireError> {
        self.read_media_refs_within(path, Duration::from_secs(15))
    }

    /// Like [`Server::read_media_refs`], waiting up to `timeout` for the answer.
    pub fn read_media_refs_within(&self, path: &str, timeout: Duration) -> Result<Value, WireError> {
        match self.http() {
            Some(http) => http.read_always_refs_within(path, timeout),
            None => self.backend().read(path),
        }
    }

    /// A quick TCP connect to this server's address, so a missing server falls back to the fixture
    /// without waiting: a backend with no URL has no address to check.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reachable(&self) -> bool {
        self.http().is_some_and(HttpBackend::reachable)
    }

    /// This server's address, when its identity is one: `None` for `acp:<provider>`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn addr(&self) -> Option<std::net::SocketAddr> {
        self.http()?.addr()
    }

    /// The server shares this machine's filesystem, so a local path means the same file there. A
    /// backend with no address is nobody's local disk.
    pub fn is_local(&self) -> bool {
        self.http().is_some_and(HttpBackend::is_local)
    }
}

/// `body` as the JSON another backend takes, or why it isn't JSON.
pub(crate) fn as_json(method: &'static str, path: &str, body: Option<Vec<u8>>) -> Result<Option<Value>, WireError> {
    body.map(|b| crate::json::from_slice(&b)).transpose().map_err(|e| WireError::new(method, path, WireKind::Shape(format!("a body that isn't JSON ({e})"))))
}

impl Answer {
    /// A redirect or an error status as the error it is; `None` for a 2xx.
    fn refusal(&self, method: &'static str, path: &str) -> Option<WireError> {
        let kind = match self.status {
            200..=299 => return None,
            300..=399 => WireKind::Redirected { status: self.status, location: self.location.clone() },
            400.. => {
                let (tag, message) = explanation(&self.content_type, &self.body);
                WireKind::Status { status: self.status, tag, message }
            }
            _ => WireKind::NotOpenCode { status: self.status, what: "an informational answer".into() },
        };
        Some(WireError::new(method, path, kind))
    }

    /// OpenCode's JSON: a 2xx with a JSON body, or `Value::Null` for its empty answers (`204`).
    pub fn json(self, method: &'static str, path: &str) -> Result<(Value, usize, Instant), WireError> {
        if let Some(e) = self.refusal(method, path) {
            return Err(e);
        }
        let parsing = Instant::now();
        let json = is_json(&self.content_type);
        if self.body.is_empty() && (self.status == 204 || json) {
            return Ok((Value::Null, 0, parsing));
        }
        if !json {
            return Err(WireError::new(method, path, WireKind::NotOpenCode { status: self.status, what: kind_of(&self.content_type, self.body.is_empty()) }));
        }
        let value = crate::json::from_slice(&self.body)
            .map_err(|e| WireError::new(method, path, WireKind::NotOpenCode { status: self.status, what: format!("JSON that doesn't parse ({e})") }))?;
        Ok((value, self.body.len(), parsing))
    }

    /// A file's bytes as OpenCode serves them (`/api/fs/read`, `/api/experimental/media`). OpenCode
    /// never serves raw bytes as a web page (it sends HTML as `text/plain`), so `text/html` or no
    /// type at all is someone else's page.
    pub fn bytes(self, method: &'static str, path: &str) -> Result<Vec<u8>, WireError> {
        if let Some(e) = self.refusal(method, path) {
            return Err(e);
        }
        let t = self.content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        if t.is_empty() || t == "text/html" {
            return Err(WireError::new(method, path, WireKind::NotOpenCode { status: self.status, what: kind_of(&self.content_type, self.body.is_empty()) }));
        }
        Ok(self.body)
    }
}

/// What an answer that isn't OpenCode's was, in words.
pub(crate) fn kind_of(content_type: &str, empty: bool) -> String {
    match content_type.split(';').next().map(str::trim).unwrap_or("") {
        "" if empty => "an empty answer".to_owned(),
        "" => "an answer with no content type".to_owned(),
        t if t.eq_ignore_ascii_case("text/html") => "a web page (text/html)".to_owned(),
        t => format!("an answer of type {t}"),
    }
}
