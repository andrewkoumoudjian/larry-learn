//! The plan: ACP's `plan`/`plan_update` become one completed synthetic `todowrite` (§3.4).

use larry_acp::schema::{Plan, PlanEntry, PlanEntryStatus, PlanUpdate, PlanUpdateContent};
use serde_json::{Value, json};

use super::event::{payload, stamp};
use super::text::{close_text, ensure_message};
use super::{Emitted, Session};

pub(super) fn apply(session: &mut Session, plan: &Plan, now: i64, out: &mut Vec<Emitted>) {
    entries(session, plan.entries.iter().map(row_of).collect(), now, out);
}

pub(super) fn apply_update(session: &mut Session, update: &PlanUpdate, now: i64, out: &mut Vec<Emitted>) {
    // A Markdown plan (and a shape newer than this crate) has no entries to count, so the pill
    // keeps what it had.
    if let PlanUpdateContent::Items(items) = &update.plan {
        entries(session, items.entries.iter().map(row_of).collect(), now, out);
    }
}

pub(super) fn entries(session: &mut Session, todos: Vec<Value>, now: i64, out: &mut Vec<Emitted>) {
    if !ensure_message(session, None, now, out) {
        return;
    }
    close_text(session, now, out);
    session.todos += 1;
    let id = format!("tool_todo_{}", session.todos);
    let app = session.app.clone();
    let message = session.message.clone().unwrap_or_default();
    let data = payload(
        &app,
        vec![
            ("assistantMessageID", message.clone().into()),
            ("id", id.clone().into()),
            ("name", Value::from("todowrite")),
            ("input", json!({ "todos": todos })),
        ],
    );
    out.push(stamp(session, "session.tool.called", now, data));
    let data = payload(&app, vec![("assistantMessageID", message.into()), ("id", id.into()), ("content", json!([]))]);
    out.push(stamp(session, "session.tool.success", now, data));
}

pub(super) fn row_of(entry: &PlanEntry) -> Value {
    let status = match entry.status {
        PlanEntryStatus::InProgress => "in_progress",
        PlanEntryStatus::Completed => "completed",
        _ => "pending",
    };
    json!({ "content": entry.content, "status": status })
}
