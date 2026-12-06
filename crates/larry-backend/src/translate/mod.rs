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
//!
//! # Where things live
//!
//! [`mod@text`] opens and closes the message's text and reasoning parts, [`mod@tool`] the tool rows
//! (including the synthetic ones), [`mod@plan`] the `todowrite` the todo pill reads, [`mod@turn`]
//! the end of a turn and compactions, and [`mod@event`] the envelope every event carries.

mod event;
mod plan;
mod text;
mod tool;
mod turn;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use larry_acp::schema::{SessionId, SessionUpdate, StopReason};
use serde_json::Value;

use crate::read::View;

/// Unix milliseconds, for a caller that stamps something outside a translated event.
pub(crate) use event::now_ms;

/// One translated event: opencode's `(ty, data)`, ready to become `Incoming::Event`.
pub type Emitted = (String, Value);

/// The ACP → opencode translator of one agent connection.
pub struct Translator {
    view: Arc<View>,
    sessions: HashMap<String, Session>,
    /// The app session a `session/new` in flight will be filed under. The agent may send
    /// session-scoped updates (`available_commands_update`) before it answers with the ACP id, and
    /// those carry the same `data.sessionID` as the rest of the turn (§7).
    opening: Option<String>,
}

/// Per-ACP-session translation state: the counters and open parts the events need.
#[derive(Debug, Default)]
pub(crate) struct Session {
    /// The session id the app uses for this ACP session.
    app: String,
    /// The `eventID` counter (`evt_<n>`), and the `msg_<n>` counter for synthesised ids.
    events: u64,
    messages: u64,
    /// The assistant message open now, and the parts streaming in it.
    message: Option<String>,
    text: Option<text::Stream>,
    reasoning: Option<text::Stream>,
    /// Next ordinal of each kind within the open message (the reducer pairs parts by it).
    next_text: usize,
    next_reasoning: usize,
    /// Tool calls announced this turn (an id is never reused across turns).
    tools: HashSet<String>,
    /// Calls that are the agent's own housekeeping (Claude Code's `ToolSearch`, which loads the
    /// schemas of the tools it is about to use), never shown: a learner reads "Used its tools" as
    /// noise, and the preamble asks the tutor not to narrate tool mechanics either.
    quiet: HashSet<String>,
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

impl Translator {
    /// A translator whose pickers answer from `view`.
    pub fn new(view: Arc<View>) -> Translator {
        Translator { view, sessions: HashMap::new(), opening: None }
    }

    /// Names the app's session for `acp` (what the agent's updates are shown as).
    pub fn bind(&mut self, acp: &str, app: &str) {
        let session = self.sessions.entry(acp.to_owned()).or_default();
        if session.app.is_empty() || session.app.starts_with("ses_acp_") {
            session.app = app.to_owned();
        }
    }

    /// Names the app's session for a `session/new` the write lane just sent, before its ACP id is
    /// known; `None` once the id arrived and [`Translator::bind`] has taken over.
    pub fn opening(&mut self, app: Option<&str>) {
        self.opening = app.map(str::to_owned);
    }

    /// The app's id for an ACP session nothing has named yet: the one opening, else a placeholder.
    fn unbound(&self, key: &str) -> String {
        self.opening.clone().unwrap_or_else(|| format!("ses_acp_{key}"))
    }

    /// The app's id for the ACP session `session_id`, binding the synthesised one on first sight.
    pub fn app_session(&mut self, session_id: &SessionId) -> String {
        let key = session_id.0.to_string();
        let unbound = self.unbound(&key);
        let session = self.sessions.entry(key).or_default();
        if session.app.is_empty() {
            session.app = unbound;
        }
        session.app.clone()
    }

    /// Every ACP session this translator has seen.
    pub fn acp_sessions(&self) -> Vec<String> {
        self.sessions.keys().cloned().collect()
    }

    /// The app sent `text` as `turn` of `acp`'s session: an echo of it is not a second message, and
    /// a live turn is never mistaken for a replay.
    pub fn prompted(&mut self, acp: &str, text: &str, turn: u64) -> Vec<Emitted> {
        let now = now_ms();
        let session = self.sessions.entry(acp.to_owned()).or_default();
        session.turn = Some(turn);
        session.sent = Some(text.to_owned());
        session.echo.clear();
        session.tools.clear();
        session.quiet.clear();
        session.replaying = false;
        let app = session.app.clone();
        vec![event::stamp(session, "session.execution.started", now, event::session_only(&app))]
    }

    /// Rolls back [`Self::prompted`] when `session/prompt` fails before reaching the agent.
    pub fn abort_prompt(&mut self, acp: &str) {
        if let Some(session) = self.sessions.get_mut(acp) {
            session.turn = None;
            session.sent = None;
            session.echo.clear();
        }
    }

    /// `session/load` replays the earlier transcript before the new turn: display comes from the
    /// store, so drop what arrives meanwhile (§7). The first prompt of the reopened session clears
    /// it again (`prompted`), so a replay can never swallow a live answer.
    pub fn replaying(&mut self, acp: &str, on: bool) {
        self.sessions.entry(acp.to_owned()).or_default().replaying = on;
    }

    /// Whether session `app` is replaying a `session/load` right now: what the agent re-sends may
    /// be shown, but the store already holds those lines and must not receive them twice (§3.5).
    pub fn replaying_app(&self, app: &str) -> bool {
        self.sessions.values().any(|session| session.app == app && session.replaying)
    }

    /// One `session/update`.
    pub fn update(&mut self, session_id: &SessionId, update: &SessionUpdate) -> Vec<Emitted> {
        let key = session_id.0.to_string();
        let now = now_ms();
        let Translator { view, sessions, opening } = self;
        let unbound = opening.clone().unwrap_or_else(|| format!("ses_acp_{key}"));
        let session = sessions.entry(key).or_default();
        if session.app.is_empty() {
            session.app = unbound;
        }
        let mut out = Vec::new();
        match update {
            SessionUpdate::UserMessageChunk(chunk) => text::user_chunk(session, chunk, now, &mut out),
            SessionUpdate::AgentMessageChunk(chunk) => {
                if !session.replaying {
                    text::text_chunk(session, chunk, now, false, &mut out);
                }
            }
            SessionUpdate::AgentThoughtChunk(chunk) => {
                if !session.replaying {
                    text::text_chunk(session, chunk, now, true, &mut out);
                }
            }
            SessionUpdate::ToolCall(call) => {
                if !session.replaying {
                    tool::tool_call(session, call, now, &mut out);
                }
            }
            SessionUpdate::ToolCallUpdate(update) => {
                if !session.replaying {
                    tool::tool_update(session, update, now, &mut out);
                }
            }
            SessionUpdate::Plan(plan) => {
                if !session.replaying {
                    plan::apply(session, plan, now, &mut out);
                }
            }
            SessionUpdate::PlanUpdate(update) => {
                if !session.replaying {
                    plan::apply_update(session, update, now, &mut out);
                }
            }
            SessionUpdate::PlanRemoved(_) => {
                if !session.replaying {
                    plan::entries(session, Vec::new(), now, &mut out);
                }
            }
            SessionUpdate::AvailableCommandsUpdate(commands) => {
                if view.set_commands(&commands.available_commands) {
                    let app = session.app.clone();
                    out.push(event::stamp(session, "command.updated", now, event::session_only(&app)));
                }
            }
            // The agent's own mode (`build`/`plan`): never shown, never a Larry mode (§7). The
            // session is forced onto the tool-capable one when it opens (`write.rs`).
            SessionUpdate::CurrentModeUpdate(_) => {}
            SessionUpdate::ConfigOptionUpdate(options) => {
                let model = view.model_current();
                if view.set_config_options(&options.config_options) {
                    let app = session.app.clone();
                    out.push(event::stamp(session, "config.updated", now, event::session_only(&app)));
                    out.push(event::stamp(session, "model.updated", now, event::session_only(&app)));
                    out.push(event::stamp(session, "provider.updated", now, event::session_only(&app)));
                    // Agent rows carry `model`, and the pickers refetch `/api/agent` on
                    // `agent.updated` (`apps/desktop/src/session/events/invalidate.rs:39`).
                    if view.model_current() != model {
                        out.push(event::stamp(session, "agent.updated", now, event::session_only(&app)));
                    }
                }
            }
            SessionUpdate::SessionInfoUpdate(info) => {
                if let Some(title) = info.title.value() {
                    let app = session.app.clone();
                    let data = event::payload(&app, vec![("title", title.clone().into())]);
                    out.push(event::stamp(session, "session.renamed", now, data));
                }
            }
            SessionUpdate::UsageUpdate(usage) => turn::usage(session, usage, now, &mut out),
            SessionUpdate::Notice(notice) => {
                let app = session.app.clone();
                let mut fields = vec![("text", Value::from(notice.title.clone()))];
                if let Some(description) = &notice.description {
                    fields.push(("description", description.clone().into()));
                }
                out.push(event::stamp(session, "session.synthetic", now, event::payload(&app, fields)));
            }
            SessionUpdate::CompactionUpdate(compaction) => turn::compaction_update(session, compaction, now, &mut out),
            SessionUpdate::CompactionSummaryChunk(chunk) => turn::compaction_chunk(session, chunk, now, &mut out),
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
        turn::finished(session, stop, now, &mut out);
        out
    }

    /// The connection broke mid-turn: end it, so the app stops showing a run that cannot finish.
    pub fn failed(&mut self, session_id: &SessionId, detail: &str) -> Vec<Emitted> {
        let now = now_ms();
        let Some(session) = self.sessions.get_mut(&session_id.0.to_string()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        turn::failed(session, detail, now, &mut out);
        out
    }
}
