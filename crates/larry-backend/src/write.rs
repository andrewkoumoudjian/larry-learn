//! What the app's writes become (`docs/larry/BACKEND_SEAM.md` §3.5, §4 "WP-B").
//!
//! The app hands [`Write`] values to the lane it got from [`Backend::writes`](opencode_kit::client::Backend::writes);
//! this module turns each one into ACP calls and the `session.*` events the app expects when the
//! agent has nothing to say (a turn starting, a rename that is only the store's). A prompt is
//! dispatched, not waited on: `session/prompt` returns as soon as it is written, and the turn ends
//! when the pump sees `PromptFinished` (§4 "WP-B" risk 1).
//!
//! What has no ACP equivalent is store-only or a no-op, exactly as §3.5 lists it: no inbox, no
//! fork, no revert, no shell, no worktree, no VCS. Those either change nothing or answer
//! [`WireKind::Unsupported`](opencode_kit::wire_error::WireKind::Unsupported).

use std::sync::atomic::Ordering;
use std::sync::{MutexGuard, PoisonError};

use larry_acp::schema::{
    ContentBlock, ResourceLink, SessionConfigOptionValue, SessionConfigValueId, SessionId,
    StopReason, TextContent,
};
use larry_acp::SessionMeta;
use opencode_kit::client::{Incoming, Write};
use opencode_kit::prompt::Prompt;
use opencode_kit::wire_error::{WireError, WireKind};
use serde_json::json;

use crate::machine::{self, Event, State};

/// The session this connection drives: the app's id and the agent's, once one is open. This is
/// data, not phase — the phase is [`crate::machine::State`].
#[derive(Debug, Default)]
pub(crate) struct Link {
    pub(crate) app: Option<String>,
    pub(crate) acp: Option<String>,
}

/// How a reopened session was brought back (`docs/larry/BACKEND_SEAM.md` §3.5 "preamble replay").
///
/// The agent decides: `session/load` when it advertises `loadSession`, else a fresh `session/new`
/// whose first prompt carries the store's recap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reopen {
    /// The connection already had this session open: nothing was asked of the agent.
    Open,
    /// `session/load`: the agent still has the transcript (its replay is suppressed, the store
    /// already holds those events).
    Loaded,
    /// `session/new`: a fresh agent session, seeded from the store's recap on the next prompt.
    Seeded,
}

impl crate::agent::Lane {
    /// One write, dispatched. The reply is the lane's (there is no caller to answer), so what the
    /// app learns from it arrives as `Incoming`s like everything else.
    ///
    /// # A Larry mode is not a provider mode
    ///
    /// Picking Learn, Review, Diagnose, … never reaches `session/set_mode`, and nothing here calls
    /// `AcpClient::set_mode`: `Mode::id` is Larry's alone (§7). The mode rides the **first prompt**
    /// as the preamble `larry_pedagogy::session_preamble` composes, which the app prepends to the
    /// text it sends — this lane sends exactly the `Prompt.text` it was handed, and a provider
    /// mode (`configOptions.mode`: build/plan) stays the agent's own business. That is why
    /// [`Write`] has no "switch mode" variant to map, and why adding one would be a bug.
    pub(crate) fn dispatch(&self, write: Write) {
        let mut batch = Vec::new();
        match write {
            Write::Prompt { session, text } => {
                let prompt = Prompt { text, ..Prompt::default() };
                self.prompt(&session, &prompt, None, &mut batch);
            }
            Write::Send { session, prompt } | Write::SendFromRevert { session, prompt } => {
                let id = prompt.id.clone();
                self.prompt(&session, &prompt, id.as_deref(), &mut batch);
            }
            Write::Start { directory, prompt } => {
                let session = opencode_kit::client::session_id();
                let id = prompt.id.clone();
                self.start_session(&session, &directory, &prompt, id.as_deref(), &mut batch);
            }
            Write::Create { directory, text } => {
                let session = opencode_kit::client::session_id();
                let prompt = Prompt { text, ..Prompt::default() };
                self.start_session(&session, &directory, &prompt, None, &mut batch);
            }
            Write::StartAs { session, directory, prompt } => {
                let id = prompt.id.clone();
                self.prompt_as(&session, &directory, &prompt, id.as_deref(), &mut batch);
            }
            Write::Interrupt(session) => self.cancel(&session, &mut batch),
            Write::Permission { session, request, decision } => self.reply_permission(&session, &request, &decision, &mut batch),
            Write::Rename { session, title } => {
                if let Some(disk) = self.disk() {
                    disk.rename(&session, &title);
                }
                let data = json!({ "sessionID": session, "title": title });
                batch.push(event("session.renamed", data));
            }
            Write::Delete(session) => {
                if let Some(disk) = self.disk() {
                    disk.delete(&session);
                }
                batch.push(event("session.deleted", json!({ "sessionID": session })));
            }
            Write::Archive(session) => {
                if let Some(disk) = self.disk() {
                    disk.archive(&session);
                }
                batch.push(event("session.archived", json!({ "sessionID": session })));
            }
            Write::Unarchive(session) => {
                if let Some(disk) = self.disk() {
                    disk.unarchive(&session);
                }
                batch.push(event("session.unarchived", json!({ "sessionID": session })));
            }
            Write::View { session, idle } => {
                if let Some(disk) = self.disk() {
                    disk.mark_viewed(&session);
                }
                batch.push(event("session.viewed", json!({ "sessionID": session, "idle": idle })));
            }
            Write::Metadata { session, metadata } => {
                if let Some(disk) = self.disk() {
                    disk.set_metadata(&session, &metadata);
                }
                batch.push(event("session.metadata.updated", json!({ "sessionID": session, "metadata": metadata })));
            }
            // §3.5: compaction is a plain prompt, because ACP v1 reports compactions but cannot ask
            // for one.
            Write::Compact { session, id, .. } => {
                let prompt = Prompt { text: "Summarise the conversation so far.".to_owned(), ..Prompt::default() };
                self.prompt(&session, &prompt, Some(&id), &mut batch);
            }
            Write::Tracked { ticket, write } => {
                self.dispatch(*write);
                batch.push(Incoming::Settled { ticket, result: Ok(None) });
            }
            Write::Cancel { session, item } | Write::Deliver { session, item, .. } => {
                // §3.5: the inbox is Larry's own; the agent has no queue to change.
                batch.push(Incoming::Inbox { session, items: vec![json!({ "id": item }) ] });
            }
            Write::Form { session, form, .. } | Write::CancelForm { session, form, .. } => {
                // A form the dock answered: ACP's forms arrive as `elicitation/create`, which this
                // client does not advertise, so there is nothing to send back.
                batch.push(event("form.replied", json!({ "sessionID": session, "id": form })));
            }
            Write::Background { .. }
            | Write::Fork { .. }
            | Write::RevertStage { .. }
            | Write::RevertClear(_)
            | Write::RevertCommit(_)
            | Write::TakeBack { .. } => {
                // §3.5: no session snapshot, no fork, no revert, no backgrounding. Those writes
                // change nothing here, and the panels behind them are hidden (§5).
                batch.push(Incoming::Status("this backend has nothing to change for that write".to_owned()));
            }
            Write::Shell { .. } => {
                batch.push(Incoming::Failed(WireError::new("POST", "/api/session/shell", WireKind::Unsupported)));
            }
            Write::Reload | Write::OpenProject { .. } | Write::StartInNewWorktree { .. } => {
                batch.push(Incoming::Status("this backend opens sessions in the subject directory".to_owned()));
            }
            Write::Gated { gate, write } => {
                if matches!(gate.recv(), Ok(true)) {
                    self.dispatch(*write);
                }
                return;
            }
        }
        self.deliver(batch);
    }

    /// `method path [body]`, for the app's direct `Server::write` calls: the same actions as the
    /// lane's, addressed the way OpenCode addresses them.
    pub(crate) fn route(&self, method: &'static str, path: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value, WireError> {
        let (route, _) = path.split_once('?').unwrap_or((path, ""));
        let body = body.unwrap_or(serde_json::Value::Null);
        if let Some(rest) = route.strip_prefix("/api/session/") {
            let parts: Vec<&str> = rest.split('/').collect();
            match parts.as_slice() {
                [session, "interrupt"] => {
                    let mut batch = Vec::new();
                    self.cancel(session, &mut batch);
                    self.deliver(batch);
                    return Ok(serde_json::Value::Null);
                }
                [session, "permission", request, "reply"] => {
                    let mut batch = Vec::new();
                    self.reply_permission(session, request, body["decision"].as_str().unwrap_or("once"), &mut batch);
                    self.deliver(batch);
                    return Ok(serde_json::Value::Null);
                }
                [session, "prompt"] => {
                    let prompt = Prompt { text: body["text"].as_str().unwrap_or_default().to_owned(), ..Prompt::default() };
                    let mut batch = Vec::new();
                    self.prompt(session, &prompt, None, &mut batch);
                    self.deliver(batch);
                    return Ok(serde_json::Value::Null);
                }
                _ => {}
            }
        }
        Err(WireError::new(method, path, WireKind::Unsupported))
    }

    /// Allocates a stored session row, promotes draft tabs via `Incoming::Created`, and sends the
    /// first prompt.
    fn start_session(&self, app: &str, directory: &str, prompt: &Prompt, id: Option<&str>, batch: &mut Vec<Incoming>) {
        self.ensure_stored(app, directory, prompt);
        if let Some(row) = self.store.get(app) {
            let info = opencode_kit::model::parse_session(&row);
            self.deliver(vec![Incoming::Created(info)]);
        }
        self.prompt_as(app, directory, prompt, id, batch);
    }

    /// Sends `prompt` as a turn of `app`'s session, opening the session first when it is not open.
    fn prompt(&self, app: &str, prompt: &Prompt, id: Option<&str>, batch: &mut Vec<Incoming>) {
        self.prompt_as(app, "", prompt, id, batch);
    }

    /// Ensures `<subject>/sessions/<app>.jsonl` exists in the on-disk store before events or
    /// `acpSessionId` are appended to it.
    fn ensure_stored(&self, app: &str, directory: &str, prompt: &Prompt) {
        let Some(disk) = self.disk() else { return };
        if disk.exists(app) {
            return;
        }
        let cwd = if directory.is_empty() || !std::path::Path::new(directory).is_dir() {
            self.directory.clone()
        } else {
            std::path::PathBuf::from(directory)
        };
        let shown = prompt.display_text.as_deref().unwrap_or(&prompt.text);
        let header = crate::store::Header {
            session_id: app.to_owned(),
            cwd: cwd.display().to_string(),
            agent: prompt.agent.clone().unwrap_or_else(|| "learn".to_owned()),
            model: prompt.model.as_ref().map(|m| m.id.clone()).unwrap_or_default(),
            provider: prompt.model.as_ref().map(|m| m.provider.clone()).filter(|p| !p.is_empty()).unwrap_or_else(|| self.provider.clone()),
            created: 0,
            title: auto_title(shown),
            acp_session_id: None,
            parent: None,
            subject: cwd.file_name().and_then(|n| n.to_str()).map(str::to_owned),
            mode: prompt.agent.clone(),
        };
        disk.create(&cwd, header);
    }

    /// [`Self::prompt`], where `app` is the session id the app chose and `directory` the subject
    /// folder to open it in.
    fn prompt_as(&self, app: &str, directory: &str, prompt: &Prompt, id: Option<&str>, batch: &mut Vec<Incoming>) {
        self.ensure_stored(app, directory, prompt);
        let session = match self.open_session(app, directory, id, batch) {
            Some((session, _)) => session,
            None => return,
        };
        let (wire_prompt, taken_recap) = self.with_preamble(prompt);
        // §3.4: a model switch is `session/set_config_option`, and the value must be the agent's
        // own opaque one — the catalog row's `acpValue`, found back through its `providerID`/`id`.
        if let Some(model) = &wire_prompt.model {
            self.switch_model(&session, model, batch);
        }
        let turn = self.turn.fetch_add(1, Ordering::Relaxed) + 1;
        let effects = {
            let mut state = self.state();
            machine::step(&mut state, Event::Prompt { session: app.to_owned(), turn })
        };
        let mut sent = false;
        for effect in effects {
            match effect {
                machine::Effect::SendPrompt { .. } => {
                    let blocks = blocks_of(&wire_prompt);
                    // Mark running and arm the translator BEFORE `client.prompt` writes to the
                    // agent: a very fast turn can otherwise finish in `Pump` before we set
                    // `running`, leaving the UI permanently busy.
                    self.view.set_running(Some(app));
                    let started = self.translator().prompted(&session.0, &wire_prompt.text, turn);
                    match self.client().and_then(|client| client.prompt(session.clone(), blocks).map_err(|error| error.to_string())) {
                        Ok(_handle) => {
                            sent = true;
                            // Persist the learner's own text (without injected pedagogy preamble)
                            // so reopening the session from disk restores every user turn.
                            let shown = prompt.display_text.as_deref().unwrap_or(&prompt.text);
                            if !shown.trim().is_empty() {
                                let msg_id = id.map(str::to_owned).unwrap_or_else(|| format!("msg_user_{turn}"));
                                let now = crate::translate::now_ms();
                                let user_data = json!({
                                    "sessionID": app,
                                    "messageID": msg_id,
                                    "text": shown,
                                    "time": { "created": now },
                                });
                                self.record(app, "session.user.message", &user_data);
                            }
                            // The delivery receipt (`send_failed`'s `Accepted`): the agent took the
                            // turn, so the bubble stops saying "the server hasn't answered yet".
                            if let Some(id) = id {
                                batch.push(Incoming::PromptAccepted { session: app.to_owned(), id: id.to_owned() });
                            }
                            batch.extend(started.into_iter().map(|(ty, data)| event(&ty, data)));
                        }
                        Err(error) => {
                            self.view.set_running(None);
                            self.translator().abort_prompt(&session.0);
                            if let Some(recap) = taken_recap.clone() {
                                *self.preamble() = Some(recap);
                            }
                            reject_turn(self, app, turn);
                            let error = WireError::new("POST", "/api/session/prompt", WireKind::Other(error));
                            match id {
                                Some(id) => batch.push(Incoming::SendFailed { session: app.to_owned(), id: id.to_owned(), error }),
                                None => batch.push(Incoming::Failed(error)),
                            }
                        }
                    }
                }
                machine::Effect::Announce { note } => batch.push(Incoming::Status(note)),
                _ => {}
            }
        }
        if !sent {
            if let Some(recap) = taken_recap {
                *self.preamble() = Some(recap);
            }
            // The machine refused the turn (a turn is already running): the app keeps it queued.
            batch.push(Incoming::Status("the agent is busy; the prompt was not sent".to_owned()));
        }
    }

    /// Steps the machine back to `Ready` after a prompt that never reached the agent.
    fn cancel(&self, app: &str, batch: &mut Vec<Incoming>) {
        let effects = {
            let mut state = self.state();
            machine::step(&mut state, Event::Cancel { session: app.to_owned() })
        };
        for effect in effects {
            match effect {
                machine::Effect::Cancel { session } => {
                    let Some(acp) = self.acp_session(app) else {
                        batch.push(Incoming::Status("no turn is running".to_owned()));
                        return;
                    };
                    match self.client().and_then(|client| client.cancel(session_id(&acp)).map_err(|error| error.to_string())) {
                        Ok(()) => batch.push(Incoming::InterruptAcknowledged { session, interrupted: true }),
                        Err(error) => batch.push(Incoming::Status(error)),
                    }
                }
                machine::Effect::Announce { note } => batch.push(Incoming::Status(note)),
                _ => {}
            }
        }
    }

    /// The dock's answer to a permission: the option the agent offered, or a cancellation.
    fn reply_permission(&self, app: &str, request: &str, decision: &str, batch: &mut Vec<Incoming>) {
        let (request_id, outcome) = self.pending.reply(request, decision);
        let mut sent = true;
        if !matches!(&request_id, larry_acp::schema::RequestId::Null)
            && let Err(error) = self.client().and_then(|client| client.respond_permission(request_id, outcome).map_err(|error| error.to_string()))
        {
            sent = false;
            batch.push(Incoming::Status(error));
        }
        if sent {
            batch.push(event("permission.replied", json!({ "sessionID": app, "requestID": request })));
        }
    }

    /// Opens the session `app` runs as, when the agent does not have it open, and returns the
    /// agent's id for it: the agent is started first when it is not running, a session the agent
    /// remembers is replayed (`session/load`), and any other one is a fresh `session/new` (seeded
    /// with the store's recap when `app` already has a transcript, §3.5 "preamble replay").
    ///
    /// One agent process serves every session of its subject, one turn at a time: opening another
    /// session while a turn runs is refused with a reason, never dropped.
    fn open_session(&self, app: &str, directory: &str, id: Option<&str>, batch: &mut Vec<Incoming>) -> Option<(SessionId, Reopen)> {
        let fail = |batch: &mut Vec<Incoming>, reason: String| {
            let error = WireError::new("POST", "/api/session", WireKind::Other(reason));
            batch.push(match id {
                Some(id) => Incoming::SendFailed { session: app.to_owned(), id: id.to_owned(), error },
                None => Incoming::Failed(error),
            });
        };
        let phase = self.state().clone();
        match phase {
            State::Ready { session } | State::Prompting { session, .. } if session == app => {
                if let Some(acp) = self.acp_session(app) {
                    return Some((session_id(&acp), Reopen::Open));
                }
            }
            State::Prompting { .. } => {
                fail(batch, "Larry is still answering in another session of this subject. Send again when it's done.".to_owned());
                return None;
            }
            _ => {}
        }
        let client = match self.client() {
            Ok(client) => client,
            Err(reason) => {
                fail(batch, reason);
                return None;
            }
        };
        let cwd = if directory.is_empty() || !std::path::Path::new(directory).is_dir() {
            self.directory.clone()
        } else {
            std::path::PathBuf::from(directory)
        };
        let known = self.disk().and_then(|disk| disk.acp_session(app));
        if self.can_load()
            && let Some(acp) = known
        {
            {
                // Named before the call: the agent replays while `session/load` is still in
                // flight, and those updates must be filed under the app's own session id.
                let mut translator = self.translator();
                translator.replaying(&acp, true);
                translator.bind(&acp, app);
            }
            match client.load_session(SessionId::new(acp.clone()), cwd.clone(), self.mcp_servers()) {
                Ok(meta) => {
                    let _ = self.standby.lock().unwrap_or_else(PoisonError::into_inner).take();
                    self.ready(app, &acp, &meta, batch);
                    return Some((session_id(&acp), Reopen::Loaded));
                }
                Err(error) => {
                    self.translator().replaying(&acp, false);
                    batch.push(Incoming::Status(format!("the agent could not replay this session ({error}); starting a fresh one")));
                }
            }
        }
        // The agent may speak about the session before it answers with its id
        // (`available_commands_update`): the translator files those under `app` from here on.
        self.translator().opening(Some(app));
        // The session `warm` opened for this subject, when there is one: same folder, same tools.
        let standby = self.standby.lock().unwrap_or_else(PoisonError::into_inner).take();
        let opened = match standby {
            Some(meta) => Ok(meta),
            None => client.new_session(cwd, self.mcp_servers()),
        };
        self.translator().opening(None);
        match opened {
            Ok(meta) => {
                let acp = meta.session_id.0.to_string();
                self.ready(app, &acp, &meta, batch);
                if let Some(disk) = self.disk() {
                    let recap = disk.replay_preamble(app);
                    if !recap.trim().is_empty() {
                        *self.preamble() = Some(recap);
                    }
                }
                Some((meta.session_id, Reopen::Seeded))
            }
            Err(error) => {
                fail(batch, crate::agent::explain(&self.provider, &error.to_string()));
                None
            }
        }
    }

    /// Brings the app's session `app` back onto this connection (§3.5 "preamble replay"), as
    /// [`Self::open_session`] does before a prompt.
    ///
    /// # Errors
    ///
    /// A [`WireError`] when the agent cannot start, a turn of another session is running, or the
    /// agent refuses both calls.
    pub(crate) fn reopen(&self, app: &str) -> Result<Reopen, WireError> {
        let mut batch = Vec::new();
        let opened = self.open_session(app, "", None, &mut batch);
        let failure = batch.iter().find_map(|message| match message {
            Incoming::Failed(error) => Some(error.clone()),
            _ => None,
        });
        self.deliver(batch);
        match (opened, failure) {
            (Some((_, how)), _) => Ok(how),
            (None, Some(error)) => Err(error),
            (None, None) => Err(WireError::new("POST", "/api/session/reopen", WireKind::Other("the session could not be opened".to_owned()))),
        }
    }

    /// Starts the agent and opens the session the first prompt will take ([`Self::open_session`]),
    /// so the composer lists the agent's models and efforts before anything is sent. Nothing to do
    /// when a session is already open or waiting; a failure is reported on the first prompt, which
    /// starts again.
    pub(crate) fn prepare(&self) {
        let Ok(client) = self.client() else { return };
        if matches!(*self.state(), State::Ready { .. } | State::Prompting { .. }) {
            return;
        }
        // Held across `session/new`: a first prompt arriving meanwhile waits for this session
        // rather than opening a second one.
        let mut standby = self.standby.lock().unwrap_or_else(PoisonError::into_inner);
        if standby.is_some() {
            return;
        }
        let Ok(meta) = client.new_session(self.directory.clone(), self.mcp_servers()) else { return };
        if let Some(options) = &meta.config_options {
            self.view.set_config_options(options);
        }
        *standby = Some(meta);
        drop(standby);
        self.deliver(vec![
            event("model.updated", json!({})),
            event("provider.updated", json!({})),
            event("agent.updated", json!({})),
        ]);
    }

    /// Puts the connection in `Ready` for `app`, bound to the agent's session `acp`.
    fn ready(&self, app: &str, acp: &str, meta: &SessionMeta, batch: &mut Vec<Incoming>) {
        if let Some(options) = &meta.config_options {
            self.view.set_config_options(options);
        }
        self.force_tool_mode(&meta.session_id, batch);
        self.bind(app, acp);
        self.translator().bind(acp, app);
        if let Some(disk) = self.disk() {
            disk.record_acp_session(app, acp);
        }
        let effects = {
            let mut state = self.state();
            machine::step(&mut state, Event::SessionOpened { session: app.to_owned() })
        };
        for effect in effects {
            if let machine::Effect::Announce { note } = effect {
                batch.push(Incoming::Status(note));
            }
        }
    }

    /// `prompt` with the reopened session's recap in front of it, returning the recap so a failed
    /// send can re-arm it (§3.5).
    fn with_preamble(&self, prompt: &Prompt) -> (Prompt, Option<String>) {
        match self.preamble().take() {
            Some(recap) => (Prompt { text: format!("{recap}\n\n{}", prompt.text), ..prompt.clone() }, Some(recap)),
            None => (prompt.clone(), None),
        }
    }

    /// The recap a [`Reopen::Seeded`] left for the next prompt.
    fn preamble(&self) -> MutexGuard<'_, Option<String>> {
        self.recap.lock().unwrap_or_else(PoisonError::into_inner)
    }


    /// Puts the agent's own mode on the value that lets tools run, when the session opened on a
    /// read-only one (§7: opencode's `build`/`plan` are config options, not ACP modes).
    ///
    /// This is not a mode switch for the learner: Larry's modes are not provider modes and are
    /// never written here — they ride the first prompt's preamble (see `dispatch`). The agent's
    /// mode stays its own business; it is only kept from being unable to run a tool at all.
    fn force_tool_mode(&self, session: &SessionId, batch: &mut Vec<Incoming>) {
        let Some((option, value)) = self.view.tool_mode() else {
            return;
        };
        let value = SessionConfigOptionValue::value_id(SessionConfigValueId::new(value));
        if let Err(error) = self.client().and_then(|client| client.set_config_option(session.clone(), option, value).map_err(|error| error.to_string())) {
            batch.push(Incoming::Status(format!("the agent's own mode could not be switched: {error}")));
        }
    }

    /// Switches the session's model to `model` before a prompt runs, when the agent lists it.
    ///
    /// The catalog is the only place the agent's opaque value is known, so a model the agent does
    /// not list is left alone (and said so) rather than guessed at.
    fn switch_model(&self, session: &SessionId, model: &opencode_kit::model::ModelRef, batch: &mut Vec<Incoming>) {
        // Switch model first (when it actually differs from the session's current model), THEN
        // apply effort so switching models cannot reset the chosen thought level.
        match self.view.model_value(model) {
            Some((config, value)) => {
                if self.view.model_current().as_deref() != Some(value.as_str()) {
                    let value = SessionConfigOptionValue::value_id(SessionConfigValueId::new(value));
                    if let Err(error) = self.client().and_then(|client| client.set_config_option(session.clone(), config, value).map_err(|error| error.to_string())) {
                        batch.push(Incoming::Status(error));
                    }
                }
            }
            None => {
                batch.push(Incoming::Status(format!(
                    "{} is not in the agent's model list; keeping the session's model",
                    model.display()
                )));
            }
        }
        if let Some((config, value)) = self.view.effort_value(&model.variant) {
            let value = SessionConfigOptionValue::value_id(SessionConfigValueId::new(value));
            if let Err(error) = self.client().and_then(|client| client.set_config_option(session.clone(), config, value).map_err(|error| error.to_string())) {
                batch.push(Incoming::Status(error));
            }
        }
    }

    /// The agent's id for the app's session `app`, once one is open.
    pub(crate) fn acp_session(&self, app: &str) -> Option<String> {
        let link = self.link.lock().unwrap_or_else(|poison| poison.into_inner());
        link.acp.clone().filter(|_| link.app.as_deref() == Some(app))
    }

    fn bind(&self, app: &str, acp: &str) {
        let mut link = self.link.lock().unwrap_or_else(|poison| poison.into_inner());
        link.app = Some(app.to_owned());
        link.acp = Some(acp.to_owned());
    }
}

/// A prompt as ACP content: its text, then one resource link per attached file (§3.4).
fn blocks_of(prompt: &Prompt) -> Vec<ContentBlock> {
    let mut blocks = vec![ContentBlock::Text(TextContent::new(prompt.text.clone()))];
    for file in &prompt.attachments {
        blocks.push(ContentBlock::ResourceLink(ResourceLink::new(file.name.clone(), format!("file://{}", file.path))));
    }
    blocks
}

/// An ACP session id from the string the pump and the lane pass around.
fn session_id(acp: &str) -> SessionId {
    SessionId::new(acp)
}

/// A prompt that never reached the agent ends its turn at once, so the machine is `Ready` again.
fn reject_turn(lane: &crate::agent::Lane, app: &str, turn: u64) {
    let mut state = lane.state();
    drop(machine::step(&mut state, Event::PromptFinished { session: app.to_owned(), turn, stop: StopReason::Cancelled }));
}

fn event(ty: &str, data: serde_json::Value) -> Incoming {
    Incoming::Event { ty: ty.to_owned(), data }
}

/// First-line session title derived from the learner's opening prompt, clamped to 60 characters.
fn auto_title(text: &str) -> String {
    let flat: String = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if flat.is_empty() {
        return "New session".to_owned();
    }
    if flat.chars().count() <= 60 {
        return flat;
    }
    let mut cut: String = flat.chars().take(59).collect();
    cut.push('…');
    cut
}
