//! `sessions/<id>.jsonl`, the session file: a header line, then one line per event and change.
//!
//! ```text
//! {"type":"header","sessionId":"ses_…","cwd":"…","agent":"build","model":"…","provider":"opencode","created":1759…,"title":"…"}
//! {"type":"event","ty":"session.step.started","data":{…},"at":1759…}
//! {"type":"rename","title":"Ownership: moves","at":1759…}
//! ```
//!
//! Append-only and never rewritten: a line either lands whole or is torn at the end of the file,
//! and [`read_lines`] drops a torn line instead of failing, because the app can be killed mid-turn
//! (`PLAN.md` §3, `BACKEND_SEAM.md` §4 "WP-C"). The events are stored as the timeline applied them,
//! so `fold` can rebuild the same transcript from them later.

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use serde_json::{Value, json};

/// How much of a file's tail an index scan reads (`read_head_tail`).
const TAIL_BYTES: u64 = 32 * 1024;

/// Files up to this size are scanned whole, so a mutation older than the tail is never missed.
const WHOLE_BYTES: u64 = 512 * 1024;

/// Mutations a file can carry besides its events: store-side changes with no ACP method behind
/// them (`BACKEND_SEAM.md` §3.5 "Fork / archive / metadata").
const MUTATIONS: [&str; 7] = ["rename", "archive", "unarchive", "metadata", "view", "fork", "acp"];

/// The first line of every session file: who the session is, before any event.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    /// Larry's id for the session, also the file's name (`ses_…`).
    pub session_id: String,
    /// The subject directory the agent runs in: one class per directory.
    pub cwd: String,
    /// Larry's mode or the agent's mode for it (`learn`, `build`, …).
    pub agent: String,
    /// The model id the session started on.
    pub model: String,
    /// The provider that model came from.
    pub provider: String,
    /// When the session was created, in epoch milliseconds.
    pub created: i64,
    /// The title the session was created with; `rename` lines carry later ones.
    pub title: String,
    /// The agent's own ACP session id when Larry made the id itself: it is what `session/load`
    /// takes, so it is kept even when the two differ.
    pub acp_session_id: Option<String>,
    /// The session that spawned this one, for a subagent session.
    pub parent: Option<String>,
    /// The subject's slug (`<library>/<slug>`): the project the session belongs to.
    pub subject: Option<String>,
    /// Larry's pedagogical mode (Learn, Review, …), which no provider mode maps onto.
    pub mode: Option<String>,
}

impl Header {
    /// The header line.
    pub fn to_value(&self) -> Value {
        let mut v = json!({
            "type": "header",
            "sessionId": self.session_id.clone(),
            "cwd": self.cwd.clone(),
            "agent": self.agent.clone(),
            "model": self.model.clone(),
            "provider": self.provider.clone(),
            "created": self.created,
            "title": self.title.clone(),
        });
        optional(&mut v, "acpSessionId", self.acp_session_id.as_deref());
        optional(&mut v, "parentID", self.parent.as_deref());
        optional(&mut v, "subject", self.subject.as_deref());
        optional(&mut v, "mode", self.mode.as_deref());
        v
    }

    /// A header line read back. A line with no `type`, or an older `{"type":"meta"}` line from
    /// `larry-library`'s writer, reads as a header too, so a file written before this shape still
    /// lists instead of vanishing from the session list.
    pub fn from_value(v: &Value) -> Option<Header> {
        let id = match s(&v["sessionId"]) {
            empty if empty.is_empty() => s(&v["id"]),
            named => named,
        };
        if id.is_empty() {
            return None;
        }
        Some(Header {
            session_id: id,
            cwd: s(&v["cwd"]),
            agent: s(&v["agent"]),
            model: s(&v["model"]),
            provider: s(&v["provider"]),
            created: i(&v["created"]).max(i(&v["time"]["created"])),
            title: s(&v["title"]),
            acp_session_id: text(&v["acpSessionId"]),
            parent: text(&v["parentID"]),
            subject: text(&v["subject"]),
            mode: text(&v["mode"]),
        })
    }
}

/// One parsed line of a session file.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// The header line.
    Header(Header),
    /// One translated event, with the `ty` and the exact `data` the timeline applied.
    Event { ty: String, data: Value, at: i64 },
    /// One store-side change (`rename`, `archive`, `unarchive`, `metadata`, `view`, `fork`, `acp`).
    Mutation { kind: String, at: i64, line: Value },
    /// A line this build does not know. Kept, ignored: a newer app's lines do not break the fold.
    Unknown(Value),
}

impl Line {
    /// One line, or `None` when it is not JSON at all (a torn write) or not an object.
    pub(super) fn parse(line: &str) -> Option<Line> {
        let value: Value = serde_json::from_str(line).ok()?;
        if !value.is_object() {
            return None;
        }
        let typed = s(&value["type"]);
        let at = i(&value["at"]);
        Some(match typed.as_str() {
            "header" | "meta" => Line::Header(Header::from_value(&value)?),
            "event" => Line::Event {
                ty: s(&value["ty"]),
                data: value.get("data").cloned().unwrap_or(Value::Null),
                at,
            },
            kind if MUTATIONS.contains(&kind) => Line::Mutation { kind: kind.to_owned(), at, line: value },
            _ => Line::Unknown(value),
        })
    }
}

/// Every complete line of a session file, in order. A torn last line (the app was killed between
/// two writes) and any other unparsable line are dropped: what landed is the transcript.
pub fn read_lines(path: &Path) -> Vec<Line> {
    let Ok(file) = std::fs::File::open(path) else { return Vec::new() };
    let mut out = Vec::new();
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(parsed) = Line::parse(&line) {
            out.push(parsed);
        }
    }
    out
}

/// The header line and the last lines of a session file: what the index needs to list a session
/// without reading a whole transcript. Files up to [`WHOLE_BYTES`] are read whole, so a mutation
/// older than the tail is still applied.
pub(super) fn read_head_tail(path: &Path) -> (Option<Header>, Vec<Line>) {
    let Ok(mut file) = std::fs::File::open(path) else { return (None, Vec::new()) };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len <= WHOLE_BYTES {
        let mut lines = read_lines(path).into_iter();
        let header = match lines.next() {
            Some(Line::Header(header)) => Some(header),
            _ => None,
        };
        return (header, lines.collect());
    }
    let mut first = String::new();
    if BufReader::new(&file).read_line(&mut first).is_err() {
        return (None, Vec::new());
    }
    let header = match Line::parse(first.trim_end()) {
        Some(Line::Header(header)) => Some(header),
        _ => None,
    };
    let start = len.saturating_sub(TAIL_BYTES);
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(start)).is_err() || file.read_to_end(&mut bytes).is_err() {
        return (header, Vec::new());
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // The first line of the tail is a fragment of a line whose start was not read: skip it.
    let text = match text.find('\n') {
        Some(end) if start > 0 => &text[end + 1..],
        _ => text.as_str(),
    };
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(parsed) = Line::parse(line) {
            out.push(parsed);
        }
    }
    (header, out)
}

/// Appends one line to a session file, creating it and its directory when they are not there yet.
///
/// One `write` syscall per line reaches the kernel before it returns, so a killed app keeps every
/// line it acknowledged; a power cut may lose the tail, and either way the file stays parseable
/// because a torn line is the last one. `flush` is the file's own no-op, kept as the contract the
/// caller reads ("flush per line"): buffering would be here, and there is none.
pub fn append(path: &Path, line: &Value) -> std::io::Result<u64> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut buf = serde_json::to_vec(line).map_err(std::io::Error::other)?;
    buf.push(b'\n');
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(&buf)?;
    file.flush()?;
    Ok(buf.len() as u64)
}

/// A string field, empty when absent.
pub(super) fn s(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// A string field, when it is one and not empty.
pub(super) fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.is_empty()).map(str::to_owned)
}

/// An integer field, zero when absent.
pub(super) fn i(value: &Value) -> i64 {
    value.as_i64().unwrap_or(0)
}

/// Sets `key` on an object when there is something to set.
fn optional(value: &mut Value, key: &str, field: Option<&str>) {
    if let Some(text) = field.filter(|text| !text.is_empty()) {
        value[key] = text.into();
    }
}
