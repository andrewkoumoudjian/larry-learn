//! The session index: `/api/session` and `/api/session/{id}`, answered from the files.
//!
//! A session's line of the list is its header line plus whatever its mutations and last events
//! say (title, archived, viewed, outcome), so listing reads a header and a tail per file instead
//! of every transcript (`jsonl::read_head_tail`). Entries are cached in memory and kept current by
//! `Store` as it appends; [`Catalog::scan`] refills them from disk on the first read after a
//! restart. The JSON is what `model::parse_session` reads: `id`, `projectID`, `directory`,
//! `parentID`, `title`, `time{created,updated,archived,idle,busy,viewed}`, `agent`, `model`, `cost`,
//! `outcome`, `metadata`, `permissions`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::jsonl::{self, Header, Line};

/// How many sessions a list without `limit` returns: the same 500 the app asks for.
pub const DEFAULT_LIMIT: usize = 500;

/// Which way a list or a message page runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    /// Newest first: the session list and the newest message page ask for this.
    #[default]
    Desc,
    /// Oldest first: history paging.
    Asc,
}

impl Order {
    /// `order=desc` / `order=asc`, descending for anything else.
    pub fn parse(text: &str) -> Order {
        if text.eq_ignore_ascii_case("asc") { Order::Asc } else { Order::Desc }
    }
}

/// What `/api/session` filters and orders on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListQuery {
    /// `parentID=null` (top-level sessions only), `parentID=<id>` (its children), or neither.
    pub parent: Option<Option<String>>,
    /// `archived=false` (the default view), `archived=true`, or neither for both.
    pub archived: Option<bool>,
    /// A case-insensitive substring of the title or the id: the Home search box.
    pub search: Option<String>,
    pub order: Order,
    pub limit: usize,
    /// The id to page from: the page holds what sorts after it.
    pub cursor: Option<String>,
}

impl Default for ListQuery {
    fn default() -> Self {
        Self { parent: None, archived: None, search: None, order: Order::Desc, limit: DEFAULT_LIMIT, cursor: None }
    }
}

impl ListQuery {
    /// The query string the app asks with (`worker.rs:38`:
    /// `parentID=null&archived=false&order=desc&limit=500`; paging: `cursor=&limit=`).
    pub fn from_query(query: &str) -> ListQuery {
        let mut list = ListQuery::default();
        for pair in query.trim_start_matches('?').split('&') {
            let Some((key, value)) = pair.split_once('=') else { continue };
            let value = decode(value);
            match key {
                "parentID" => {
                    list.parent = Some(if value.is_empty() || value == "null" { None } else { Some(value) });
                }
                "archived" => list.archived = truthy(&value),
                "search" => list.search = Some(value).filter(|value| !value.is_empty()),
                "order" => list.order = Order::parse(&value),
                "limit" => list.limit = value.parse().unwrap_or(DEFAULT_LIMIT),
                "cursor" => list.cursor = Some(value).filter(|value| !value.is_empty()),
                _ => {}
            }
        }
        list
    }
}

/// One session as the list needs it.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Larry's session id, also the file's name.
    pub id: String,
    /// The file behind it.
    pub path: PathBuf,
    /// The subject directory the agent runs in.
    pub directory: String,
    /// The project it belongs to: the subject's slug, or a session that belongs to no subject.
    pub project: String,
    pub header: Header,
    /// Its title now, after any renames.
    pub title: String,
    pub created: i64,
    /// When anything last happened in it.
    pub updated: i64,
    /// The session that spawned it, for a subagent session.
    pub parent: Option<String>,
    /// When it was archived, and so hidden from the default list.
    pub archived: Option<i64>,
    pub metadata: Value,
    /// How its last run ended: `succeeded`, `failed` or `interrupted`.
    pub outcome: Option<String>,
    /// When its latest run started.
    pub busy: Option<i64>,
    /// When it last went idle.
    pub idle: Option<i64>,
    /// When someone last opened it.
    pub viewed: Option<i64>,
    /// How many events its file holds.
    pub events: u64,
    /// How many bytes its file is.
    pub bytes: u64,
}

impl Entry {
    /// An entry for a session just created from `header`.
    pub fn new(id: String, path: PathBuf, header: Header) -> Entry {
        let directory = if header.cwd.is_empty() { subject_of(&path) } else { header.cwd.clone() };
        let project = header.subject.clone().filter(|subject| !subject.is_empty()).unwrap_or_else(|| slug(&directory));
        let created = header.created;
        let title = if header.title.is_empty() { id.clone() } else { header.title.clone() };
        Entry {
            id,
            path,
            project,
            directory,
            parent: header.parent.clone(),
            title,
            created,
            updated: created,
            header,
            archived: None,
            metadata: Value::Null,
            outcome: None,
            busy: None,
            idle: None,
            viewed: None,
            events: 0,
            bytes: 0,
        }
    }

    /// One session file, read from its header and tail.
    pub(super) fn read(path: &Path) -> Option<Entry> {
        let (header, lines) = jsonl::read_head_tail(path);
        let header = header?;
        let id = if header.session_id.is_empty() {
            path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_owned()
        } else {
            header.session_id.clone()
        };
        let mut entry = Entry::new(id, path.to_path_buf(), header);
        entry.bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        entry.absorb(&lines);
        Some(entry)
    }

    /// Applies the lines a read brought back: mutations first, then the events' outcome.
    fn absorb(&mut self, lines: &[Line]) {
        for line in lines {
            match line {
                Line::Event { ty, at, .. } => {
                    self.events = self.events.saturating_add(1);
                    self.touch(ty, *at);
                }
                Line::Mutation { kind, at, line } => self.change(kind, *at, line),
                Line::Header(_) | Line::Unknown(_) => {}
            }
        }
    }

    /// One event's effect on the list: when it happened and how the run stood afterwards.
    pub(super) fn touch(&mut self, ty: &str, at: i64) {
        if at > 0 {
            self.updated = self.updated.max(at);
        }
        match ty {
            "session.execution.succeeded" => self.outcome = Some("succeeded".to_owned()),
            "session.execution.failed" => self.outcome = Some("failed".to_owned()),
            "session.execution.interrupted" => self.outcome = Some("interrupted".to_owned()),
            "session.prompted" | "session.user.message" | "session.step.started" => self.busy = Some(at),
            _ => {}
        }
        if matches!(ty, "session.execution.succeeded" | "session.execution.failed" | "session.execution.interrupted") {
            self.idle = Some(at);
        }
    }

    /// One store-side change (`rename`, `archive`, `unarchive`, `metadata`, `view`, `acp`).
    pub(super) fn change(&mut self, kind: &str, at: i64, line: &Value) {
        match kind {
            "rename" => {
                if let Some(title) = line["title"].as_str().filter(|title| !title.is_empty()) {
                    self.title = title.to_owned();
                }
            }
            "archive" => self.archived = Some(at),
            "unarchive" => self.archived = None,
            "metadata" => {
                if line["metadata"].is_object() {
                    self.metadata = line["metadata"].clone();
                }
            }
            "view" => self.viewed = Some(at),
            "acp" => {
                if let Some(acp) = line["acpSessionId"].as_str() {
                    self.header.acp_session_id = Some(acp.to_owned());
                }
            }
            _ => {}
        }
        if at > 0 {
            self.updated = self.updated.max(at);
        }
    }

    /// The session's `SessionInfo` JSON, as `/api/session` returns it.
    pub fn info(&self) -> Value {
        let mut time = json!({ "created": self.created, "updated": self.updated });
        for (key, value) in [("archived", self.archived), ("idle", self.idle), ("busy", self.busy), ("viewed", self.viewed)] {
            if let Some(value) = value {
                time[key] = value.into();
            }
        }
        let mut info = json!({
            "id": self.id.clone(),
            "projectID": self.project.clone(),
            "directory": self.directory.clone(),
            // What `SessionInfo::directory` is parsed from (`parse.rs:22`).
            "location": { "directory": self.directory.clone() },
            "path": self.path.to_string_lossy(),
            "parentID": self.parent.clone(),
            "title": self.title.clone(),
            "time": time,
            "agent": self.header.agent.clone(),
            "model": {
                "id": self.header.model.clone(),
                "providerID": self.header.provider.clone(),
                "variant": "",
            },
            "cost": 0.0,
            "metadata": self.metadata.clone(),
            "permissions": [],
        });
        if let Some(outcome) = &self.outcome {
            info["outcome"] = outcome.clone().into();
        }
        if let Some(acp) = &self.header.acp_session_id {
            info["acpSessionId"] = acp.clone().into();
        }
        if let Some(mode) = &self.header.mode {
            info["mode"] = mode.clone().into();
        }
        info
    }
}

/// The sessions the store knows: their files, headers and list state, kept in memory.
#[derive(Debug, Default)]
pub(super) struct Catalog {
    /// The `sessions` directories a scan reads.
    dirs: Vec<PathBuf>,
    entries: HashMap<String, Entry>,
    /// Whether the directories have been read since the last change made outside the store.
    scanned: bool,
}

impl Catalog {
    pub(super) fn with_dirs(dirs: Vec<PathBuf>) -> Catalog {
        Catalog { dirs, entries: HashMap::new(), scanned: false }
    }

    /// Adds a `sessions` directory to scan, for a subject being created in.
    pub(super) fn add_dir(&mut self, dir: PathBuf) {
        if !self.dirs.contains(&dir) {
            self.dirs.push(dir);
            self.scanned = false;
        }
    }

    /// Reads every session file once: headers and tails, not transcripts.
    pub(super) fn scan(&mut self) {
        if self.scanned {
            return;
        }
        self.scanned = true;
        for dir in self.dirs.clone() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("jsonl"))
                .collect();
            paths.sort();
            for path in paths {
                if let Some(entry) = Entry::read(&path) {
                    self.entries.entry(entry.id.clone()).or_insert(entry);
                }
            }
        }
    }

    /// Drops every cached entry, so the next read scans the files again.
    pub(super) fn forget(&mut self) {
        self.entries.clear();
        self.scanned = false;
    }

    pub(super) fn insert(&mut self, entry: Entry) {
        self.entries.insert(entry.id.clone(), entry);
    }

    pub(super) fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id)
    }

    pub(super) fn entry_mut(&mut self, id: &str) -> Option<&mut Entry> {
        self.entries.get_mut(id)
    }

    pub(super) fn remove(&mut self, id: &str) -> Option<Entry> {
        self.entries.remove(id)
    }

    /// The file behind `id`: from the cache, from a scan, or from disk when it was written since.
    pub(super) fn locate(&mut self, id: &str) -> Option<PathBuf> {
        if let Some(entry) = self.entries.get(id) {
            return Some(entry.path.clone());
        }
        self.scan();
        if let Some(entry) = self.entries.get(id) {
            return Some(entry.path.clone());
        }
        let name = format!("{}.jsonl", super::file_name(id));
        for dir in self.dirs.clone() {
            let path = dir.join(&name);
            if path.is_file() {
                self.reload_path(&path);
                return Some(path);
            }
        }
        None
    }

    fn reload_path(&mut self, path: &Path) {
        if let Some(entry) = Entry::read(path) {
            self.entries.insert(entry.id.clone(), entry);
        }
    }

    /// The sessions a query keeps, ordered and cut to its limit.
    pub(super) fn list(&mut self, query: &ListQuery) -> Vec<Entry> {
        self.scan();
        let search = query.search.as_ref().map(|search| search.to_lowercase()).filter(|search| !search.is_empty());
        let mut out: Vec<Entry> = self
            .entries
            .values()
            .filter(|entry| match &query.parent {
                Some(None) => entry.parent.is_none(),
                Some(Some(parent)) => entry.parent.as_deref() == Some(parent.as_str()),
                None => true,
            })
            .filter(|entry| match query.archived {
                Some(true) => entry.archived.is_some(),
                Some(false) => entry.archived.is_none(),
                None => true,
            })
            .filter(|entry| {
                search.as_ref().is_none_or(|search| {
                    entry.title.to_lowercase().contains(search) || entry.id.to_lowercase().contains(search)
                })
            })
            .cloned()
            .collect();
        out.sort_by(|a, b| match query.order {
            Order::Desc => (b.updated, &b.id).cmp(&(a.updated, &a.id)),
            Order::Asc => (a.updated, &a.id).cmp(&(b.updated, &b.id)),
        });
        if let Some(cursor) = query.cursor.as_ref().filter(|cursor| !cursor.is_empty())
            && let Some(at) = out.iter().position(|entry| &entry.id == cursor)
        {
            out.drain(..=at);
        }
        out.truncate(query.limit.max(1));
        out
    }
}

/// The subject directory a session file belongs to (`<subject>/sessions/<id>.jsonl`).
fn subject_of(path: &Path) -> String {
    path.parent().and_then(Path::parent).map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A directory's own name: the subject's slug.
fn slug(directory: &str) -> String {
    Path::new(directory).file_name().and_then(|name| name.to_str()).unwrap_or_default().to_owned()
}

/// `true`/`false` from a query string; nothing when it says neither.
fn truthy(text: &str) -> Option<bool> {
    match text {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// Percent-decoding, as a query string carries a search term.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' if at + 3 <= bytes.len() => {
                let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).ok().and_then(|hex| u8::from_str_radix(hex, 16).ok());
                match hex {
                    Some(byte) => {
                        out.push(byte);
                        at += 3;
                    }
                    None => {
                        out.push(b'%');
                        at += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                at += 1;
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
