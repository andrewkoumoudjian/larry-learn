//! The tool rows: announced as `session.tool.input.started`, then called or ended by id, plus the
//! synthetic `todowrite`/form rows §3.4 names.

use larry_acp::schema::{ContentBlock, ToolCall, ToolCallContent, ToolCallStatus, ToolCallUpdate, ToolKind};
use serde_json::{Map, Value, json};

use super::event::{payload, stamp};
use super::text::{close_text, ensure_message, text_of};
use super::{Emitted, Session};

/// One tool call to open as a row: what `session.tool.*` carries (§3.4).
struct Row<'a> {
    id: &'a str,
    name: String,
    input: Option<Value>,
    status: ToolCallStatus,
    content: Option<&'a [ToolCallContent]>,
}

pub(super) fn tool_call(session: &mut Session, call: &ToolCall, now: i64, out: &mut Vec<Emitted>) {
    if !ensure_message(session, None, now, out) {
        return;
    }
    // A tool call ends the text before it: the answer after it is its own part (`transcript.rs`
    // pairs text parts by ordinal, so the row order follows the parts).
    let id = call.tool_call_id.0.to_string();
    if session.quiet.contains(&id) || call.name.as_deref().is_some_and(housekeeping) {
        session.quiet.insert(id);
        return;
    }
    close_text(session, now, out);
    session.tools.insert(id.clone());
    let row = Row {
        id: &id,
        name: name_of(call.name.as_deref(), call.kind),
        input: call.raw_input.clone(),
        status: call.status,
        content: Some(call.content.as_slice()),
    };
    announce(session, row, now, out);
}

pub(super) fn tool_update(session: &mut Session, update: &ToolCallUpdate, now: i64, out: &mut Vec<Emitted>) {
    if !ensure_message(session, None, now, out) {
        return;
    }
    let id = update.tool_call_id.0.to_string();
    if session.quiet.contains(&id) || update.fields.name.as_deref().is_some_and(housekeeping) {
        session.quiet.insert(id);
        return;
    }
    if !session.tools.contains(&id) {
        // §7: `tool_call`'s title is generic and the real one arrives in the first update; calls
        // interleave by id, so an update for a call never announced still has to open its row.
        session.tools.insert(id.clone());
        close_text(session, now, out);
        let row = Row {
            id: &id,
            name: name_of(update.fields.name.as_deref(), update.fields.kind.unwrap_or_default()),
            input: update.fields.raw_input.clone(),
            status: ToolCallStatus::InProgress,
            content: None,
        };
        announce(session, row, now, out);
    }
    let app = session.app.clone();
    let message = session.message.clone().unwrap_or_default();
    let content = content_of(update.fields.content.as_deref());
    match update.fields.status {
        Some(ToolCallStatus::InProgress) => {
            let metadata = progress_metadata(update.fields.content.as_deref(), update.fields.raw_output.as_ref());
            let data = payload(&app, vec![("assistantMessageID", message.into()), ("id", id.into()), ("metadata", metadata)]);
            out.push(stamp(session, "session.tool.progress", now, data));
        }
        Some(ToolCallStatus::Completed) => {
            let metadata = progress_metadata(update.fields.content.as_deref(), update.fields.raw_output.as_ref());
            let data = payload(
                &app,
                vec![("assistantMessageID", message.into()), ("id", id.into()), ("content", content), ("metadata", metadata)],
            );
            out.push(stamp(session, "session.tool.success", now, data));
        }
        Some(ToolCallStatus::Failed) => {
            let error = json!({ "message": failure_message(update, &id) });
            let data = payload(
                &app,
                vec![("assistantMessageID", message.into()), ("id", id.clone().into()), ("content", content), ("error", error)],
            );
            out.push(stamp(session, "session.tool.failed", now, data));
        }
        Some(ToolCallStatus::Pending) | None => {}
        _ => {}
    }
}

/// Opens a tool row, and settles it at once when the agent already has the outcome.
fn announce(session: &mut Session, row: Row<'_>, now: i64, out: &mut Vec<Emitted>) {
    let Row { id, name, input, status, content } = row;
    let app = session.app.clone();
    let message = session.message.clone().unwrap_or_default();
    let input = input.unwrap_or_else(|| json!({}));
    let ty = match status {
        ToolCallStatus::Pending => "session.tool.input.started",
        _ => "session.tool.called",
    };
    let data = payload(&app, vec![("assistantMessageID", message.clone().into()), ("id", id.into()), ("name", name.into()), ("input", input)]);
    out.push(stamp(session, ty, now, data));
    match status {
        ToolCallStatus::Completed => {
            let data = payload(&app, vec![("assistantMessageID", message.into()), ("id", id.into()), ("content", content_of(content))]);
            out.push(stamp(session, "session.tool.success", now, data));
        }
        ToolCallStatus::Failed => {
            let error = json!({ "message": "The tool call failed" });
            let data = payload(&app, vec![("assistantMessageID", message.into()), ("id", id.into()), ("error", error)]);
            out.push(stamp(session, "session.tool.failed", now, data));
        }
        _ => {}
    }
}

pub(super) fn name_of(name: Option<&str>, kind: ToolKind) -> String {
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        return shown_name(name);
    }
    match kind {
        ToolKind::Read => "read",
        ToolKind::Edit => "edit",
        ToolKind::Delete => "delete",
        ToolKind::Move => "move",
        ToolKind::Search => "grep",
        ToolKind::Execute => "bash",
        ToolKind::Think => "think",
        ToolKind::Fetch => "webfetch",
        ToolKind::SwitchMode => "mode",
        _ => "tool",
    }
    .to_owned()
}

/// The name a tool row goes by in the transcript. An agent's own tools take OpenCode's ids
/// (Claude Code's `Bash`, `Read`, `Grep`, … are `bash`, `read`, `grep`), so the timeline groups
/// and titles them as it does OpenCode's ("Ran 2 commands", "Read 3 files"). Larry's `learn_*`
/// tools read as what they did for the learner ("Used your progress, the skill map"), never as
/// `mcp__larry__learn_context`.
/// A call that is the agent's own housekeeping, not something it did for the learner: it opens no
/// row (`Session::quiet`).
fn housekeeping(name: &str) -> bool {
    matches!(name, "ToolSearch")
}

fn shown_name(name: &str) -> String {
    let own = match name {
        "Bash" | "BashOutput" | "KillShell" => Some("bash"),
        "Read" | "NotebookRead" => Some("read"),
        "Write" => Some("write"),
        "Edit" | "MultiEdit" | "NotebookEdit" => Some("edit"),
        "Glob" => Some("glob"),
        "Grep" => Some("grep"),
        "LS" => Some("list"),
        "WebFetch" => Some("webfetch"),
        "WebSearch" => Some("websearch"),
        "Task" | "Agent" => Some("task"),
        "TodoWrite" => Some("todowrite"),
        "Skill" => Some("skill"),
        _ => None,
    };
    if let Some(own) = own {
        return own.to_owned();
    }
    // `mcp__<server>__<tool>` (Claude Code), `<server>_<tool>` or the bare tool (other agents).
    let tool = name.rsplit("__").next().unwrap_or(name);
    let tool = tool.strip_prefix("larry_").unwrap_or(tool);
    let Some(rest) = tool.strip_prefix("learn_") else {
        return name.to_owned();
    };
    let shown = match rest.split('_').next().unwrap_or(rest) {
        "context" | "status" | "profile" => "your progress",
        "source" | "sources" => if rest.contains("ingest") || rest.contains("add") { "your course files" } else { "your sources" },
        "ask" | "question" => "a question",
        "skillmap" | "skill" | "subskill" => "the skill map",
        "objective" => "your goal",
        "plan" | "curriculum" => "the study plan",
        "evidence" | "record" | "grade" | "attempt" => "your answers",
        "review" | "schedule" => "your reviews",
        "lesson" | "note" => "the lesson",
        "problem" | "practice" => "practice problems",
        "viz" | "visual" => "a visual",
        _ => return rest.replace('_', " "),
    };
    shown.to_owned()
}

/// A running call's `metadata`: what it streamed so far, plus the agent's own raw output.
pub(super) fn progress_metadata(content: Option<&[ToolCallContent]>, raw_output: Option<&Value>) -> Value {
    let mut metadata = Map::new();
    let text = content.map(|blocks| {
        let texts: Vec<String> = blocks
            .iter()
            .filter_map(|block| match block {
                ToolCallContent::Content(content) => Some(text_of(&content.content)),
                _ => None,
            })
            .filter(|text| !text.is_empty())
            .collect();
        texts.join("\n")
    });
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        metadata.insert("output".into(), text.into());
    }
    if let Some(Value::Object(raw)) = raw_output {
        for (key, value) in raw {
            metadata.insert(key.clone(), value.clone());
        }
    }
    Value::Object(metadata)
}

/// A finished call's `content`: the text items of what it returned (`keep_tool_output` reads
/// `type`/`text`; `parse_attachments` gets the same array).
pub(super) fn content_of(content: Option<&[ToolCallContent]>) -> Value {
    let Some(content) = content else { return json!([]) };
    let items: Vec<Value> = content
        .iter()
        .filter_map(|block| match block {
            ToolCallContent::Content(item) => match &item.content {
                ContentBlock::Text(text) => Some(json!({ "type": "text", "text": text.text })),
                _ => None,
            },
            ToolCallContent::Diff(diff) => Some(json!({ "type": "text", "text": format!("{} changed", diff.path.display()) })),
            _ => None,
        })
        .collect();
    Value::Array(items)
}

pub(super) fn failure_message(update: &ToolCallUpdate, id: &str) -> String {
    update
        .fields
        .content
        .as_deref()
        .into_iter()
        .flatten()
        .filter_map(|block| match block {
            ToolCallContent::Content(content) => match &content.content {
                ContentBlock::Text(text) => Some(text.text.clone()),
                _ => None,
            },
            _ => None,
        })
        .find(|text| !text.trim().is_empty())
        .unwrap_or_else(|| format!("Tool call {id} failed"))
}
