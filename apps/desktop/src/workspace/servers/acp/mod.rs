//! Larry's backend: one ACP agent per subject, as the app's own server and as listed servers
//! (`docs/larry/BACKEND_SEAM.md` §3.2, `docs/larry/INTEGRATION.md` "Seam and backend").
//!
//! A subject is one library folder (`<library root>/<slug>`, `docs/larry/PLAN.md` §3); it is the
//! `cwd` of the agent's `session/new`, so it is the natural identity of an agent connection. The
//! first subject is the window's own server (`"sidecar"`), and every other one joins the registry
//! as a listed server, with its own [`ServerKey`] (the backend's own `acp:<provider>:<slug>`).
//!
//! Three things the provider decides, from one small file (`<config>/larry-agents.json`):
//!
//! - **the command**: `opencode acp`, `vibe-acp`, `gemini --acp`, … Larry is an ACP *client*, and
//!   OpenCode is one provider among several (`PLAN.md` §1). A provider whose binary is missing is
//!   not offered; `opencode` is the default when it is on `PATH`.
//! - **the MCP transport**: agents that take MCP over HTTP get the app's loopback server
//!   (`LarryMcp::acp_server_descriptor`), and stdio-only ones — Mistral Vibe is (§7) — get the
//!   `--larry-mcp-stdio` child (`LarryMcp::acp_stdio_descriptor`), which this binary serves
//!   itself ([`serve_mcp_stdio_if_asked`]).
//! - **the store**: each subject's own `<subject>/sessions/*.jsonl`, which is also what
//!   `/api/session` is answered from (`larry_backend::store`).
//!
//! A mode is Larry's, never the provider's: [`preamble`] composes the text the first prompt of a
//! session carries (`larry_pedagogy::session_preamble`), and nothing here calls `session/set_mode`.

mod registry;

pub use registry::{agent_of, agents, bind_session, listed, mcp, own, refresh, server_of, set_agent, set_materials, warm};

use std::path::{Path, PathBuf};

use larry_mcp::{LarryMcp, SessionScope, env};
use larry_pedagogy::{ActiveObjective, Mode, SessionContext};
use serde_json::Value;

/// One subject: a library folder with a `subject.json`, which is one agent connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub slug: String,
    pub title: String,
    pub dir: PathBuf,
}

/// The preamble a session in `directory` sends with its first prompt: the doctrine, the mode and
/// the session's context, never a provider mode (`SOCRATIC.md`, `PLAN.md` §1).
pub fn preamble(mode: &str, directory: &str) -> Option<String> {
    let mode = Mode::from_id(mode).unwrap_or(Mode::Learn);
    let root = library_root()?;
    let subject = subjects(&root).into_iter().find(|subject| same_dir(&subject.dir, directory))?;
    let objective = objective(&subject);
    let context = SessionContext {
        subject_title: subject.title.clone(),
        subject_slug: subject.slug.clone(),
        subject_dir: subject.dir.display().to_string(),
        library_root: root.display().to_string(),
        objective_title: objective.title.clone(),
        objective_slug: objective.slug.clone(),
        target_level: objective.target_level,
        course_folder: course_folder(&subject),
        sources: sources(&subject),
    };
    Some(larry_pedagogy::session_preamble(mode, &context))
}

/// Like [`framed`], and also injects a concise mode-transition instruction into `Write::Send` when
/// the learner explicitly switches Larry's mode picker mid-session (e.g. Learn -> Review or Ask).
pub fn framed_for(app: &mut crate::App, write: opencode_kit::client::Write) -> opencode_kit::client::Write {
    use opencode_kit::client::Write;
    match write {
        Write::Gated { gate, write } => Write::Gated { gate, write: Box::new(framed_for(app, *write)) },
        Write::Tracked { ticket, write } => Write::Tracked { ticket, write: Box::new(framed_for(app, *write)) },
        Write::Send { session, mut prompt } => {
            if let Some(requested) = prompt.agent.as_deref()
                && let Some(next_mode) = Mode::from_id(requested)
            {
                let prev = app
                    .session(&session)
                    .map(|info| mode_agent(&info.agent))
                    .unwrap_or_else(|| Mode::Learn.id().to_owned());
                if prev != next_mode.id() {
                    if prompt.display_text.is_none() {
                        prompt.display_text = Some(prompt.text.clone());
                    }
                    let transition = format!(
                        "[Larry mode switched from {} to {}: {}]\n\n{}\n\n{}",
                        Mode::from_id(&prev).map_or(prev.as_str(), |m| m.label()),
                        next_mode.label(),
                        next_mode.description(),
                        next_mode.body().trim(),
                        prompt.text
                    );
                    prompt.text = transition;
                    if let Some(info) = app.sessions.iter_mut().find(|s| s.id == session) {
                        info.agent = next_mode.id().to_owned();
                    }
                }
            }
            Write::Send { session, prompt }
        }
        other => framed(other),
    }
}

/// `write` with Larry's session preamble in front of a new session's first prompt: a mode is the
/// instruction the first prompt carries, never a provider `set_mode` (`docs/larry/PLAN.md` §1,
/// `BACKEND_SEAM.md` §7). The picker's row for a Larry mode *is* the mode's id, so the agent a
/// prompt names is the mode its preamble is composed from.
pub fn framed(write: opencode_kit::client::Write) -> opencode_kit::client::Write {
    use opencode_kit::client::Write;
    match write {
        Write::Gated { gate, write } => Write::Gated { gate, write: Box::new(framed(*write)) },
        Write::Tracked { ticket, write } => Write::Tracked { ticket, write: Box::new(framed(*write)) },
        Write::Start { directory, mut prompt } => {
            if prompt.display_text.is_none() {
                prompt.display_text = Some(prompt.text.clone());
            }
            let text = framed_text(&directory, prompt.agent.as_deref(), &prompt.text);
            prompt.text = text;
            Write::Start { directory, prompt }
        }
        Write::StartAs { session, directory, mut prompt } => {
            if prompt.display_text.is_none() {
                prompt.display_text = Some(prompt.text.clone());
            }
            let text = framed_text(&directory, prompt.agent.as_deref(), &prompt.text);
            prompt.text = text;
            Write::StartAs { session, directory, prompt }
        }
        Write::Create { directory, text } => {
            let text = framed_text(&directory, None, &text);
            Write::Create { directory, text }
        }
        other => other,
    }
}

/// `text` under the preamble of `mode` in `directory`; a run without a library sends it as it is.
fn framed_text(directory: &str, mode: Option<&str>, text: &str) -> String {
    match preamble(mode.unwrap_or("learn"), directory) {
        Some(preamble) => {
            eprintln!("larry: the first prompt carries the {} preamble ({} bytes) in {directory}", mode.unwrap_or("learn"), preamble.len());
            format!("{preamble}\n\n{text}")
        }
        None => text.to_owned(),
    }
}

/// `--larry-mcp-stdio`: this process is the `larry` MCP server a stdio-only agent was given, and
/// nothing else — no window, no GPU (`serve_stdio` blocks until the agent closes the stream).
///
/// True when that is what this launch asked for. `main` calls it before anything starts, as the
/// descriptor's command line can only reach the app this way.
pub fn serve_mcp_stdio_if_asked() -> bool {
    if !std::env::args().any(|arg| arg == "--larry-mcp-stdio") {
        return false;
    }
    let tag = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let Some(subject) = tag(env::SUBJECT_DIR) else {
        eprintln!("larry: --larry-mcp-stdio needs {SUBJECT}", SUBJECT = env::SUBJECT_DIR);
        std::process::exit(2);
    };
    let subject = PathBuf::from(subject);
    let root = tag(env::LIBRARY_ROOT).map(PathBuf::from).or_else(library_root).unwrap_or_else(|| subject.clone());
    let mut scope = SessionScope::new(subject, tag(env::SESSION).map(|value| value.to_string_lossy().into_owned()).unwrap_or_default());
    if let Some(objective) = tag(env::OBJECTIVE) {
        scope = scope.with_objective(objective.to_string_lossy().into_owned());
    }
    let mut config = larry_mcp::Config::new(root, scope);
    config.token = tag(env::SESSION_TOKEN).map(|value| value.to_string_lossy().into_owned());
    let bridge = tag(env::BRIDGE).map(|value| value.to_string_lossy().into_owned());
    let served = match LarryMcp::stdio(config, bridge) {
        Ok(mcp) => mcp.serve_stdio(),
        Err(error) => Err(error),
    };
    match served {
        Ok(()) => std::process::exit(0),
        Err(error) => {
            eprintln!("larry: the stdio MCP server stopped: {error}");
            std::process::exit(1);
        }
    }
}

/// The library root: a user data folder, as every other folder this app writes is
/// (`crate::dirs`), moved whole by `RUNE_DIRS_ROOT` and overridable by `LARRY_LIBRARY_ROOT`.
pub fn library_root() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("LARRY_LIBRARY_ROOT").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(root));
    }
    crate::dirs::data().map(|data| data.join("library"))
}

/// This run may start agents at all: a fixture, a story or a demo draws from its own data, and
/// starting `opencode acp` there would be a process nobody asked for.
pub(super) fn live() -> bool {
    crate::arg("--fixture").is_none()
        && crate::arg("--playground").is_none()
        && !crate::stories::demo::requested()
        && (crate::flag("--live") || !crate::headless())
}

/// `agent` as Larry offers it: one of the seven modes (its canonical id), else `learn`. A
/// provider's own agent — `build`, `plan`, a pick saved by the opencode path, or a fixture's — is
/// never a mode: the picker's rows, the chip and the prompt all name a mode
/// (`docs/larry/PLAN.md` §1, `BACKEND_SEAM.md` §7).
pub fn mode_agent(agent: &str) -> String {
    Mode::from_id(agent).unwrap_or(Mode::Learn).id().to_owned()
}

/// [`bind_session`] for a write the window is about to send: a new session names it in the write,
/// and a prompt on an open one names it alone (its directory comes from the session's row).
pub fn note_session(app: &crate::App, write: &opencode_kit::client::Write) {
    use opencode_kit::client::Write;
    match write {
        Write::Gated { write, .. } | Write::Tracked { write, .. } => note_session(app, write),
        Write::StartAs { session, directory, .. } => {
            let _ = bind_session(directory, session);
        }
        Write::Send { session, .. } | Write::Prompt { session, .. } => {
            let directory = app.session(session).map(|info| info.directory.clone()).unwrap_or_default();
            let _ = bind_session(&directory, session);
        }
        _ => {}
    }
}

/// Every subject under the library root: a folder with a `subject.json`, by slug, then the
/// `library.json` order when the root names one.
pub(super) fn subjects(root: &Path) -> Vec<Subject> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else { return out };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(text) = std::fs::read_to_string(dir.join("subject.json")) else { continue };
        let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
        let slug = value["slug"]
            .as_str()
            .filter(|slug| !slug.is_empty())
            .map(str::to_owned)
            .or_else(|| dir.file_name().and_then(|name| name.to_str()).map(str::to_owned))
            .unwrap_or_default();
        if slug.is_empty() {
            continue;
        }
        let title = value["title"].as_str().filter(|title| !title.is_empty()).map(str::to_owned).unwrap_or_else(|| slug.clone());
        out.push(Subject { slug, title, dir });
    }
    let order: Vec<String> = std::fs::read_to_string(root.join("library.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value["subjects"].as_array().cloned())
        .map(|rows| rows.iter().filter_map(|row| row.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    out.sort_by_key(|subject| (order.iter().position(|slug| *slug == subject.slug).unwrap_or(usize::MAX), subject.slug.clone()));
    out
}

/// The learner's course folder, `subject.json` `materials`, when they named one.
fn course_folder(subject: &Subject) -> String {
    std::fs::read_to_string(subject.dir.join("subject.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value["materials"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The files the subject's `sources/` holds, without the index's own.
fn sources(subject: &Subject) -> Vec<String> {
    let furniture = ["catalog.md", "index.md", "anchors.json", "annotations.jsonl"];
    let Ok(entries) = std::fs::read_dir(subject.dir.join("sources")) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| !name.starts_with('.') && !furniture.contains(&name.as_str()))
        .collect()
}

/// The subject's active objective, as the preamble's header names it (`PLAN.md` §3).
fn objective(subject: &Subject) -> ActiveObjective {
    let file = subject.dir.join("subject.json");
    let named = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value["active_objective"].as_str().map(str::to_owned))
        .filter(|slug| !slug.is_empty());
    let Some(slug) = named else { return ActiveObjective::default() };
    let info = std::fs::read_to_string(subject.dir.join("objectives").join(&slug).join("objective.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null);
    ActiveObjective {
        title: info["title"].as_str().filter(|title| !title.is_empty()).map(str::to_owned).unwrap_or_else(|| slug.clone()),
        slug,
        target_level: u8::try_from(info["target_level"].as_u64().unwrap_or(0)).unwrap_or(0).min(5),
    }
}

pub(super) fn same_dir(a: &Path, b: &str) -> bool {
    let b = Path::new(b.trim_end_matches('/'));
    a == b || a.canonicalize().ok().is_some_and(|a| b.canonicalize().is_ok_and(|b| a == b))
}
