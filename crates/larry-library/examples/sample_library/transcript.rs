//! The sample library's session files, in the shape `larry-backend`'s store writes them
//! (`crates/larry-backend/src/store/jsonl.rs`): a `header` line, then one `event` line per turn.
//!
//! `larry-library` only reads transcripts (§15) — the store is the writer of record — so the example
//! writes the lines itself, from the same fields the store serialises, and dates them off the story's
//! clock instead of the wall clock. Kept out of the example's crate root so both stay short
//! (`AGENTS.md`).

use serde_json::Value;

use larry_library::{Result, Subject, date, paths};

use super::Story;

/// `sessions/<id>.jsonl` in the store's shape (`crates/larry-backend/src/store/jsonl.rs`): a header
/// line, then one `event` line per ACP update, stamped in epoch milliseconds.
///
/// The library only reads transcripts now — the store is the writer of record — so the example writes
/// the lines itself, from the same fields the store serialises, and dates them off the story's clock
/// instead of the wall clock. Events are stamped one second apart and end on the session's `stamp`,
/// so the session's last activity stays the instant it always was. `cwd` is the subject directory
/// under the default root: a fixture carries no machine path, so `~/LarryLearn/<slug>` stands in.
pub fn write_session(
    subject: &Subject,
    story: &Story,
    id: &str,
    title: &str,
    stamp: (i64, u32, u32),
    events: &[(&str, Value)],
) -> Result<()> {
    let end = date::parse_rfc3339_secs(&story.at(stamp.0, stamp.1, stamp.2)).unwrap_or_default();
    let first = end - (events.len() as i64 - 1).max(0);
    let path = subject.session_path(id);
    let mut payloads = Vec::with_capacity(events.len());
    for (kind, data) in events {
        let mut data = data.clone();
        if let Some(object) = data.as_object_mut() {
            object.insert("sessionID".to_owned(), serde_json::json!(id));
        }
        payloads.push((*kind, data));
    }
    let header = SessionHeader {
        kind: "header",
        session_id: id,
        cwd: format!("~/LarryLearn/{}", subject.slug()),
        agent: said(&payloads, "/agent"),
        model: said(&payloads, "/model/id"),
        provider: said(&payloads, "/model/providerID"),
        created: first * 1_000,
        title,
    };
    paths::append_json_line(&path, &header)?;
    for (step, (ty, data)) in payloads.into_iter().enumerate() {
        let event = SessionEvent {
            kind: "event",
            ty,
            data: sorted(data),
            at: (first + step as i64) * 1_000,
        };
        paths::append_json_line(&path, &event)?;
    }
    Ok(())
}

/// A JSON value with every object's keys in one order.
///
/// The fixture's bytes must not depend on how the crate was built: the workspace turns on
/// `serde_json/preserve_order`, a lone `-p larry-library` build does not, and the two disagree about
/// a `json!` object's key order. Sorting here writes the same line either way.
pub fn sorted(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map
                .into_iter()
                .map(|(key, value)| (key, sorted(value)))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(entries.into_iter().collect())
        }
        Value::Array(items) => {
            Value::Array(items.into_iter().map(sorted).collect())
        }
        other => other,
    }
}

/// The first value of `pointer` in any event's payload, or `""`: the header names the mode and model
/// the session opened on, and the `session.created`/`session.step.started` events are where it says.
pub fn said<'a>(payloads: &'a [(&'a str, Value)], pointer: &str) -> &'a str {
    payloads
        .iter()
        .find_map(|(_, data)| data.pointer(pointer).and_then(Value::as_str))
        .unwrap_or_default()
}

/// The store's header line, field for field (`store/jsonl.rs`, `Header::to_value`).
#[derive(serde::Serialize)]
struct SessionHeader<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(rename = "sessionId")]
    session_id: &'a str,
    cwd: String,
    agent: &'a str,
    model: &'a str,
    provider: &'a str,
    /// Epoch milliseconds, like every store stamp.
    created: i64,
    title: &'a str,
}

/// The store's event line (`store/jsonl.rs`, `Line::Event`).
#[derive(serde::Serialize)]
struct SessionEvent<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    ty: &'a str,
    data: Value,
    at: i64,
}
