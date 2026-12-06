//! A smoke run of the session store: write one session from a realistic event sequence, tear the
//! last line off as a killed app leaves it, reopen, and print the pages the backend answers.
//!
//! ```text
//! CARGO_TARGET_DIR=/home/drewclaw/larry-learn/target/larry-backend \
//!     cargo run -q -p larry-backend --example store_roundtrip
//! ```
//!
//! Not a test: it asserts nothing, it shows what a session reads back as after a crash.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use larry_backend::store::{Clock, Header, Order, Store};
use serde_json::{json, Value};

/// Where the run keeps its library: under the crate's build directory, never `/tmp`.
const SCRATCH: &str = "/home/drewclaw/larry-learn/target/larry-backend/scratch-c/library";

fn main() {
    let root = PathBuf::from(SCRATCH);
    let subject = root.join("rust-ownership");
    drop(std::fs::remove_dir_all(&subject));

    let store = Store::with_clock(&root, clock());
    let at = 1_760_000_000_000i64;
    let id = store.create(&subject, header(&subject, at));
    println!("session {id}");
    println!("file    {}\n", session_file(&subject, &id).display());

    for (ty, data) in events(&id, at) {
        let written = store.append(&id, ty, &data);
        println!("append {ty:<28} {written}");
    }

    tear_last_line(&session_file(&subject, &id));

    // A relaunch: a fresh store reads what landed, with no memory of the write.
    let reopened = Store::open(&root);
    println!("\nheaders on disk after the torn write: {}", reopened.rows(&Default::default()).len());
    println!("writer failures: {:?}", reopened.failures());

    let page = reopened.page(&id, 80, Order::Desc, None);
    println!("\nGET /api/session/{id}/message?limit=80&order=desc");
    println!("{}", pretty(&page));

    let list = reopened.list_query("parentID=null&archived=false&order=desc&limit=500");
    println!("\nGET /api/session?parentID=null&archived=false&order=desc&limit=500");
    println!("{}", pretty(&list));

    // The shape claim, checked against the parser the app actually uses.
    let parsed = opencode_kit::model::parse_messages(&page);
    println!("\nopencode_kit::model::parse_messages read {} messages:", parsed.len());
    for message in &parsed {
        match message {
            opencode_kit::model::Message::User { id, text } => println!("  user      {id}  {text:?}"),
            opencode_kit::model::Message::Assistant(a) => {
                println!("  assistant {}  parts={}  cost={}  tokens={}  completed={:?}", a.id, a.parts.len(), a.cost, a.tokens.is_some(), a.completed)
            }
            opencode_kit::model::Message::Note { id, .. } => println!("  note      {id}"),
            opencode_kit::model::Message::Compaction(c) => println!("  compaction {}", c.id),
            opencode_kit::model::Message::Notice(n) => println!("  notice    {}", n.id),
        }
    }
    let info = opencode_kit::model::parse_session(&list["data"][0]);
    println!(
        "opencode_kit::model::parse_session read id={} title={:?} directory={:?} model={} created={} updated={} idle={:?} archived={:?}",
        info.id, info.title, info.directory, info.model.key(), info.created, info.updated, info.idle, info.archived
    );

    println!("\nreplay preamble (for an agent without session/load)");
    println!("{}", reopened.replay_preamble(&id));
}

fn header(subject: &Path, at: i64) -> Header {
    Header {
        session_id: String::new(),
        cwd: subject.to_string_lossy().into_owned(),
        agent: "build".to_owned(),
        model: "claude-sonnet-4-5".to_owned(),
        provider: "opencode".to_owned(),
        created: at,
        title: "Ownership: moves".to_owned(),
        acp_session_id: Some("sess_9f2c41d7acp".to_owned()),
        parent: None,
        subject: Some("rust-ownership".to_owned()),
        mode: Some("learn".to_owned()),
    }
}

/// One turn as the translator emits it (`BACKEND_SEAM.md` §3.4): a prompt, a step, streamed text,
/// a tool call, and the run ending.
fn events(id: &str, at: i64) -> Vec<(&'static str, Value)> {
    let step = json!({ "sessionID": id, "assistantMessageID": "msg_a1" });
    let mut step_started = step.clone();
    step_started["started"] = (at + 400).into();
    step_started["model"] = json!({ "id": "claude-sonnet-4-5", "providerID": "opencode" });
    step_started["agent"] = "build".into();
    let mut text_started = step.clone();
    text_started["ordinal"] = 0.into();
    let mut delta1 = text_started.clone();
    delta1["delta"] = "A `String` owns a heap buffer, so moving it".into();
    let mut delta2 = text_started.clone();
    delta2["delta"] = " transfers the buffer; a `u32` is plain bytes, so a copy costs nothing.".into();
    let mut text_ended = text_started.clone();
    text_ended["text"] = "A `String` owns a heap buffer, so moving it transfers the buffer; a `u32` is plain bytes, so a copy costs nothing.".into();
    let mut called = step.clone();
    called["id"] = "call_1".into();
    called["name"] = "bash".into();
    called["input"] = json!({ "command": "cargo run --example moves" });
    let mut success = step.clone();
    success["id"] = "call_1".into();
    success["content"] = json!([{ "type": "text", "text": "moved: hello\ncopied: 7" }]);
    let mut ended = step.clone();
    ended["tokens"] = json!({ "input": 1284, "output": 96, "cache": { "read": 0, "write": 0 }, "reasoning": 0 });
    ended["cost"] = 0.0031.into();
    ended["files"] = json!(["examples/moves.rs"]);
    vec![
        ("session.prompted", json!({ "sessionID": id, "messageID": "msg_u1", "text": "Why does `let b = a` move a String but not a u32?", "time": { "created": at + 120 } })),
        ("session.step.started", step_started),
        ("session.text.started", text_started),
        ("session.text.delta", delta1),
        ("session.text.delta", delta2),
        ("session.text.ended", text_ended),
        ("session.tool.called", called),
        ("session.tool.success", success),
        ("session.step.ended", ended),
        ("session.execution.succeeded", json!({ "sessionID": id })),
    ]
}

/// Leaves the file as a kill mid-write does: every line whole except the last, torn.
fn tear_last_line(path: &Path) {
    let Ok(text) = std::fs::read_to_string(path) else { return };
    let mut lines: Vec<&str> = text.lines().collect();
    let Some(last) = lines.pop() else { return };
    let torn = format!("{}\n{}\n{}", lines.join("\n"), &last[..last.len() / 2], "");
    if std::fs::write(path, torn).is_err() {
        return;
    }
    println!("\ntore the last line in half: {} whole lines, then {:?}", lines.len(), &last[..last.len() / 2]);
}

fn session_file(subject: &Path, id: &str) -> PathBuf {
    subject.join("sessions").join(format!("{id}.jsonl"))
}

fn clock() -> Clock {
    let ticks = AtomicI64::new(0);
    Arc::new(move || 1_760_000_000_000 + ticks.fetch_add(250, Ordering::Relaxed))
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}
