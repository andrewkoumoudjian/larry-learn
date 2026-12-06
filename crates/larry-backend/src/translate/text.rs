//! The message's text and reasoning parts: one assistant message per `messageId`, a part per
//! `(kind, ordinal)`, and never a delta the reducer would drop as orphaned (§3.4).

use larry_acp::schema::{ContentBlock, ContentChunk};
use serde_json::{Value, json};

use super::event::{payload, stamp};
use super::{Emitted, Session};

/// A text or reasoning part streaming into the open message.
#[derive(Debug)]
pub(crate) struct Stream {
    pub(super) ordinal: usize,
    pub(super) text: String,
}

pub(super) fn user_chunk(session: &mut Session, chunk: &ContentChunk, now: i64, out: &mut Vec<Emitted>) {
    if session.replaying {
        return;
    }
    let text = text_of(&chunk.content);
    if text.is_empty() {
        return;
    }
    if let Some(sent) = session.sent.clone() {
        session.echo.push_str(&text);
        if sent == session.echo {
            // The agent echoed the prompt the app already shows: drop it (§7).
            session.sent = None;
            session.echo.clear();
            return;
        }
        if sent.starts_with(&session.echo) {
            // Still a prefix of the prompt: keep matching, show nothing yet.
            return;
        }
        // A user message the app never sent (another session's, a replay the store lacks).
        let buffered = std::mem::take(&mut session.echo);
        session.sent = None;
        out.push(user_message(session, buffered, now));
        return;
    }
    out.push(user_message(session, text, now));
}

pub(super) fn user_message(session: &mut Session, text: String, now: i64) -> Emitted {
    session.messages += 1;
    let app = session.app.clone();
    let id = format!("msg_user_{}", session.messages);
    let data = payload(&app, vec![("messageID", id.into()), ("text", text.into()), ("time", json!({ "created": now }))]);
    stamp(session, "session.user.message", now, data)
}

/// A `agent_message_chunk` or `agent_thought_chunk`: open the message and its part if needed, then
/// stream the delta.
pub(super) fn text_chunk(session: &mut Session, chunk: &ContentChunk, now: i64, reasoning: bool, out: &mut Vec<Emitted>) {
    let text = text_of(&chunk.content);
    if text.is_empty() || !ensure_message(session, chunk.message_id.as_ref().map(|id| id.0.to_string()).as_deref(), now, out) {
        return;
    }
    let app = session.app.clone();
    let message = session.message.clone().unwrap_or_default();
    let open = (if reasoning { session.reasoning.as_ref() } else { session.text.as_ref() }).map(|stream| stream.ordinal);
    let ordinal = open.unwrap_or(if reasoning { session.next_reasoning } else { session.next_text });
    if open.is_none() {
        let data = payload(&app, vec![("assistantMessageID", Value::from(message.clone())), ("ordinal", Value::from(ordinal))]);
        let ty = if reasoning { "session.reasoning.started" } else { "session.text.started" };
        out.push(stamp(session, ty, now, data));
        let stream = Stream { ordinal, text: String::new() };
        if reasoning {
            session.reasoning = Some(stream);
        } else {
            session.text = Some(stream);
        }
    }
    if let Some(stream) = if reasoning { session.reasoning.as_mut() } else { session.text.as_mut() } {
        stream.text.push_str(&text);
    }
    let data = payload(
        &app,
        vec![
            ("assistantMessageID", Value::from(message)),
            ("ordinal", Value::from(ordinal)),
            ("delta", Value::from(text)),
        ],
    );
    let ty = if reasoning { "session.reasoning.delta" } else { "session.text.delta" };
    out.push(stamp(session, ty, now, data));
}

/// Makes `wanted` the open assistant message, closing the previous one's parts.
pub(super) fn ensure_message(session: &mut Session, wanted: Option<&str>, now: i64, out: &mut Vec<Emitted>) -> bool {
    let id = match wanted {
        Some(id) => id.to_owned(),
        None => session.message.clone().unwrap_or_else(|| {
            session.messages += 1;
            format!("msg_{}", session.messages)
        }),
    };
    if session.message.as_deref() == Some(id.as_str()) {
        return true;
    }
    close_streams(session, now, out);
    let app = session.app.clone();
    let data = payload(&app, vec![("assistantMessageID", id.clone().into()), ("started", now.into())]);
    out.push(stamp(session, "session.step.started", now, data));
    session.message = Some(id);
    session.next_text = 0;
    session.next_reasoning = 0;
    true
}

/// Ends the open text and reasoning parts (`session.text.ended`'s `text` is the full answer, so a
/// part read mid-stream fills in).
pub(super) fn close_streams(session: &mut Session, now: i64, out: &mut Vec<Emitted>) {
    let Some(message) = session.message.clone() else {
        session.text = None;
        session.reasoning = None;
        return;
    };
    let app = session.app.clone();
    for reasoning in [true, false] {
        let Some(stream) = (if reasoning { session.reasoning.take() } else { session.text.take() }) else {
            continue;
        };
        let data = payload(
            &app,
            vec![("assistantMessageID", Value::from(message.clone())), ("ordinal", Value::from(stream.ordinal)), ("text", Value::from(stream.text))],
        );
        let ty = if reasoning { "session.reasoning.ended" } else { "session.text.ended" };
        out.push(stamp(session, ty, now, data));
        if reasoning {
            session.next_reasoning = stream.ordinal + 1;
        } else {
            session.next_text = stream.ordinal + 1;
        }
    }
}

/// Closes the open text part, so text on the other side of a tool call becomes its own part.
pub(super) fn close_text(session: &mut Session, now: i64, out: &mut Vec<Emitted>) {
    let Some(stream) = session.text.take() else { return };
    let Some(message) = session.message.clone() else { return };
    let app = session.app.clone();
    let data = payload(
        &app,
        vec![("assistantMessageID", Value::from(message)), ("ordinal", Value::from(stream.ordinal)), ("text", Value::from(stream.text))],
    );
    out.push(stamp(session, "session.text.ended", now, data));
    session.next_text = stream.ordinal + 1;
}

pub(crate) fn text_of(block: &ContentBlock) -> String {
    match block {
        ContentBlock::Text(text) => text.text.clone(),
        _ => String::new(),
    }
}
