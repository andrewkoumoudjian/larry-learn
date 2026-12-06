//! WP-C: session persistence — `<subject>/sessions/<id>.jsonl`, the session index and its pages.
//!
//! The store is the answer to the two reads the ACP backend cannot ask an agent for
//! (`BACKEND_SEAM.md` §3.3): `/api/session` (the session index) and
//! `/api/session/{id}/message` (transcript pages). It is fed the same `Incoming::Event`s the
//! timeline applies, one line each, and folds them back into the pages later, so a session
//! survives a provider restart and can be replayed into a fresh agent session with
//! [`Store::replay_preamble`] (`PLAN.md` §3, `BACKEND_SEAM.md` §3.5, §4 "WP-C").
//!
//! ```text
//! <library>/<subject>/sessions/<id>.jsonl   one file per session (jsonl::Header, then lines)
//! ```
//!
//! Layout: [`jsonl`] is the file format, [`writer`] the per-file append-only state machine,
//! [`fold`] the events → page fold, [`index`] the list (`SessionInfo` JSON and filters), and
//! [`replay`] the recap a reopened session is seeded with.
//!
//! Concurrency: every entry point takes one mutex, so the agent's pump thread may append while the
//! UI thread lists or folds. [`Store`] is `Send + Sync`, holds no file handle between calls, and
//! never leaves a half line on disk except a torn last one after the process is killed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};

mod fold;
mod index;
mod jsonl;
mod replay;
mod writer;

pub use index::{DEFAULT_LIMIT, Entry, ListQuery, Order};
pub use jsonl::Header;
use jsonl::Line;
pub use writer::{Writer, WriterEffect, WriterEvent};

use index::Catalog;

/// A clock the store stamps lines with, in epoch milliseconds. A fixture or a replay passes its
/// own to [`Store::with_clock`]; the app passes nothing.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The sessions of a library on disk: their files, their index and their pages.
///
/// One store serves a whole library (`<library>/<subject>/sessions/<id>.jsonl`); one rooted at a
/// single subject directory works the same way. It is `Send + Sync`: the pump thread appends while
/// the UI thread reads, behind one mutex.
pub struct Store {
    root: PathBuf,
    clock: Clock,
    inner: Mutex<Inner>,
}

/// What the mutex guards.
#[derive(Default)]
struct Inner {
    catalog: Catalog,
    /// One writer per session that has been appended to in this process.
    writers: HashMap<String, Writer>,
}

impl Store {
    /// Opens the store at a library root (or at one subject directory): the transcripts already on
    /// disk are listed on the first read.
    pub fn open(root: impl Into<PathBuf>) -> Store {
        let clock: Clock = Arc::new(wall_ms);
        Store::with_clock(root, clock)
    }

    /// Opens the store at `root`, taking the time from `clock`.
    pub fn with_clock(root: impl Into<PathBuf>, clock: Clock) -> Store {
        let root = root.into();
        let dirs = sessions_dirs(&root);
        Store {
            root,
            clock,
            inner: Mutex::new(Inner { catalog: Catalog::with_dirs(dirs), writers: HashMap::new() }),
        }
    }

    /// The library root (or subject directory) it was opened at.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The `sessions` directory a subject's transcripts live in.
    pub fn sessions_dir(&self, subject: &Path) -> PathBuf {
        sessions_of(subject)
    }

    /// Forgets the cached index: the next read scans every session file again.
    pub fn refresh(&self) {
        let mut inner = self.lock();
        inner.catalog.forget();
    }

    /// Starts a session: writes its header line and answers with its id.
    ///
    /// Larry allocates the id itself (`ses_…`, time-sortable) unless [`Header::session_id`] already
    /// names one; the agent's own ACP session id goes in [`Header::acp_session_id`], because that
    /// is what `session/load` takes when the agent supports it (`BACKEND_SEAM.md` §3.5).
    pub fn create(&self, subject_dir: &Path, header: Header) -> String {
        let at = (self.clock)();
        let mut header = header;
        if header.created == 0 {
            header.created = at;
        }
        if header.session_id.is_empty() {
            header.session_id = opencode_kit::client::session_id();
        }
        let id = header.session_id.clone();
        let dir = sessions_of(subject_dir);
        let path = dir.join(format!("{}.jsonl", file_name(&id)));
        let bytes = jsonl::append(&path, &header.to_value()).unwrap_or(0);
        let mut entry = Entry::new(id.clone(), path.clone(), header);
        entry.bytes = bytes;
        entry.updated = at;
        let mut inner = self.lock();
        inner.catalog.add_dir(dir);
        inner.catalog.insert(entry);
        inner.writers.insert(id.clone(), Writer::after_header(path, bytes));
        id
    }

    /// Copies a session's lines up to `upto` — a message id, everything before it — into a new
    /// session whose header names the source. This is the store-only fork ACP has no method for
    /// (`BACKEND_SEAM.md` §3.5); `None` when the source or its file is missing.
    pub fn fork(&self, id: &str, upto: Option<&str>) -> Option<String> {
        let at = (self.clock)();
        let (source, lines) = {
            let inner = self.lock();
            let source = inner.catalog.entry(id)?.clone();
            let lines = jsonl::read_lines(&source.path);
            (source, lines)
        };
        let messages = fold::messages(&lines);
        let upto = upto.filter(|upto| !upto.is_empty());
        let keep: Vec<String> = messages
            .iter()
            .filter_map(|message| message["id"].as_str())
            .filter(|message| upto.is_none_or(|upto| *message < upto))
            .map(str::to_owned)
            .collect();
        let mut header = source.header.clone();
        header.session_id = opencode_kit::client::session_id();
        header.created = at;
        header.acp_session_id = None;
        header.title = match source.title.is_empty() {
            true => "fork".to_owned(),
            false => format!("{} (fork)", source.title),
        };
        let fork_id = header.session_id.clone();
        let dir = sessions_of(Path::new(&source.directory));
        let path = dir.join(format!("{}.jsonl", file_name(&fork_id)));
        let mut bytes = jsonl::append(&path, &header.to_value()).ok()?;
        for line in lines.iter().skip(1) {
            let Line::Event { ty, data, at } = line else { continue };
            // A mutation belongs to the session it was made on; an event of a message past the cut
            // ends the copy, and the events of a turn are always in the order the turn ran.
            if let Some(message) = event_message(data)
                && !keep.iter().any(|kept| kept == message)
            {
                break;
            }
            bytes += jsonl::append(&path, &json!({ "type": "event", "ty": ty, "data": data, "at": at })).ok()?;
        }
        let mut entry = Entry::new(fork_id.clone(), path.clone(), header);
        entry.bytes = bytes;
        entry.updated = at;
        let mut inner = self.lock();
        inner.catalog.add_dir(dir);
        inner.catalog.insert(entry);
        inner.writers.insert(fork_id.clone(), Writer::after_header(path, bytes));
        Some(fork_id)
    }

    /// Removes a session and its file.
    pub fn delete(&self, id: &str) -> bool {
        let mut inner = self.lock();
        let Some(entry) = inner.catalog.remove(id) else { return false };
        inner.writers.remove(id);
        std::fs::remove_file(&entry.path).is_ok()
    }

    /// Hides a session from the default list, as `time.archived` does.
    pub fn archive(&self, id: &str) -> bool {
        self.change_with(id, "archive", Value::Null)
    }

    /// Puts an archived session back in the list.
    pub fn unarchive(&self, id: &str) -> bool {
        self.change_with(id, "unarchive", Value::Null)
    }

    /// Retitles a session.
    pub fn rename(&self, id: &str, title: &str) -> bool {
        self.change_with(id, "rename", json!({ "title": title }))
    }

    /// Replaces a session's `metadata`, which the list shows and children inherit.
    pub fn set_metadata(&self, id: &str, metadata: &Value) -> bool {
        self.change_with(id, "metadata", json!({ "metadata": metadata }))
    }

    /// Records that someone opened the session (`time.viewed`): what "unread" is measured from.
    pub fn mark_viewed(&self, id: &str) -> bool {
        self.change_with(id, "view", Value::Null)
    }

    /// Records the agent's own ACP session id, once `session/new` answered with one.
    pub fn record_acp_session(&self, id: &str, acp_session_id: &str) -> bool {
        self.change_with(id, "acp", json!({ "acpSessionId": acp_session_id }))
    }

    /// Appends one translated event, exactly as the timeline applied it. False when the session is
    /// unknown or its file can no longer be written.
    pub fn append(&self, session: &str, ty: &str, data: &Value) -> bool {
        let at = (self.clock)();
        let line = json!({ "type": "event", "ty": ty, "data": data, "at": at });
        let mut inner = self.lock();
        let written = put(&mut inner, session, line);
        if written
            && let Some(entry) = inner.catalog.entry_mut(session)
        {
            entry.events = entry.events.saturating_add(1);
            entry.touch(ty, at);
        }
        written
    }

    /// Ends a session's writer: the file is final, and late events are dropped rather than
    /// appended after it (a `session/close`, or the process saying goodbye).
    pub fn close(&self, session: &str) {
        let mut inner = self.lock();
        if let Some(writer) = inner.writers.get_mut(session) {
            drop(writer::step(writer, WriterEvent::Close));
        }
    }

    /// `/api/session`: the index, filtered and ordered — `{ "data": [SessionInfo…] }`.
    pub fn list(&self, query: &ListQuery) -> Value {
        json!({ "data": self.rows(query) })
    }

    /// The session rows a query keeps, without the endpoint's envelope.
    pub fn rows(&self, query: &ListQuery) -> Vec<Value> {
        let mut inner = self.lock();
        inner.catalog.list(query).iter().map(|entry| entry.info()).collect()
    }

    /// `/api/session?…`, straight from the query string the app asks with: the read router's entry
    /// point (`worker.rs:38`: `parentID=null&archived=false&order=desc&limit=500`).
    pub fn list_query(&self, query: &str) -> Value {
        self.list(&ListQuery::from_query(query))
    }

    /// `/api/session/{id}`: one session's `SessionInfo`, or `None` when there is no such session.
    pub fn get(&self, id: &str) -> Option<Value> {
        let mut inner = self.lock();
        inner.catalog.locate(id)?;
        inner.catalog.entry(id).map(|entry| entry.info())
    }

    /// Whether the store knows the session.
    pub fn exists(&self, id: &str) -> bool {
        let mut inner = self.lock();
        inner.catalog.locate(id).is_some()
    }

    /// The header a session was created with.
    pub fn header(&self, id: &str) -> Option<Header> {
        let mut inner = self.lock();
        inner.catalog.locate(id)?;
        inner.catalog.entry(id).map(|entry| entry.header.clone())
    }

    /// The agent's ACP session id, which `session/load` takes, when the agent gave one.
    pub fn acp_session(&self, id: &str) -> Option<String> {
        self.header(id).and_then(|header| header.acp_session_id)
    }

    /// `/api/session/{id}/message`: one page of a session's messages, folded from its events —
    /// `{ "data": [Message…] }`, newest first for the page opening a session asks for
    /// (`Request::Session`: `limit=80&order=desc`).
    pub fn page(&self, id: &str, limit: usize, order: Order, cursor: Option<&str>) -> Value {
        fold::page(&self.transcript(id), limit, order, cursor)
    }

    /// The same page, straight from a query string (`limit=80&order=desc&cursor=…`).
    pub fn page_query(&self, id: &str, query: &str) -> Value {
        let query = ListQuery::from_query(query);
        self.page(id, query.limit, query.order, query.cursor.as_deref())
    }

    /// A session's whole transcript, folded from its events (empty when it has none).
    pub fn transcript(&self, id: &str) -> Vec<Value> {
        let path = {
            let mut inner = self.lock();
            inner.catalog.locate(id)
        };
        match path {
            Some(path) => fold::messages(&jsonl::read_lines(&path)),
            None => Vec::new(),
        }
    }

    /// `/api/session/{id}/message/{message}`: one message, for a history jump target.
    pub fn message(&self, id: &str, message: &str) -> Option<Value> {
        fold::message(&self.transcript(id), message)
    }

    /// A short plain-text recap of a session, to seed a fresh ACP session where the agent has no
    /// `session/load` (`BACKEND_SEAM.md` §3.5 "preamble replay"). It is meant to be sent as the
    /// first prompt's preamble, so it stays small: the title and the last exchanges.
    pub fn replay_preamble(&self, id: &str) -> String {
        let title = {
            let mut inner = self.lock();
            inner.catalog.locate(id);
            inner.catalog.entry(id).map(|entry| entry.title.clone()).unwrap_or_default()
        };
        replay::preamble(&title, &self.transcript(id))
    }

    /// The sessions whose file could not be written since it failed, with the error: a full disk is
    /// reported rather than silently losing a turn.
    pub fn failures(&self) -> Vec<(String, String)> {
        let inner = self.lock();
        let mut out: Vec<(String, String)> = inner
            .writers
            .iter()
            .filter_map(|(id, writer)| match writer {
                Writer::Failed { error, .. } => Some((id.clone(), error.clone())),
                _ => None,
            })
            .collect();
        out.sort();
        out
    }

    /// The one place a mutation is written and its effect applied to the cached list.
    fn change_with(&self, id: &str, kind: &str, body: Value) -> bool {
        let at = (self.clock)();
        let mut line = match body {
            body @ Value::Object(_) => body,
            _ => json!({}),
        };
        line["type"] = kind.into();
        line["at"] = at.into();
        let mut inner = self.lock();
        if !put(&mut inner, id, line.clone()) {
            return false;
        }
        if let Some(entry) = inner.catalog.entry_mut(id) {
            entry.change(kind, at, &line);
        }
        true
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl crate::read::SessionStore for Store {
    fn list(&self) -> Vec<Value> {
        // The router filters `parentID`, `archived` and `search` itself, so this is every session,
        // newest activity first.
        self.rows(&ListQuery { limit: usize::MAX, ..ListQuery::default() })
    }

    fn get(&self, id: &str) -> Option<Value> {
        Store::get(self, id)
    }

    fn messages(&self, id: &str, limit: Option<usize>, cursor: Option<&str>, newest_first: bool) -> Vec<Value> {
        let order = match newest_first {
            true => Order::Desc,
            false => Order::Asc,
        };
        fold::page_messages(&self.transcript(id), limit.unwrap_or(usize::MAX), order, cursor)
    }

    fn append(&self, session: &str, ty: &str, data: &Value) {
        Store::append(self, session, ty, data);
    }
}

/// Appends one line through the writer's state machine and runs the effects it returns.
fn put(inner: &mut Inner, id: &str, line: Value) -> bool {
    let Some(path) = inner.catalog.locate(id) else { return false };
    let writer = inner.writers.entry(id.to_owned()).or_insert_with(|| Writer::at(path));
    if writer.done() {
        return false;
    }
    let effects = writer::step(writer, WriterEvent::Append(line));
    let Some(WriterEffect::Write { path, line }) = effects.into_iter().next() else { return false };
    match jsonl::append(&path, &line) {
        Ok(written) => {
            for effect in writer::step(writer, WriterEvent::Wrote { bytes: written }) {
                if let WriterEffect::Wrote { bytes, .. } = effect
                    && let Some(entry) = inner.catalog.entry_mut(id)
                {
                    entry.bytes = bytes;
                }
            }
            true
        }
        Err(error) => {
            drop(writer::step(writer, WriterEvent::Fault(error.to_string())));
            false
        }
    }
}

/// The message an event touches, when it names one: what a fork cuts on.
fn event_message(data: &Value) -> Option<&str> {
    data["assistantMessageID"].as_str().or_else(|| data["messageID"].as_str()).filter(|id| !id.is_empty())
}

/// The `sessions` directories under a store root: the root's own and each subject's.
fn sessions_dirs(root: &Path) -> Vec<PathBuf> {
    let own = root.join("sessions");
    let mut dirs = Vec::new();
    if own.is_dir() {
        dirs.push(own.clone());
    }
    if let Ok(entries) = std::fs::read_dir(root) {
        let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        children.sort();
        for child in children {
            let sessions = child.join("sessions");
            if sessions.is_dir() && !dirs.contains(&sessions) {
                dirs.push(sessions);
            }
        }
    }
    if dirs.is_empty() {
        // Nothing on disk yet: `<root>/sessions` is where a session written without a subject
        // directory goes, and the first subject created adds its own.
        dirs.push(own);
    }
    dirs
}

/// The `sessions` directory of a subject, given either the subject or its `sessions` directory.
fn sessions_of(subject: &Path) -> PathBuf {
    if subject.file_name().and_then(|name| name.to_str()) == Some("sessions") {
        return subject.to_path_buf();
    }
    subject.join("sessions")
}

/// A session id as the file name that holds it: never escapes its directory, and a `.`-leading id
/// cannot hide the file (`larry_library::paths::safe_id`'s rule, kept here so the store owes no
/// other crate a dependency).
fn file_name(id: &str) -> String {
    let mut out: String = id
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' { ch } else { '_' })
        .collect();
    while out.starts_with('.') {
        out.remove(0);
    }
    if out.is_empty() { "untitled".to_owned() } else { out }
}

/// The process clock, in epoch milliseconds. This is the one place the crate reads wall time
/// (`clippy.toml`): every session timestamp is stamped here, and a caller with a fixture clock
/// passes its own to [`Store::with_clock`].
#[allow(clippy::disallowed_methods)]
fn wall_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as i64)
}
