//! The envelope every translated event carries: its session, its id and its time.

use serde_json::{Map, Value};

use super::{Emitted, Session};

pub(super) fn session_only(app: &str) -> Map<String, Value> {
    payload(app, Vec::new())
}

/// A `session.*` payload: the session it belongs to, then the fields §3.4 names.
pub(super) fn payload(app: &str, fields: Vec<(&'static str, Value)>) -> Map<String, Value> {
    let mut data = Map::new();
    data.insert("sessionID".into(), app.into());
    for (key, value) in fields {
        data.insert(key.into(), value);
    }
    data
}

/// Stamps an event the way the event stream's reader does (`sse.rs:94-137`): `eventID` for
/// everything the reducer keys a message by, `executionEventID` and `eventCreated` for a run.
pub(super) fn stamp(session: &mut Session, ty: &str, now: i64, mut data: Map<String, Value>) -> Emitted {
    session.events += 1;
    let id = format!("evt_{}", session.events);
    data.insert("eventID".into(), id.clone().into());
    if ty.starts_with("session.execution.") {
        data.insert("executionEventID".into(), id.into());
    }
    if ty.starts_with("session.execution.")
        || matches!(ty, "session.created" | "permission.asked" | "form.created" | "session.archived" | "session.unarchived")
    {
        data.insert("eventCreated".into(), now.into());
    }

    (ty.to_owned(), Value::Object(data))
}

/// Unix milliseconds.
///
/// `std::time::SystemTime::now` is disallowed for the app's clock (`clippy.toml`: use
/// `opencode_kernel::AppEnv::now_ms`), but this crate is a backend with no `PlatformInfo` of its
/// own to take a clock from, and every stamp lands in `data.eventCreated`, which the app reads as
/// "now" anyway.
#[allow(clippy::disallowed_methods)]
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as i64)
        .unwrap_or_default()
}
