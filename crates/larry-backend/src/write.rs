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

use larry_acp::schema::{
    ContentBlock, ResourceLink, SessionConfigOptionValue, SessionConfigValueId, SessionId,
    StopReason, TextContent,
};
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
            Write::Start { directory, prompt } => self.prompt(&directory, &prompt, None, &mut batch),
            Write::Create { directory, text } => {
                let prompt = Prompt { text, ..Prompt::default() };
                self.prompt(&directory, &prompt, None, &mut batch);
            }
            Write::StartAs { session, directory, prompt } => {
                let id = prompt.id.clone();
                self.prompt_as(&session, &directory, &prompt, id.as_deref(), &mut batch);
            }
            Write::Interrupt(session) => self.cancel(&session, &mut batch),
            Write::Permission { session, request, decision } => self.reply_permission(&session, &request, &decision, &mut batch),
            Write::Rename { session, title } => {
                let data = json!({ "sessionID": session, "title": title });
                batch.push(event("session.renamed", data));
            }
            Write::Delete(session) => {
                batch.push(event("session.deleted", json!({ "sessionID": session })));
            }
            Write::Archive(session) => {
                batch.push(event("session.archived", json!({ "sessionID": session })));
            }
            Write::Unarchive(session) => {
                batch.push(event("session.unarchived", json!({ "sessionID": session })));
            }
            Write::View { session, idle } => {
                batch.push(event("session.viewed", json!({ "sessionID": session, "idle": idle })));
            }
            Write::Metadata { session, metadata } => {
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
            Write::Gated { write, .. } => self.dispatch(*write),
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

    /// Sends `prompt` as a turn of `app`'s session, opening the session first when it is not open.
    fn prompt(&self, app: &str, prompt: &Prompt, id: Option<&str>, batch: &mut Vec<Incoming>) {
        self.prompt_as(app, app, prompt, id, batch);
    }

    /// [`Self::prompt`], where `app` is the session id the app chose and `directory` the subject
    /// folder to open it in.
    fn prompt_as(&self, app: &str, directory: &str, prompt: &Prompt, id: Option<&str>, batch: &mut Vec<Incoming>) {
        let session = match self.open_session(app, directory, batch) {
            Some(session) => session,
            None => return,
        };
        // §3.4: a model switch is `session/set_config_option`, and the value must be the agent's
        // own opaque one — the catalog row's `acpValue`, found back through its `providerID`/`id`.
        if let Some(model) = &prompt.model {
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
                    let blocks = blocks_of(prompt);
                    match self.client.prompt(session.clone(), blocks) {
                        Ok(handle) => {
                            sent = true;
                            self.view.set_running(Some(app));
                            let translated = self.translator().prompted(&session.0, &prompt.text, handle.turn);
                            batch.extend(translated.into_iter().map(|(ty, data)| event(&ty, data)));
                        }
                        Err(error) => {
                            reject_turn(self, app, turn);
                            let error = WireError::new("POST", "/api/session/prompt", WireKind::Other(error.to_string()));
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
                    match self.client.cancel(session_id(&acp)) {
                        Ok(()) => batch.push(Incoming::InterruptAcknowledged { session, interrupted: true }),
                        Err(error) => batch.push(Incoming::Status(error.to_string())),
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
            && let Err(error) = self.client.respond_permission(request_id, outcome)
        {
            sent = false;
            batch.push(Incoming::Status(error.to_string()));
        }
        if sent {
            batch.push(event("permission.replied", json!({ "sessionID": app, "requestID": request })));
        }
    }

    /// Opens the session `app` runs as, when it is not open yet, and returns the agent's id for it.
    fn open_session(&self, app: &str, directory: &str, batch: &mut Vec<Incoming>) -> Option<SessionId> {
        let phase = self.state().clone();
        match phase {
            State::Ready { session } | State::Prompting { session, .. } if session == app => {
                return self.acp_session(app).map(|acp| session_id(&acp));
            }
            State::Initializing => {}
            other => {
                batch.push(Incoming::Status(format!("the agent is {}; open a session first", other.label())));
                return None;
            }
        }
        let cwd = if directory.is_empty() { self.directory.clone() } else { std::path::PathBuf::from(directory) };
        match self.client.new_session(cwd, self.mcp.clone()) {
            Ok(meta) => {
                if let Some(modes) = &meta.modes {
                    self.view.set_modes(modes);
                }
                if let Some(options) = &meta.config_options {
                    self.view.set_config_options(options);
                }
                let acp = meta.session_id.0.to_string();
                self.bind(app, &acp);
                self.translator().bind(&acp, app);
                let effects = {
                    let mut state = self.state();
                    machine::step(&mut state, Event::SessionOpened { session: app.to_owned() })
                };
                for effect in effects {
                    if let machine::Effect::Announce { note } = effect {
                        batch.push(Incoming::Status(note));
                    }
                }
                Some(meta.session_id)
            }
            Err(error) => {
                batch.push(Incoming::Failed(WireError::new("POST", "/api/session", WireKind::Other(error.to_string()))));
                None
            }
        }
    }

    /// Switches the session's model to `model` before a prompt runs, when the agent lists it.
    ///
    /// The catalog is the only place the agent's opaque value is known, so a model the agent does
    /// not list is left alone (and said so) rather than guessed at.
    fn switch_model(&self, session: &SessionId, model: &opencode_kit::model::ModelRef, batch: &mut Vec<Incoming>) {
        let Some((config, value)) = self.view.model_value(model) else {
            batch.push(Incoming::Status(format!(
                "{} is not in the agent's model list; keeping the session's model",
                model.display()
            )));
            return;
        };
        let value = SessionConfigOptionValue::value_id(SessionConfigValueId::new(value));
        if let Err(error) = self.client.set_config_option(session.clone(), config, value) {
            batch.push(Incoming::Status(error.to_string()));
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
