//! From what the agent says to what the app applies (`docs/larry/BACKEND_SEAM.md` §3.4).
//!
//! One agent speaks ACP `session/update`; the app's reducer speaks opencode's `session.*` events
//! (`opencode_kit::model::transcript`, one `match`). This module is the pure translation between
//! them: no I/O, one [`Translator`] per agent connection, one plain `(ty, data)` pair per event.
//!
//! Three rules it keeps, because the reducer's shape demands them:
//!
//! - a `session.text.delta` for a message the transcript never saw started is dropped, so every
//!   delta is preceded by `session.step.started` and its own `…started`;
//! - text and reasoning parts pair by `ordinal` **per kind** (`transcript.rs:647-661`,
//!   `718-724`), so the counters are kept per `(session, kind)` and restart with each message;
//! - exactly one terminal `session.execution.*` per turn (`events/mod.rs:386-425`): nothing here
//!   emits one twice, and [`Translator::finished`] is the only exit from a turn.
//!
//! Ids follow §3.4: the ACP session becomes `data.sessionID` (the app's own id when it named one),
//! `toolCallId` becomes `data.id`, `messageId` becomes `data.assistantMessageID` and is
//! synthesised (`msg_<n>`) when the agent sends none, which is `null`-able in the schema.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use larry_acp::schema::{
    CompactionStatus, CompactionUpdate, ContentBlock, ContentChunk, Plan, PlanEntry,
    PlanEntryStatus, PlanUpdate, PlanUpdateContent, SessionId, SessionUpdate, StopReason, ToolCall,
    ToolCallContent, ToolCallStatus, ToolCallUpdate, ToolKind,
};
use serde_json::{Map, Value, json};

use crate::read::View;

/// One translated event: opencode's `(ty, data)`, ready to become `Incoming::Event`.
pub type Emitted = (String, Value);

/// The ACP → opencode translator of one agent connection.
pub struct Translator {
    view: Arc<View>,
    sessions: HashMap<String, Session>,
}

/// Per-ACP-session translation state: the counters and open parts the events need.
#[derive(Debug, Default)]
struct Session {
    /// The session id the app uses for this ACP session.
    app: String,
    /// The `eventID` counter (`evt_<n>`), and the `msg_<n>` counter for synthesised ids.
    events: u64,
    messages: u64,
    /// The assistant message open now, and the parts streaming in it.
    message: Option<String>,
    text: Option<Stream>,
    reasoning: Option<Stream>,
    /// Next ordinal of each kind within the open message (the reducer pairs parts by it).
    next_text: usize,
    next_reasoning: usize,
    /// Tool calls announced this turn (an id is never reused across turns).
    tools: HashSet<String>,
    /// The plan's synthetic `todowrite` calls so far.
    todos: u64,
    /// The prompt the app sent, until the agent's echo of it has been matched (§7: Vibe echoes).
    sent: Option<String>,
    /// An echoed user message being matched against `sent`.
    echo: String,
    /// `session/load` replays history the store already holds; drop it (§7).
    replaying: bool,
    /// The turn running now, as the caller numbered it.
    turn: Option<u64>,
    /// The latest `usage_update`, kept for the turn's ending step.
    used: Option<u64>,
    cost: Option<f64>,
    /// The compaction streaming now, by its agent id.
    compaction: Option<String>,
}

/// A text or reasoning part streaming into the open message.
#[derive(Debug)]
struct Stream {
    ordinal: usize,
    text: String,
}

/// One tool call to open as a row: what `session.tool.*` carries (§3.4).
struct Row<'a> {
    id: &'a str,
    name: String,
    input: Option<Value>,
    status: ToolCallStatus,
    content: Option<&'a [ToolCallContent]>,
}

impl Translator {
    /// A translator whose pickers answer from `view`.
    pub fn new(view: Arc<View>) -> Translator {
        Translator { view, sessions: HashMap::new() }
    }

    /// Names the app's session for `acp` (what the agent's updates are shown as).
    pub fn bind(&mut self, acp: &str, app: &str) {
        let session = self.sessions.entry(acp.to_owned()).or_default();
        if session.app.is_empty() {
            session.app = app.to_owned();
        }
    }

    /// The app's id for the ACP session `session_id`, binding the synthesised one on first sight.
    pub fn app_session(&mut self, session_id: &SessionId) -> String {
        let key = session_id.0.to_string();
        let session = self.sessions.entry(key.clone()).or_default();
        if session.app.is_empty() {
            session.app = format!("ses_acp_{key}");
        }
        session.app.clone()
    }

    /// Every ACP session this translator has seen.
    pub fn acp_sessions(&self) -> Vec<String> {
        self.sessions.keys().cloned().collect()
    }

    /// The app sent `text` as `turn` of `acp`'s session: an echo of it is not a second message.
    pub fn prompted(&mut self, acp: &str, text: &str, turn: u64) -> Vec<Emitted> {
        let now = now_ms();
        let session = self.sessions.entry(acp.to_owned()).or_default();
        session.turn = Some(turn);
        session.sent = Some(text.to_owned());
        session.echo.clear();
        session.tools.clear();
        let app = session.app.clone();
        vec![stamp(session, "session.execution.started", now, session_only(&app))]
    }

    /// `session/load` replays the earlier transcript before the new turn: display comes from the
    /// store, so drop what arrives meanwhile (§7).
    pub fn replaying(&mut self, acp: &str, on: bool) {
        self.sessions.entry(acp.to_owned()).or_default().replaying = on;
    }

    /// One `session/update`.
    pub fn update(&mut self, session_id: &SessionId, update: &SessionUpdate) -> Vec<Emitted> {
        let key = session_id.0.to_string();
        let now = now_ms();
        let Translator { view, sessions } = self;
        let session = sessions.entry(key.clone()).or_default();
        if session.app.is_empty() {
            session.app = format!("ses_acp_{key}");
        }
        let mut out = Vec::new();
        match update {
            SessionUpdate::UserMessageChunk(chunk) => user_chunk(session, chunk, now, &mut out),
            SessionUpdate::AgentMessageChunk(chunk) => {
                if !session.replaying {
                    text_chunk(session, chunk, now, false, &mut out);
                }
            }
            SessionUpdate::AgentThoughtChunk(chunk) => {
                if !session.replaying {
                    text_chunk(session, chunk, now, true, &mut out);
                }
            }
            SessionUpdate::ToolCall(call) => tool_call(session, call, now, &mut out),
            SessionUpdate::ToolCallUpdate(update) => tool_update(session, update, now, &mut out),
            SessionUpdate::Plan(plan) => apply_plan(session, plan, now, &mut out),
            SessionUpdate::PlanUpdate(update) => apply_plan_update(session, update, now, &mut out),
            SessionUpdate::PlanRemoved(_) => plan_entries(session, Vec::new(), now, &mut out),
            SessionUpdate::AvailableCommandsUpdate(commands) => {
                if view.set_commands(&commands.available_commands) {
                    let app = session.app.clone();
                    out.push(stamp(session, "command.updated", now, session_only(&app)));
                }
            }
            SessionUpdate::CurrentModeUpdate(mode) => {
                if view.set_current_mode(&mode.current_mode_id.0) {
                    let app = session.app.clone();
                    out.push(stamp(session, "agent.updated", now, session_only(&app)));
                }
            }
            SessionUpdate::ConfigOptionUpdate(options) => {
                if view.set_config_options(&options.config_options) {
                    let app = session.app.clone();
                    out.push(stamp(session, "config.updated", now, session_only(&app)));
                }
            }
            SessionUpdate::SessionInfoUpdate(info) => {
                if let Some(title) = info.title.value() {
                    let app = session.app.clone();
                    let data = payload(&app, vec![("title", title.clone().into())]);
                    out.push(stamp(session, "session.renamed", now, data));
                }
            }
            SessionUpdate::UsageUpdate(usage) => {
                session.used = Some(usage.used);
                if let Some(cost) = &usage.cost {
                    session.cost = Some(cost.amount);
                    let app = session.app.clone();
                    let data = payload(&app, vec![("cost", cost.amount.into())]);
                    out.push(stamp(session, "session.usage.updated", now, data));
                }
            }
            SessionUpdate::Notice(notice) => {
                let app = session.app.clone();
                let mut fields = vec![("text", Value::from(notice.title.clone()))];
                if let Some(description) = &notice.description {
                    fields.push(("description", description.clone().into()));
                }
                out.push(stamp(session, "session.synthetic", now, payload(&app, fields)));
            }
            SessionUpdate::CompactionUpdate(compaction) => compaction_update(session, compaction, now, &mut out),
            SessionUpdate::CompactionSummaryChunk(chunk) => {
                let text = text_of(&chunk.content);
                if !text.is_empty() {
                    let app = session.app.clone();
                    out.push(stamp(session, "session.compaction.delta", now, payload(&app, vec![("text", text.into())])));
                }
            }
            // Subagent and session-directed messages need the `subagents` client capability, which
            // this backend does not advertise; unknown variants are newer than this crate (§7).
            _ => {}
        }
        out
    }

    /// The agent's turn ended with `stop`: exactly one terminal `session.execution.*` (§3.4).
    pub fn finished(&mut self, session_id: &SessionId, stop: StopReason) -> Vec<Emitted> {
        let now = now_ms();
        let Some(session) = self.sessions.get_mut(&session_id.0.to_string()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        close_streams(session, now, &mut out);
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
                step(session, "session.step.ended", None, &mut out);
                out.push(stamp(session, "session.execution.succeeded", now, session_only(&app)));
            }
            StopReason::MaxTokens | StopReason::MaxTurnRequests => {
                step(session, "session.step.failed", Some(format!("The agent stopped the turn: {stop:?}")), &mut out);
                out.push(stamp(session, "session.execution.succeeded", now, session_only(&app)));
            }
            StopReason::Refusal => {
                step(session, "session.step.failed", Some("The agent refused to continue".to_owned()), &mut out);
                out.push(stamp(session, "session.synthetic", now, payload(&app, vec![("text", Value::from("The agent refused to continue"))])));
                let error = json!({ "message": "The agent refused to continue" });
                out.push(stamp(session, "session.execution.failed", now, payload(&app, vec![("error", error)])));
            }
            StopReason::Cancelled => {
                out.push(stamp(session, "session.execution.interrupted", now, payload(&app, vec![("reason", Value::from("user"))])));
            }
            _ => {
                out.push(stamp(session, "session.execution.succeeded", now, session_only(&app)));
            }
        }
        session.turn = None;
        session.sent = None;
        session.echo.clear();
        session.tools.clear();
        session.message = None;
        session.next_text = 0;
        session.next_reasoning = 0;
        out
    }

    /// The connection broke mid-turn: end it, so the app stops showing a run that cannot finish.
    pub fn failed(&mut self, session_id: &SessionId, detail: &str) -> Vec<Emitted> {
        let now = now_ms();
        let Some(session) = self.sessions.get_mut(&session_id.0.to_string()) else {
            return Vec::new();
        };
        if session.turn.is_none() {
            return Vec::new();
        }
        let mut out = Vec::new();
        close_streams(session, now, &mut out);
        let app = session.app.clone();
        let error = json!({ "message": detail });
        out.push(stamp(session, "session.execution.failed", now, payload(&app, vec![("error", error)])));
        session.turn = None;
        session.sent = None;
        session.echo.clear();
        out
    }
}

fn user_chunk(session: &mut Session, chunk: &ContentChunk, now: i64, out: &mut Vec<Emitted>) {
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

fn user_message(session: &mut Session, text: String, now: i64) -> Emitted {
    session.messages += 1;
    let app = session.app.clone();
    let id = format!("msg_user_{}", session.messages);
    let data = payload(&app, vec![("messageID", id.into()), ("text", text.into()), ("time", json!({ "created": now }))]);
    stamp(session, "session.user.message", now, data)
}

/// A `agent_message_chunk` or `agent_thought_chunk`: open the message and its part if needed, then
/// stream the delta.
fn text_chunk(session: &mut Session, chunk: &ContentChunk, now: i64, reasoning: bool, out: &mut Vec<Emitted>) {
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
fn ensure_message(session: &mut Session, wanted: Option<&str>, now: i64, out: &mut Vec<Emitted>) -> bool {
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
fn close_streams(session: &mut Session, now: i64, out: &mut Vec<Emitted>) {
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
fn close_text(session: &mut Session, now: i64, out: &mut Vec<Emitted>) {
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

fn tool_call(session: &mut Session, call: &ToolCall, now: i64, out: &mut Vec<Emitted>) {
    if !ensure_message(session, None, now, out) {
        return;
    }
    // A tool call ends the text before it: the answer after it is its own part (`transcript.rs`
    // pairs text parts by ordinal, so the row order follows the parts).
    close_text(session, now, out);
    let id = call.tool_call_id.0.to_string();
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

fn tool_update(session: &mut Session, update: &ToolCallUpdate, now: i64, out: &mut Vec<Emitted>) {
    if !ensure_message(session, None, now, out) {
        return;
    }
    let id = update.tool_call_id.0.to_string();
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

/// `plan` → the synthetic completed `todowrite` call the todo pill reads (`todos.rs:77-116`).
fn apply_plan(session: &mut Session, plan: &Plan, now: i64, out: &mut Vec<Emitted>) {
    plan_entries(session, plan.entries.iter().map(row_of).collect(), now, out);
}

fn apply_plan_update(session: &mut Session, update: &PlanUpdate, now: i64, out: &mut Vec<Emitted>) {
    // A Markdown plan (and a shape newer than this crate) has no entries to count, so the pill
    // keeps what it had.
    if let PlanUpdateContent::Items(items) = &update.plan {
        plan_entries(session, items.entries.iter().map(row_of).collect(), now, out);
    }
}

fn plan_entries(session: &mut Session, todos: Vec<Value>, now: i64, out: &mut Vec<Emitted>) {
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

fn row_of(entry: &PlanEntry) -> Value {
    let status = match entry.status {
        PlanEntryStatus::InProgress => "in_progress",
        PlanEntryStatus::Completed => "completed",
        _ => "pending",
    };
    json!({ "content": entry.content, "status": status })
}

fn compaction_update(session: &mut Session, compaction: &CompactionUpdate, now: i64, out: &mut Vec<Emitted>) {
    let id = compaction.compaction_id.0.to_string();
    let app = session.app.clone();
    match compaction.status {
        CompactionStatus::InProgress => {
            if session.compaction.as_deref() == Some(id.as_str()) {
                return;
            }
            session.compaction = Some(id.clone());
            let data = payload(&app, vec![("inputID", id.into()), ("reason", Value::from("auto"))]);
            out.push(stamp(session, "session.compaction.started", now, data));
        }
        CompactionStatus::Completed => {
            session.compaction = None;
            let data = payload(&app, vec![("inputID", id.into()), ("text", summary_of(compaction).into())]);
            out.push(stamp(session, "session.compaction.ended", now, data));
        }
        CompactionStatus::Failed => {
            session.compaction = None;
            let message = compaction.error.value().cloned().unwrap_or_else(|| "The compaction failed".to_owned());
            let error = json!({ "type": "compaction", "message": message });
            out.push(stamp(session, "session.compaction.failed", now, payload(&app, vec![("error", error)])));
        }
        _ => {}
    }
}

fn summary_of(compaction: &CompactionUpdate) -> String {
    compaction
        .summary
        .value()
        .map(|blocks| blocks.iter().map(text_of).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

/// The name the reducer derives a tool row's title and icon from: the agent's own tool name when
/// it sent one, else the ACP kind's closest OpenCode tool (`parse.rs:44-58`).
fn name_of(name: Option<&str>, kind: ToolKind) -> String {
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        return name.to_owned();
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

/// A running call's `metadata`: what it streamed so far, plus the agent's own raw output.
fn progress_metadata(content: Option<&[ToolCallContent]>, raw_output: Option<&Value>) -> Value {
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
fn content_of(content: Option<&[ToolCallContent]>) -> Value {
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

fn failure_message(update: &ToolCallUpdate, id: &str) -> String {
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

fn text_of(block: &ContentBlock) -> String {
    match block {
        ContentBlock::Text(text) => text.text.clone(),
        _ => String::new(),
    }
}

fn session_only(app: &str) -> Map<String, Value> {
    payload(app, Vec::new())
}

/// A `session.*` payload: the session it belongs to, then the fields §3.4 names.
fn payload(app: &str, fields: Vec<(&'static str, Value)>) -> Map<String, Value> {
    let mut data = Map::new();
    data.insert("sessionID".into(), app.into());
    for (key, value) in fields {
        data.insert(key.into(), value);
    }
    data
}

/// Stamps an event the way the event stream's reader does (`sse.rs:94-137`): `eventID` for
/// everything the reducer keys a message by, `executionEventID` and `eventCreated` for a run.
fn stamp(session: &mut Session, ty: &str, now: i64, mut data: Map<String, Value>) -> Emitted {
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
