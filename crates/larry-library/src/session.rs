//! `sessions/<id>.jsonl`: Larry's own transcript of an ACP session.
//!
//! The first line of every session file is a meta line — `{"type":"meta","id","title","updated"}` —
//! so the session list is one small read per file, not a scan of the whole transcript. Later lines are
//! the ACP updates Larry appended as they arrived.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::date;
use crate::error::Result;
use crate::paths;

/// The sitting index's file name, beside the session transcripts (`sessions/sittings.jsonl`, §16).
/// It is not a session and must not be listed as one.
pub const SITTING_INDEX_FILE: &str = "sittings.jsonl";

/// A session file as the sidebar needs it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    /// The session id, also the file name stem.
    pub id: String,
    /// The title shown in the list.
    pub title: String,
    /// Last activity, RFC 3339.
    pub updated: String,
    /// How many events follow the meta line.
    pub events: usize,
    /// The file behind it.
    pub path: PathBuf,
}

/// Every session with a `.jsonl` file, most recently updated first.
///
/// Only files that are sessions are listed: `sessions/sittings.jsonl` is the sitting index beside
/// them ([`crate::sitting::sittings_path`]), not a transcript, and a `.jsonl` file whose first line
/// is not a meta line is not one of Larry's transcripts either (§15). A missing `sessions/` is an
/// empty list, like every other missing file.
pub fn read_sessions(dir: &Path) -> Result<Vec<SessionInfo>> {
    let index = dir.join(SITTING_INDEX_FILE);
    let mut sessions = Vec::new();
    for path in paths::read_dir_sorted(dir)? {
        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") || path == index {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let Some(first) = text.lines().find(|line| !line.trim().is_empty()) else {
            continue;
        };
        let is_session = serde_json::from_str::<Value>(first)
            .ok()
            .is_some_and(|meta| meta.get("type").and_then(Value::as_str) == Some("meta"));
        if !is_session {
            continue;
        }
        sessions.push(session_info(&path));
    }
    sessions.sort_by(|a, b| b.updated.cmp(&a.updated));
    Ok(sessions)
}

/// One session's summary, falling back to the file name when the meta line is missing.
pub fn session_info(path: &Path) -> SessionInfo {
    let id = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_owned();
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let first = lines.next().unwrap_or_default();
    let meta: Option<Value> = serde_json::from_str(first).ok();
    let meta = meta.filter(|value| value.get("type").and_then(Value::as_str) == Some("meta"));
    let title = meta
        .as_ref()
        .and_then(|value| value.get("title"))
        .and_then(Value::as_str)
        .filter(|title| !title.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| id.clone());
    let updated = meta
        .as_ref()
        .and_then(|value| value.get("updated"))
        .and_then(Value::as_str)
        .filter(|updated| !updated.is_empty())
        .map(str::to_owned)
        .or_else(|| file_modified(path))
        .unwrap_or_else(date::now_rfc3339);
    let events = if meta.is_some() {
        lines.count()
    } else {
        lines.count() + 1
    };
    SessionInfo {
        id,
        title,
        updated,
        events,
        path: path.to_path_buf(),
    }
}

/// Append one ACP update (or any event) to a session file, creating it with a meta line if needed.
pub fn append_event(path: &Path, id: &str, title: &str, event: Value) -> Result<()> {
    let now = date::now_rfc3339();
    append_event_at(path, id, title, event, &now)
}

/// [`append_event`] with the clock injected: `now` (RFC 3339) dates the meta line when the file is
/// created. An existing transcript keeps its meta line, so a later append never re-dates it.
pub fn append_event_at(
    path: &Path,
    id: &str,
    title: &str,
    event: Value,
    now: &str,
) -> Result<()> {
    paths::ensure_dir(path.parent().unwrap_or(Path::new(".")))?;
    if !path.exists() {
        let meta = json!({
            "type": "meta",
            "id": id,
            "title": title,
            "updated": now,
        });
        paths::append_json_line(path, &meta)?;
    }
    paths::append_json_line(path, &event)
}

/// Rewrite the meta line's title and time, keeping every event after it.
pub fn rename_session(path: &Path, id: &str, title: &str) -> Result<()> {
    let now = date::now_rfc3339();
    rename_session_at(path, id, title, &now)
}

/// [`rename_session`] with the meta line's new time taken from `now` (RFC 3339).
pub fn rename_session_at(path: &Path, id: &str, title: &str, now: &str) -> Result<()> {
    let text = paths::read_or_empty(path)?;
    let body: String = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter(|line| {
            let meta: Option<Value> = serde_json::from_str(line).ok();
            !meta.is_some_and(|value| value.get("type").and_then(Value::as_str) == Some("meta"))
        })
        .map(|line| format!("{line}\n"))
        .collect();
    let meta = json!({
        "type": "meta",
        "id": id,
        "title": title,
        "updated": now,
    });
    let mut out = serde_json::to_string(&meta).unwrap_or_default();
    out.push('\n');
    out.push_str(&body);
    paths::write_atomic_str(path, &out)
}

fn file_modified(path: &Path) -> Option<String> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let secs = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    Some(date::rfc3339_from_secs(secs))
}
