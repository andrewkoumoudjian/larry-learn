//! The end of a turn, its usage and its compactions: exactly one terminal `session.execution.*`
//! per turn (`docs/larry/BACKEND_SEAM.md` §3.4), and never one twice.

use larry_acp::schema::{
    CompactionStatus, CompactionSummaryChunk, CompactionUpdate, StopReason, UsageUpdate,
};
use serde_json::{Value, json};

use super::event::{payload, session_only, stamp};
use super::text::{close_streams, text_of};
use super::{Emitted, Session};

/// The latest `usage_update`: kept for the turn's ending step, its cost shown at once.
pub(super) fn usage(session: &mut Session, usage: &UsageUpdate, now: i64, out: &mut Vec<Emitted>) {
    session.used = Some(usage.used);
    if let Some(cost) = &usage.cost {
        session.cost = Some(cost.amount);
        let app = session.app.clone();
        let data = payload(&app, vec![("cost", cost.amount.into())]);
        out.push(stamp(session, "session.usage.updated", now, data));
    }
}

/// The agent's turn ended with `stop`: close the open parts, then write its one ending.
///
/// A replayed session (`session/load`) shows nothing: the store already holds these events, and
/// the app's first live prompt clears the session's `replaying` flag before its turn starts.
pub(super) fn finished(session: &mut Session, stop: StopReason, now: i64, out: &mut Vec<Emitted>) {
    if session.replaying {
        return;
    }
    close_streams(session, now, out);
    let app = session.app.clone();
    let message = session.message.clone();
    let tokens = session.used.map(|used| json!({ "input": used }));
    let cost = session.cost.unwrap_or(0.0);
    let step = |session: &mut Session, ty: &str, error: Option<String>, out: &mut Vec<Emitted>| {
        let Some(message) = message.clone() else {
            return;
        };
        let mut fields = vec![
            ("assistantMessageID", Value::from(message)),
            ("cost", Value::from(cost)),
        ];
        if let Some(tokens) = &tokens {
            fields.push(("tokens", tokens.clone()));
        }
        if let Some(error) = error {
            fields.push(("error", json!({ "message": error })));
        }
        out.push(stamp(session, ty, now, payload(&app, fields)));
    };
    match stop {
        StopReason::EndTurn => {
            step(&mut *session, "session.step.ended", None, out);
            out.push(stamp(session, "session.execution.succeeded", now, session_only(&app)));
        }
        StopReason::MaxTokens | StopReason::MaxTurnRequests => {
            let detail = format!("The agent stopped the turn: {stop:?}");
            step(&mut *session, "session.step.failed", Some(detail), out);
            out.push(stamp(session, "session.execution.succeeded", now, session_only(&app)));
        }
        StopReason::Refusal => {
            let detail = "The agent refused to continue";
            step(&mut *session, "session.step.failed", Some(detail.to_owned()), out);
            let text = payload(&app, vec![("text", Value::from(detail))]);
            out.push(stamp(session, "session.synthetic", now, text));
            let error = json!({ "message": detail });
            let data = payload(&app, vec![("error", error)]);
            out.push(stamp(session, "session.execution.failed", now, data));
        }
        StopReason::Cancelled => {
            let data = payload(&app, vec![("reason", Value::from("user"))]);
            out.push(stamp(session, "session.execution.interrupted", now, data));
        }
        _ => {
            out.push(stamp(session, "session.execution.succeeded", now, session_only(&app)));
        }
    }
    session.turn = None;
    session.sent = None;
    session.echo.clear();
    session.tools.clear();
    session.quiet.clear();
    session.message = None;
    session.next_text = 0;
    session.next_reasoning = 0;
}

/// The connection broke mid-turn: end it, so the app stops showing a run that cannot finish.
pub(super) fn failed(session: &mut Session, detail: &str, now: i64, out: &mut Vec<Emitted>) {
    if session.turn.is_none() {
        return;
    }
    close_streams(session, now, out);
    let app = session.app.clone();
    let error = json!({ "message": detail });
    let data = payload(&app, vec![("error", error)]);
    out.push(stamp(session, "session.execution.failed", now, data));
    session.turn = None;
    session.sent = None;
    session.echo.clear();
    session.tools.clear();
    session.quiet.clear();
    session.message = None;
    session.next_text = 0;
    session.next_reasoning = 0;
}

/// A compaction starting, ending or failing: one `session.compaction.*` per status change.
pub(super) fn compaction_update(
    session: &mut Session,
    compaction: &CompactionUpdate,
    now: i64,
    out: &mut Vec<Emitted>,
) {
    let id = compaction.compaction_id.0.to_string();
    let app = session.app.clone();
    match compaction.status {
        CompactionStatus::InProgress => {
            if session.compaction.as_deref() == Some(id.as_str()) {
                return;
            }
            session.compaction = Some(id.clone());
            let mut fields = vec![("inputID", id.into())];
            fields.push(("reason", Value::from("auto")));
            out.push(stamp(session, "session.compaction.started", now, payload(&app, fields)));
        }
        CompactionStatus::Completed => {
            session.compaction = None;
            let fields = vec![("inputID", id.into()), ("text", summary_of(compaction).into())];
            out.push(stamp(session, "session.compaction.ended", now, payload(&app, fields)));
        }
        CompactionStatus::Failed => {
            session.compaction = None;
            let message = compaction
                .error
                .value()
                .cloned()
                .unwrap_or_else(|| "The compaction failed".to_owned());
            let error = json!({ "type": "compaction", "message": message });
            let data = payload(&app, vec![("error", error)]);
            out.push(stamp(session, "session.compaction.failed", now, data));
        }
        _ => {}
    }
}

/// The summary streaming as it is written: the same text the `ended` event carries whole.
pub(super) fn compaction_chunk(
    session: &mut Session,
    chunk: &CompactionSummaryChunk,
    now: i64,
    out: &mut Vec<Emitted>,
) {
    if session.replaying {
        return;
    }
    let text = text_of(&chunk.content);
    if text.is_empty() {
        return;
    }
    let app = session.app.clone();
    let data = payload(&app, vec![("text", text.into())]);
    out.push(stamp(session, "session.compaction.delta", now, data));
}

/// The finished summary: its text blocks, one per line.
fn summary_of(compaction: &CompactionUpdate) -> String {
    compaction
        .summary
        .value()
        .map(|blocks| blocks.iter().map(text_of).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}
