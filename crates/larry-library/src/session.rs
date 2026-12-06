//! `sessions/<id>.jsonl`: the session transcripts, **read**.
//!
//! The writer of record is `larry-backend`'s store
//! (`crates/larry-backend/src/store/jsonl.rs`, `Header` and `Line`): one header line, then one line
//! per event and per store-side change.
//!
//! ```text
//! {"type":"header","sessionId":"ses_…","cwd":"…","agent":"learn","model":"…","provider":"…","created":1759…,"title":"…"}
//! {"type":"event","ty":"session.prompted","data":{…},"at":1759…}
//! {"type":"rename","title":"Ownership: moves","at":1759…}
//! ```
//!
//! This crate is the read model and cannot depend on `larry-backend` (the layering forbids it), so
//! the shapes are mirrored here as the smallest structs that read them: a file the store writes lists
//! unchanged. Nothing here writes a session — two writers is how one transcript grew two formats.
//!
//! A file written before the store existed still lists: its `{"type":"meta","id","title","updated"}`
//! first line reads as a header, and the RFC 3339 `updated` it carries stands in for the millisecond
//! stamps it never had. A line that does not parse is dropped, not fatal, for the same reason the
//! store drops a torn last line: the app can be killed mid-write. `sittings.jsonl` is the sitting
//! index beside the transcripts (§16), never a session.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::date;
use crate::error::Result;
use crate::paths;

/// The sitting index's file name, beside the session transcripts (`sessions/sittings.jsonl`, §16).
/// It is not a session and must not be listed as one.
pub const SITTING_INDEX_FILE: &str = "sittings.jsonl";

/// A session file as the dashboard needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionInfo {
    /// The session id, also the file name stem.
    pub id: String,
    /// The title shown in the list: the header's, then the last `rename` line's.
    pub title: String,
    /// When it started, RFC 3339 (the store's epoch milliseconds, converted).
    pub created: String,
    /// Last activity, RFC 3339: the newest `at` in the file.
    pub updated: String,
    /// The mode or agent it ran (`learn`, `review`, `diagnose`, `assess`, …), empty when the file
    /// does not say.
    pub agent: String,
    /// The `event` lines after the header: turns, tool calls, updates. Store-side changes (a rename,
    /// an archive) are not events and are not counted.
    pub events: usize,
    /// The file behind it.
    pub path: PathBuf,
}

/// The header line, as the store writes it (`store/jsonl.rs`, `Header`).
///
/// The old library writer's `{"type":"meta","id",…,"updated"}`
/// line lands here too: `id` is an alias for `sessionId`, and `updated` is the RFC 3339 stamp the
/// store never writes, kept as the fallback for a file that predates it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Header {
    /// Larry's id for the session, also the file's name; `id` in the old writer's line.
    #[serde(default, alias = "id")]
    session_id: String,
    /// The title it was created with; later `rename` lines carry the current one.
    #[serde(default)]
    title: String,
    /// Larry's mode or the agent's mode for it.
    #[serde(default)]
    agent: String,
    /// When the session was created, in epoch milliseconds.
    #[serde(default)]
    created: i64,
    /// The old writer's RFC 3339 "last activity", absent from a store-written header.
    #[serde(default)]
    updated: Option<String>,
}

/// One parsed line of a session file: the store's `Line`, narrowed to what a list needs.
///
/// Anything else (an unknown `type`, a newer app's line) parses as [`Line::Unknown`]: the library
/// counts it and moves on, exactly as the store keeps it and ignores it.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Line {
    /// The header line.
    Header(Header),
    /// The old writer's header line.
    Meta(Header),
    /// One event, as the timeline applied it: `ty` and `data` are left unread (the timeline owns the
    /// payloads; a list only needs the fact and the time).
    Event {
        /// When it was appended, in epoch milliseconds.
        #[serde(default)]
        at: i64,
    },
    /// A store-side rename: the title the session has now.
    Rename {
        /// The new title.
        #[serde(default)]
        title: String,
        /// When it happened, in epoch milliseconds.
        #[serde(default)]
        at: i64,
    },
    /// Set aside.
    Archive {
        /// When it happened, in epoch milliseconds.
        #[serde(default)]
        at: i64,
    },
    /// Brought back.
    Unarchive {
        /// When it happened, in epoch milliseconds.
        #[serde(default)]
        at: i64,
    },
    /// Metadata changed.
    Metadata {
        /// When it happened, in epoch milliseconds.
        #[serde(default)]
        at: i64,
    },
    /// The learner opened it.
    View {
        /// When it happened, in epoch milliseconds.
        #[serde(default)]
        at: i64,
    },
    /// Forked from another session.
    Fork {
        /// When it happened, in epoch milliseconds.
        #[serde(default)]
        at: i64,
    },
    /// The ACP session id was recorded or changed.
    Acp {
        /// When it happened, in epoch milliseconds.
        #[serde(default)]
        at: i64,
    },
    /// A line this build does not know; counted, never interpreted.
    #[serde(other)]
    Unknown,
}

impl Line {
    /// When this line happened, in epoch milliseconds (`0` when it carries no stamp).
    fn at(&self) -> i64 {
        match self {
            Self::Event { at, .. }
            | Self::Rename { at, .. }
            | Self::Archive { at }
            | Self::Unarchive { at }
            | Self::Metadata { at }
            | Self::View { at }
            | Self::Fork { at }
            | Self::Acp { at } => *at,
            Self::Header(_) | Self::Meta(_) | Self::Unknown => 0,
        }
    }
}

/// Every session in `dir`, most recently updated first.
///
/// Only files that are sessions are listed: `sessions/sittings.jsonl` is the sitting index beside
/// them ([`SITTING_INDEX_FILE`]), not a transcript, and a `.jsonl` file whose first line is not a
/// header (or an old meta line) is not one of Larry's transcripts either (§15). A missing `sessions/`
/// is an empty list, like every other missing file.
pub fn read_sessions(dir: &Path) -> Result<Vec<SessionInfo>> {
    let index = dir.join(SITTING_INDEX_FILE);
    let mut sessions = Vec::new();
    for path in paths::read_dir_sorted(dir)? {
        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") || path == index {
            continue;
        }
        if let Some(info) = read_session(&path) {
            sessions.push(info);
        }
    }
    sessions.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
    Ok(sessions)
}

/// One file's summary, falling back to the file name and its mtime when it is not a transcript.
///
/// The forgiving shape older callers use; [`read_session`] is the one that says no.
pub fn session_info(path: &Path) -> SessionInfo {
    read_session(path).unwrap_or_else(|| SessionInfo {
        id: path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_owned(),
        title: path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_owned(),
        created: file_modified(path).unwrap_or_else(date::now_rfc3339),
        updated: file_modified(path).unwrap_or_else(date::now_rfc3339),
        agent: String::new(),
        events: 0,
        path: path.to_path_buf(),
    })
}

/// One transcript's summary, or `None` when the file does not open with a header line.
///
/// The whole file is read: the store keeps an index for the app, and this is the dashboard's plain
/// reader over the same bytes. `title` follows `rename` lines; `updated` is the newest `at`; a file
/// the old writer left with RFC 3339 stamps answers from those instead.
pub fn read_session(path: &Path) -> Option<SessionInfo> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let header = match serde_json::from_str::<Line>(lines.next()?) {
        Ok(Line::Header(header) | Line::Meta(header)) => header,
        _ => return None,
    };
    let fallback_id = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_owned();
    let id = if header.session_id.is_empty() {
        fallback_id
    } else {
        header.session_id
    };
    let mut title = if header.title.is_empty() {
        id.clone()
    } else {
        header.title
    };
    let mut newest = header.created;
    let mut events = 0;
    for line in lines {
        let Ok(line) = serde_json::from_str::<Line>(line) else {
            continue;
        };
        if matches!(line, Line::Event { .. }) {
            events += 1;
        }
        newest = newest.max(line.at());
        if let Line::Rename { title: renamed, .. } = line
            && !renamed.is_empty()
        {
            title = renamed;
        }
    }
    let created = stamp(header.created)
        .or(header.updated.clone())
        .or_else(|| file_modified(path))
        .unwrap_or_else(date::now_rfc3339);
    let updated = stamp(newest)
        .or(header.updated)
        .or_else(|| file_modified(path))
        .unwrap_or_else(date::now_rfc3339);
    Some(SessionInfo {
        id,
        title,
        created,
        updated,
        agent: header.agent,
        events,
        path: path.to_path_buf(),
    })
}

/// Epoch milliseconds as the library's RFC 3339 text, `None` when there is no stamp.
///
/// The store's stamps are milliseconds and this crate's are whole seconds (§2), so a listing shows
/// the second the session started and the second it last moved.
fn stamp(millis: i64) -> Option<String> {
    (millis > 0).then(|| date::rfc3339_from_secs(millis.div_euclid(1_000)))
}

/// The file's mtime as RFC 3339, for a transcript with no readable stamp at all.
fn file_modified(path: &Path) -> Option<String> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let secs = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    Some(date::rfc3339_from_secs(secs))
}
