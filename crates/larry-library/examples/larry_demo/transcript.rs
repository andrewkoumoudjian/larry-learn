//! The demo's session files, in the shape `larry-backend`'s store writes them
//! (`crates/larry-backend/src/store/jsonl.rs`): a `header` line, then one `event` line per turn, both
//! stamped in epoch milliseconds.
//!
//! `larry-library` only reads transcripts (`crates/larry-library/src/session.rs`, §15) — the store is
//! the writer of record — so the demo writes the two line shapes itself rather than keep a second
//! writer in the crate. Kept out of the example's crate root so both files stay short (`AGENTS.md`).

use serde_json::json;

use larry_library::{Result, Subject, date, paths};

/// Append one turn to a demo session, creating the file with the store's header line if needed.
///
/// The header is written once: it names the mode, model and provider the session opened on, which is
/// the same rule the store follows. Later turns append an `event` line and nothing else.
pub fn session_turn(subject: &Subject, id: &str, title: &str, text: &str) -> Result<()> {
    let path = subject.session_path(id);
    let now = date::parse_rfc3339_secs(&date::now_rfc3339()).unwrap_or_default() * 1_000;
    if !path.exists() {
        let header = json!({
            "type": "header",
            "sessionId": id,
            "cwd": format!("~/LarryLearn/{}", subject.slug()),
            "agent": "learn",
            "model": "claude-sonnet-5-5",
            "provider": "anthropic",
            "created": now,
            "title": title,
        });
        paths::append_json_line(&path, &header)?;
    }
    let event = json!({
        "type": "event",
        "ty": "session.prompted",
        "data": { "sessionID": id, "text": text },
        "at": now,
    });
    paths::append_json_line(&path, &event)
}
