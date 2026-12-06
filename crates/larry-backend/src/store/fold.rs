//! Folding a session's event lines into the message page OpenCode's parser reads.
//!
//! The store keeps events, not messages ("store events, fold on read", `BACKEND_SEAM.md` §4
//! "WP-C"). [`messages`] replays the same `Incoming::Event`s the timeline applied through the same
//! rules as `Transcript::apply_from` (`crates/opencode-kit/src/model/transcript.rs`), and writes
//! the result straight out as the object shape `model::parse_messages` reads
//! (`crates/opencode-kit/src/model/parse.rs`): `type`, `id`, `text`/`content[]`, `time`, `model`,
//! `tokens`, `cost`, `error`, `snapshot`, tool `state`, and a shell message's `output`. Folding
//! through `Transcript` itself and re-serialising is not possible — `Message`, `Assistant` and
//! `Part` carry no `Serialize` — so the page is built here, field names read off the parser rather
//! than guessed.
//!
//! What is deliberately *not* folded: notices (a switched model, a restart). They are transient
//! rows about the live run, not transcript content, and `notice::parse` derives them from a message
//! `type` this store never writes.

use serde_json::{Value, json};

use super::index::Order;
use super::jsonl::{Line, s};

/// Every message a session's events make, oldest first, in the page shape.
pub fn messages(lines: &[Line]) -> Vec<Value> {
    let mut fold = Fold::default();
    for line in lines {
        if let Line::Event { ty, data, at } = line {
            fold.apply(ty, data, *at);
        }
    }
    fold.out
}

/// A page of messages as `/api/session/{id}/message` answers it (`{ "data": [Message…] }`), in the
/// order the server sorts by (`time.created`, then id — `parse.rs:188`) and cut to `limit` around
/// `cursor`, a message id the page ends before (newest first) or starts after (oldest first).
pub fn page(messages: &[Value], limit: usize, order: Order, cursor: Option<&str>) -> Value {
    json!({ "data": page_messages(messages, limit, order, cursor) })
}

/// [`page`] itself: the messages of one page, newest or oldest first, with no envelope.
pub fn page_messages(messages: &[Value], limit: usize, order: Order, cursor: Option<&str>) -> Vec<Value> {
    let mut sorted: Vec<&Value> = messages.iter().collect();
    sorted.sort_by(|a, b| {
        let (a, b) = ((stamp(a), a["id"].as_str().unwrap_or_default()), (stamp(b), b["id"].as_str().unwrap_or_default()));
        a.cmp(&b)
    });
    // Where the cursor message sits; `None` when there is no cursor or it is not in the page.
    let found = match cursor.filter(|cursor| !cursor.is_empty()) {
        Some(cursor) => sorted.iter().position(|message| message["id"].as_str() == Some(cursor)),
        None => None,
    };
    match order {
        Order::Desc => {
            let end = found.unwrap_or(sorted.len());
            let window = &sorted[..end];
            let take = limit.min(window.len());
            window[window.len() - take..].iter().rev().map(|m| (*m).clone()).collect()
        }
        Order::Asc => {
            let start = found.map_or(0, |found| found + 1);
            let window = sorted.get(start..).unwrap_or_default();
            let take = limit.min(window.len());
            window[..take].iter().map(|m| (*m).clone()).collect()
        }
    }
}

/// The message one folded id names, if the session has it.
pub fn message(messages: &[Value], id: &str) -> Option<Value> {
    messages.iter().find(|m| m["id"].as_str() == Some(id)).cloned()
}

/// A message's creation time, 0 when it carries none.
fn stamp(message: &Value) -> i64 {
    message["time"]["created"].as_i64().unwrap_or(0)
}

/// The fold's working state: the messages so far, where each step sits, and the running compaction.
#[derive(Default)]
struct Fold {
    /// Messages in the order events made them, which is the order they happened in.
    out: Vec<Value>,
    /// Where each assistant step sits in `out`, by `assistantMessageID`.
    steps: std::collections::HashMap<String, usize>,
    /// The compaction still running, if any.
    compaction: Option<usize>,
}

impl Fold {
    /// Applies one event, as `Transcript::apply_from` would.
    fn apply(&mut self, ty: &str, d: &Value, at: i64) {
        match ty {
            "session.prompted" | "session.user.message" => self.user(d, at),
            "session.shell.started" => self.shell_started(d, at),
            "session.shell.ended" => self.shell_ended(d, at),
            "session.step.started" => self.step_started(d, at),
            "session.step.first-token" => self.step_time(d, "firstToken", at),
            "session.step.streamed" => self.step_time(d, "streamed", at),
            "session.retry.scheduled" => self.retry(d),
            "session.step.ended" | "session.step.failed" => self.step_ended(ty, d, at),
            "session.text.started" | "session.reasoning.started" => self.part_started(ty, d, at),
            "session.text.delta" | "session.reasoning.delta" => self.part_delta(ty, d),
            "session.text.ended" | "session.reasoning.ended" => self.part_ended(ty, d, at),
            "session.tool.input.started" | "session.tool.called" => self.tool_started(ty, d, at),
            "session.tool.progress" => self.tool_metadata(d),
            "session.tool.success" | "session.tool.failed" => self.tool_ended(ty, d),
            "session.compaction.started" => self.compaction_started(d, at),
            "session.compaction.delta" => self.compaction_delta(d),
            "session.compaction.ended" | "session.compaction.failed" => self.compaction_ended(ty, d, at),
            "session.revert.committed" => self.revert(d),
            // Execution ends say nothing about a message: the idle row they settle is a notice.
            _ => {}
        }
    }

    /// The step `assistantMessageID` names, with its place in `out`.
    fn assistant(&mut self, d: &Value) -> Option<(usize, &mut Value)> {
        let id = s(&d["assistantMessageID"]);
        let index = *self.steps.get(&id)?;
        Some((index, self.out.get_mut(index)?))
    }

    fn user(&mut self, d: &Value, at: i64) {
        let id = s(&d["messageID"]);
        if id.is_empty() || self.out.iter().any(|m| m["id"].as_str() == Some(id.as_str())) {
            return;
        }
        let created = d["time"]["created"].as_i64().unwrap_or(at);
        let mut message = json!({
            "type": "user",
            "id": id,
            "text": s(&d["text"]),
            "time": { "created": created },
        });
        carry(&mut message, "metadata", &d["metadata"]);
        carry(&mut message, "files", &d["files"]);
        self.out.push(message);
    }

    fn step_started(&mut self, d: &Value, at: i64) {
        let id = s(&d["assistantMessageID"]);
        if id.is_empty() {
            return;
        }
        let started = d["started"].as_i64().unwrap_or(at);
        if let Some(index) = self.steps.get(&id).copied() {
            // A retried step starts again under its own id and keeps what it already said
            // (`packages/client/src/solid/data.ts:1152-1172`).
            let message = &mut self.out[index];
            message["time"]["created"] = started.into();
            if let Some(time) = message["time"].as_object_mut() {
                time.remove("completed");
                time.remove("firstToken");
                time.remove("streamed");
            }
            if let Some(object) = message.as_object_mut() {
                object.remove("retry");
                object.remove("error");
            }
            step_identity(message, d);
            return;
        }
        let mut message = json!({
            "type": "assistant",
            "id": id,
            "content": [],
            "time": { "created": started },
        });
        step_identity(&mut message, d);
        self.steps.insert(id, self.out.len());
        self.out.push(message);
    }

    fn step_time(&mut self, d: &Value, key: &str, at: i64) {
        if let Some((_, message)) = self.assistant(d) {
            message["time"][key] = at.into();
        }
    }

    fn retry(&mut self, d: &Value) {
        if !d["attempt"].is_number() {
            return;
        }
        let retry = json!({
            "attempt": d["attempt"],
            "at": d["at"],
            "error": { "message": s(&d["error"]["message"]) },
        });
        if let Some((_, message)) = self.assistant(d) {
            message["retry"] = retry;
        }
    }

    fn step_ended(&mut self, ty: &str, d: &Value, at: i64) {
        let Some((_, message)) = self.assistant(d) else { return };
        message["time"]["completed"] = at.into();
        if let Some(cost) = d["cost"].as_f64() {
            message["cost"] = cost.into();
        }
        if d["tokens"].is_object() {
            message["tokens"] = d["tokens"].clone();
        }
        if d["files"].is_array() {
            message["snapshot"] = json!({ "files": d["files"].clone() });
        }
        if ty == "session.step.failed" {
            message["error"] = match &d["error"] {
                error @ Value::Object(_) => error.clone(),
                error => json!({ "message": error.as_str().unwrap_or("The step failed") }),
            };
        }
    }

    fn part_started(&mut self, ty: &str, d: &Value, at: i64) {
        let text = ty == "session.text.started";
        let ordinal = ordinal(d);
        let phase = d["native"]["phase"].clone();
        let Some((_, message)) = self.assistant(d) else { return };
        let slot = slot(&message["content"], text, ordinal);
        let Some(content) = message["content"].as_array_mut() else { return };
        let mut part = new_part(text, at);
        if text && !phase.is_null() {
            part["native"] = json!({ "phase": phase });
        }
        match slot {
            Some(index) if index < content.len() => content[index] = part,
            _ => content.push(part),
        }
    }

    fn part_delta(&mut self, ty: &str, d: &Value) {
        let text = ty == "session.text.delta";
        let delta = d["delta"].as_str().unwrap_or_default();
        let ordinal = ordinal(d);
        let Some((_, message)) = self.assistant(d) else { return };
        // Without its `started` the part is the last of its kind, as the live reducer takes it.
        let slot = slot(&message["content"], text, ordinal).or_else(|| slot(&message["content"], text, None));
        let Some(content) = message["content"].as_array_mut() else { return };
        let index = match slot {
            Some(index) => index,
            None => {
                content.push(new_part(text, 0));
                content.len() - 1
            }
        };
        if let Some(part) = content.get_mut(index) {
            let said = part["text"].as_str().unwrap_or_default().to_owned();
            part["text"] = (said + delta).into();
        }
    }

    fn part_ended(&mut self, ty: &str, d: &Value, at: i64) {
        let text = ty == "session.text.ended";
        let full = d["text"].as_str().map(str::to_owned);
        let ordinal = ordinal(d);
        let phase = d["native"]["phase"].clone();
        let Some((_, message)) = self.assistant(d) else { return };
        let slot = slot(&message["content"], text, ordinal).or_else(|| slot(&message["content"], text, None));
        let Some(content) = message["content"].as_array_mut() else { return };
        match slot {
            Some(index) => {
                if let Some(part) = content.get_mut(index) {
                    if let Some(full) = full {
                        part["text"] = full.into();
                    }
                    if text {
                        if !phase.is_null() {
                            part["native"] = json!({ "phase": phase });
                        }
                    } else {
                        part["time"]["completed"] = at.into();
                    }
                }
            }
            None => {
                let Some(full) = full else { return };
                let mut part = new_part(text, at);
                part["text"] = full.into();
                if !text {
                    part["time"]["completed"] = at.into();
                } else if !phase.is_null() {
                    part["native"] = json!({ "phase": phase });
                }
                content.push(part);
            }
        }
    }

    fn tool_started(&mut self, ty: &str, d: &Value, at: i64) {
        let called = ty == "session.tool.called";
        let id = s(&d["id"]);
        if id.is_empty() {
            return;
        }
        let name = s(&d["name"]);
        let input = d["input"].clone();
        let metadata = d["metadata"].clone();
        let Some((_, message)) = self.assistant(d) else { return };
        let Some(content) = message["content"].as_array_mut() else { return };
        let found = content.iter().position(|part| part["type"] == "tool" && part["id"].as_str() == Some(id.as_str()));
        match found {
            Some(index) => {
                if !called {
                    return;
                }
                let part = &mut content[index];
                part["state"]["status"] = "running".into();
                part["state"]["input"] = input;
                if part["name"].as_str().is_none_or(str::is_empty) {
                    part["name"] = name.into();
                }
                if !metadata.is_null() {
                    part["state"]["metadata"] = metadata;
                }
                part["time"]["ran"] = at.into();
            }
            None => {
                let mut state = json!({
                    "status": if called { "running" } else { "pending" },
                    "input": input,
                });
                if !metadata.is_null() {
                    state["metadata"] = metadata;
                }
                let time = if called { json!({ "ran": at }) } else { json!({ "created": at }) };
                content.push(json!({ "type": "tool", "id": id, "name": name, "state": state, "time": time }));
            }
        }
    }

    /// `session.tool.progress`: the agent's newer metadata, which only a running call takes
    /// (a late report never rewrites a finished one, `transcript.rs:600-620`).
    fn tool_metadata(&mut self, d: &Value) {
        let id = s(&d["id"]);
        if id.is_empty() || !d["metadata"].is_object() {
            return;
        }
        let Some((_, message)) = self.assistant(d) else { return };
        let Some(content) = message["content"].as_array_mut() else { return };
        for part in content.iter_mut() {
            if part["type"] == "tool" && part["id"].as_str() == Some(id.as_str()) && part["state"]["status"] == "running" {
                part["state"]["metadata"] = d["metadata"].clone();
                return;
            }
        }
    }

    fn tool_ended(&mut self, ty: &str, d: &Value) {
        let id = s(&d["id"]);
        let failed = ty == "session.tool.failed";
        let Some((_, message)) = self.assistant(d) else { return };
        let Some(content) = message["content"].as_array_mut() else { return };
        for part in content.iter_mut() {
            if part["type"] != "tool" || part["id"].as_str() != Some(id.as_str()) {
                continue;
            }
            part["state"]["status"] = if failed { "error" } else { "completed" }.into();
            if d["metadata"].is_object() {
                part["state"]["metadata"] = d["metadata"].clone();
            }
            if failed && !d["error"].is_null() {
                part["state"]["error"] = d["error"].clone();
            }
            if !d["content"].is_null() {
                part["state"]["content"] = d["content"].clone();
            }
            return;
        }
    }

    fn shell_started(&mut self, d: &Value, at: i64) {
        let id = shell_id(d, at);
        if self.out.iter().any(|m| m["id"].as_str() == Some(id.as_str())) {
            return;
        }
        let shell = &d["shell"];
        let mut output = Value::Null;
        if !d["output"].is_null() {
            output = d["output"].clone();
        }
        self.out.push(json!({
            "type": "shell",
            "id": id,
            "shellID": shell["id"],
            "command": s(&shell["command"]),
            "status": shell["status"].as_str().unwrap_or("running"),
            "exit": shell["exit"],
            "output": output,
            "time": { "created": at },
        }));
    }

    fn shell_ended(&mut self, d: &Value, at: i64) {
        let shell_id = s(&d["shell"]["id"]);
        if shell_id.is_empty() {
            return;
        }
        let Some(message) = self
            .out
            .iter_mut()
            .rev()
            .find(|m| m["type"] == "shell" && m["shellID"].as_str() == Some(shell_id.as_str()))
        else {
            return;
        };
        message["status"] = d["shell"]["status"].as_str().unwrap_or("exited").into();
        message["exit"] = d["shell"]["exit"].clone();
        if !d["output"].is_null() {
            message["output"] = d["output"].clone();
        }
        message["time"]["completed"] = at.into();
    }

    fn compaction_started(&mut self, d: &Value, at: i64) {
        let id = match s(&d["inputID"]) {
            named if !named.is_empty() => named,
            _ => match d["eventID"].as_str() {
                Some(event) => format!("msg_{}", event.strip_prefix("evt_").unwrap_or(event)),
                None => format!("msg_compaction_{at}"),
            },
        };
        self.compaction = Some(self.out.len());
        self.out.push(json!({
            "type": "compaction",
            "id": id,
            "status": "running",
            "reason": d["reason"],
            "summary": "",
            "time": { "created": at },
        }));
    }

    fn compaction_delta(&mut self, d: &Value) {
        let Some(index) = self.compaction else { return };
        let Some(message) = self.out.get_mut(index) else { return };
        let said = message["summary"].as_str().unwrap_or_default().to_owned();
        message["summary"] = (said + d["text"].as_str().unwrap_or_default()).into();
    }

    fn compaction_ended(&mut self, ty: &str, d: &Value, at: i64) {
        let failed = ty == "session.compaction.failed";
        let index = match self.compaction {
            Some(index) => index,
            None => {
                // An end with no start in the file: keep the outcome anyway.
                self.out.push(json!({ "type": "compaction", "id": format!("msg_compaction_{at}"), "time": { "created": at } }));
                let index = self.out.len() - 1;
                self.compaction = Some(index);
                index
            }
        };
        self.compaction = None;
        let Some(message) = self.out.get_mut(index) else { return };
        message["status"] = if failed { "failed" } else { "completed" }.into();
        message["reason"] = d["reason"].clone();
        if d["tokens"].is_object() {
            message["tokens"] = d["tokens"].clone();
        }
        if failed {
            message["error"] = json!({ "type": s(&d["error"]["type"]), "message": s(&d["error"]["message"]) });
        } else {
            message["summary"] = s(&d["text"]).into();
            if !d["native"]["messages"].is_null() {
                message["native"] = json!({ "messages": d["native"]["messages"].clone() });
            }
        }
    }

    /// A committed revert hides every message from `to` on, as the live transcript truncates them.
    fn revert(&mut self, d: &Value) {
        let Some(to) = d["to"].as_str().filter(|to| !to.is_empty()) else { return };
        let Some(at) = self.out.iter().position(|m| m["id"].as_str().is_some_and(|id| id >= to)) else { return };
        self.out.truncate(at);
        self.steps.retain(|_, index| *index < at);
        self.compaction = None;
    }
}

/// The model and agent a step started with, which a retry may change.
fn step_identity(message: &mut Value, d: &Value) {
    if let Some(model) = model_of(&d["model"]) {
        message["model"] = model;
    }
    if let Some(agent) = d["agent"].as_str().filter(|agent| !agent.is_empty()) {
        message["agent"] = agent.into();
    }
}

/// Where a step's text or reasoning part with `ordinal` sits in its mixed `content`. The server
/// counts each kind on its own; without an ordinal it is the last part of that kind
/// (`transcript.rs:641-651`).
fn slot(content: &Value, text: bool, ordinal: Option<usize>) -> Option<usize> {
    let want = if text { "text" } else { "reasoning" };
    let parts = content.as_array()?;
    match ordinal {
        Some(ordinal) => parts.iter().enumerate().filter(|(_, part)| part["type"] == want).nth(ordinal).map(|(at, _)| at),
        None => parts.iter().rposition(|part| part["type"] == want),
    }
}

/// A fresh text or reasoning part.
fn new_part(text: bool, at: i64) -> Value {
    if text {
        json!({ "type": "text", "text": "" })
    } else {
        json!({ "type": "reasoning", "text": "", "time": { "created": at } })
    }
}

/// The event's per-kind part ordinal, when it sends one.
fn ordinal(d: &Value) -> Option<usize> {
    d["ordinal"].as_u64().map(|ordinal| ordinal as usize)
}

/// A model reference as the parser reads it (`ModelRef::parse`), when the event names one.
fn model_of(v: &Value) -> Option<Value> {
    let model = json!({ "id": s(&v["id"]), "providerID": s(&v["providerID"]), "variant": s(&v["variant"]) });
    if model["id"] == "" && model["providerID"] == "" {
        return None;
    }
    Some(model)
}

/// Copies `from` onto `into[key]` when there is something to copy.
fn carry(into: &mut Value, key: &str, from: &Value) {
    if !from.is_null() {
        into[key] = from.clone();
    }
}

/// The id the server gives the message a composer shell command created
/// (`transcript.rs:253-265`): the event's id with `msg_` for `evt_`, else the shell's own.
fn shell_id(d: &Value, at: i64) -> String {
    if let Some(event) = d["eventID"].as_str() {
        return format!("msg_{}", event.strip_prefix("evt_").unwrap_or(event));
    }
    let shell = s(&d["shell"]["id"]);
    if shell.is_empty() { format!("msg_shell_{at}") } else { format!("msg_shell_{shell}") }
}
