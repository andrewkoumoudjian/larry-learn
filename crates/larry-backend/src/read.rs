//! The `read` router: what the ACP backend answers for `GET /api/...` (`docs/larry/BACKEND_SEAM.md`
//! §3.3).
//!
//! Two halves. [`SessionStore`] is the session index and transcript the app pages through; WP-C
//! implements it in `store/`, and the trait is defined here first so the pump thread
//! ([`crate::agent`]) and this router agree on it. [`Reader`] is the path match: session paths ask
//! the store, the pickers ask [`View`] (what the agent said about its own modes, models, commands
//! and identity), pending permissions ask [`Pending`], and anything else — `/api/vcs`,
//! `/api/pty`, `/api/worktree`, every byte read — answers [`WireKind::Unsupported`], the typed
//! "this backend does not answer that path" the hidden surfaces (§5) expect.

use std::sync::{Arc, Mutex, PoisonError, MutexGuard};

use larry_acp::schema::{
    AvailableCommand, SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOptions, SessionModeState,
};
use opencode_kit::wire_error::{WireError, WireKind};
use serde_json::{Value, json};

use crate::pending::Pending;

/// The session index and transcript this backend answers `/api/session` reads from: the store
/// events, fold on read (WP-C, `store/`).
///
/// Every row is OpenCode's own shape, because the app parses it with
/// `opencode_kit::model::parse_session` / `parse_messages`: a session is
/// `{ id, title, parentID?, location: { directory }, time: { created, updated, idle?, archived? },
/// model?, agent?, cost? }`, and a message is `{ id, type: "user" | "assistant" | …, time,
/// content: [parts] }`.
///
/// `Any` is the supertrait so a reopened session can reach WP-C's on-disk store
/// (`crate::store::Store`, whose `acp_session` and `replay_preamble` a trait object cannot name)
/// by downcasting; a store without those hooks still reopens, it just has nothing to replay.
pub trait SessionStore: Send + Sync + std::any::Any {
    /// `GET /api/session`: every session of this subject, newest `time.updated` first.
    fn list(&self) -> Vec<Value>;

    /// `GET /api/session/{id}`: that session's row, or `None` when the store has never seen it.
    fn get(&self, id: &str) -> Option<Value>;

    /// `GET /api/session/{id}/message`: at most `limit` messages of session `id`, starting after
    /// the message `cursor` names, oldest first (`newest_first` when the request asks
    /// `order=desc`).
    fn messages(&self, id: &str, limit: Option<usize>, cursor: Option<&str>, newest_first: bool) -> Vec<Value>;

    /// One translated event (`("session.text.delta", { … })`), appended to `session`'s transcript
    /// so a reopened session folds back out of it (`docs/larry/BACKEND_SEAM.md` §3.5).
    fn append(&self, session: &str, ty: &str, data: &Value);
}

/// What the agent told this connection about itself, and which of Larry's sessions is running
/// right now: the answers behind `/api/agent`, `/api/model`, `/api/provider`, `/api/command`,
/// `/api/info` and `/api/session/active` (§3.3, §7).
#[derive(Debug, Default)]
pub struct View {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    /// The subject directory the agent runs in, `session/new`'s cwd.
    directory: String,
    /// The provider id (`opencode`, `vibe`, …), this connection's identity.
    provider: String,
    /// `initialize`'s `agentInfo`: the agent's name and version.
    agent: Option<(String, String)>,
    /// `SessionModeState.availableModes`, as (id, name, description).
    modes: Vec<ModeRow>,
    /// `SessionModeState.currentModeId`.
    current_mode: String,
    /// The last `configOptions` the agent sent (the full set).
    options: Vec<OptionRow>,
    /// The last `available_commands_update`.
    commands: Vec<CommandRow>,
    /// The app session whose turn runs now, if any.
    running: Option<String>,
}

#[derive(Debug, Clone)]
struct ModeRow {
    id: String,
    name: String,
    description: String,
}

#[derive(Debug, Clone)]
struct OptionRow {
    id: String,
    category: Option<SessionConfigOptionCategory>,
    current: String,
    /// Every selectable value, as (value id, name); one entry for a boolean.
    choices: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
struct CommandRow {
    name: String,
    description: String,
    hint: Option<String>,
}

/// The modes Larry's own pedagogy offers, for an agent that names none (§7: Larry's modes are
/// Larry's, sent as the preamble, never mapped onto provider modes; this list is only what the
/// picker shows when the agent says nothing).
///
/// Kept in step with `larry_pedagogy::Mode::ALL` — its ids, labels and one-line descriptions —
/// without taking the dependency, since a backend that answered only for a pedagogy-linked build
/// would be a worse backend.
const PEDAGOGICAL_MODES: [(&str, &str, &str); 7] = [
    ("learn", "Learn", "Socratic tutoring: one question at a time, telling kept rare."),
    ("review", "Review", "Spaced, unannounced re-tests; weak subskills drilled to target."),
    ("practice", "Practice", "Problems where the needed idea is not named first."),
    ("diagnose", "Diagnose", "Measure only: the short diagnostic, then the map."),
    ("assess", "Assess", "The final mixed assessment; no feedback until the end."),
    ("design_curriculum", "Design curriculum", "Draft a curriculum; nothing is active until approved."),
    ("ask", "Ask", "Plain answers, no tutoring loop."),
];

impl View {
    /// A view of `provider`'s agent in `directory`.
    pub fn new(provider: &str, directory: &str) -> View {
        let inner = Inner { provider: provider.to_owned(), directory: directory.to_owned(), ..Inner::default() };
        View { inner: Mutex::new(inner) }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `initialize`'s `agentInfo`.
    pub fn set_agent(&self, name: &str, version: &str) {
        self.lock().agent = Some((name.to_owned(), version.to_owned()));
    }

    /// `session/new`'s `modes`, when the agent offers any; `true` when that changed the answer.
    pub fn set_modes(&self, modes: &SessionModeState) -> bool {
        let rows: Vec<ModeRow> = modes
            .available_modes
            .iter()
            .map(|mode| ModeRow {
                id: mode.id.0.to_string(),
                name: mode.name.clone(),
                description: mode.description.clone().unwrap_or_default(),
            })
            .collect();
        let current = modes.current_mode_id.0.to_string();
        let mut inner = self.lock();
        let changed = inner.modes.len() != rows.len()
            || inner.current_mode != current
            || inner.modes.iter().zip(&rows).any(|(a, b)| a.id != b.id || a.name != b.name);
        inner.modes = rows;
        inner.current_mode = current;
        changed
    }

    /// `current_mode_update`.
    pub fn set_current_mode(&self, mode: &str) -> bool {
        let mut inner = self.lock();
        let changed = inner.current_mode != mode;
        inner.current_mode = mode.to_owned();
        changed
    }

    /// A `config_option_update`'s (or `session/new`'s) full option set; `true` when it changed.
    pub fn set_config_options(&self, options: &[SessionConfigOption]) -> bool {
        let rows: Vec<OptionRow> = options.iter().map(option_row).collect();
        let mut inner = self.lock();
        let changed = inner.options.len() != rows.len()
            || inner.options.iter().zip(&rows).any(|(a, b)| a.id != b.id || a.current != b.current || a.choices.len() != b.choices.len());
        inner.options = rows;
        changed
    }

    /// `available_commands_update`; `true` when the catalog changed.
    pub fn set_commands(&self, commands: &[AvailableCommand]) -> bool {
        let rows: Vec<CommandRow> = commands
            .iter()
            .map(|command| CommandRow {
                name: command.name.clone(),
                description: command.description.clone(),
                hint: command.input.as_ref().and_then(|input| match input {
                    larry_acp::schema::AvailableCommandInput::Unstructured(text) => Some(text.hint.clone()),
                    // A newer command input shape than this crate knows: no hint to show.
                    _ => None,
                }),
            })
            .collect();
        let mut inner = self.lock();
        let changed = inner.commands.len() != rows.len() || inner.commands.iter().zip(&rows).any(|(a, b)| a.name != b.name || a.description != b.description);
        inner.commands = rows;
        changed
    }

    /// The app session whose turn is running now, or `None` once it ended.
    pub fn set_running(&self, session: Option<&str>) {
        self.lock().running = session.map(str::to_owned);
    }

    /// The sessions `/api/session/active` reports: the one prompting, if any.
    pub fn running(&self) -> Vec<String> {
        self.lock().running.iter().cloned().collect()
    }

    /// The subject directory this connection's sessions are opened in.
    pub fn directory(&self) -> String {
        self.lock().directory.clone()
    }

    /// `/api/info`: the agent's name and version, and this process.
    fn info(&self) -> Value {
        let inner = self.lock();
        let (name, version) = inner.agent.clone().unwrap_or_else(|| (inner.provider.clone(), String::new()));
        json!({ "name": name, "version": version, "pid": std::process::id() })
    }

    /// `/api/agent`: the mode picker. §7: opencode offers no `modes` — its mode is a
    /// `configOptions` entry — so config options answer first, then `modes`, then Larry's own
    /// list, since the picker must never be empty.
    ///
    /// A row's `id` is what the app selects; for Larry's own modes that is `Mode::id`
    /// (`learn`, `review`, …) and it never reaches `session/set_mode` — the mode rides the first
    /// prompt as `larry_pedagogy::session_preamble`'s preamble (`write.rs` says so at the seam).
    fn agents(&self) -> Vec<Value> {
        let inner = self.lock();
        let current_model = inner.options.iter().find(|option| is_model_category(option)).map(|option| {
            let (provider, id, variant) = model_parts(&option.current, &inner.provider);
            json!({ "id": id, "providerID": provider, "variant": variant })
        });
        let model = current_model.unwrap_or(Value::Null);
        let row = |id: &str, name: &str, description: &str, model: &Value| {
            json!({ "id": id, "name": name, "description": description, "model": model })
        };
        let from_options: Vec<Value> = inner
            .options
            .iter()
            .filter(|option| is_mode_category(option))
            .flat_map(|option| option.choices.iter().map(move |(value, name)| (value.clone(), name.clone())))
            .map(|(id, name)| row(&id, &name, "", &model))
            .collect();
        if !from_options.is_empty() {
            return from_options;
        }
        if !inner.modes.is_empty() {
            return inner
                .modes
                .iter()
                .map(|mode| row(&mode.id, &mode.name, &mode.description, &model))
                .collect();
        }
        PEDAGOGICAL_MODES
            .iter()
            .map(|(id, name, description)| row(id, name, description, &model))
            .collect()
    }

    /// `/api/model`: one row per choice of the model-category options (§3.3: a model-category
    /// `select`, else `[]`).
    ///
    /// The agent's own config value is opaque, so each row splits it into `providerID`/`id`
    /// (`opencode/big-pickle` → `opencode` + `big-pickle`, which the pickers' `value_parts` reads
    /// back, `pickers/worlds.rs:236`) and keeps the value verbatim in `acpValue`, which is exactly
    /// what `session/set_config_option` must be given.
    fn models(&self) -> Vec<Value> {
        let inner = self.lock();
        let provider = inner.provider.clone();
        inner
            .options
            .iter()
            .filter(|option| is_model_category(option))
            .flat_map(|option| {
                let provider = provider.clone();
                option.choices.iter().map(move |(value, name)| {
                    let (provider_id, id, variant) = model_parts(value, &provider);
                    json!({
                        "id": id,
                        "providerID": provider_id,
                        "variant": variant,
                        "acpValue": value,
                        "name": name,
                        "enabled": true,
                        "variants": [],
                        "capabilities": { "tools": true, "input": { "text": true } },
                        "cost": { "input": 0.0 },
                    })
                })
            })
            .collect()
    }

    /// The `(config option id, opaque value)` that runs `model`, for a caller that has to send
    /// `session/set_config_option` back verbatim: the catalog row's `providerID`/`id` resolve to
    /// the value the agent gave, and nothing else can.
    pub fn model_value(&self, model: &opencode_kit::model::ModelRef) -> Option<(String, String)> {
        let inner = self.lock();
        let provider = inner.provider.clone();
        inner.options.iter().filter(|option| is_model_category(option)).find_map(|option| {
            option.choices.iter().find_map(|(value, _)| {
                let (row_provider, id, variant) = model_parts(value, &provider);
                let matches = row_provider == model.provider
                    && id == model.id
                    && (model.variant.is_empty() || variant == model.variant);
                matches.then(|| (option.id.clone(), value.clone()))
            })
        })
    }

    /// `/api/provider`: this connection's one provider.
    fn providers(&self) -> Vec<Value> {
        let inner = self.lock();
        let name = inner.agent.clone().map(|(name, _)| name).unwrap_or_else(|| inner.provider.clone());
        vec![json!({ "id": inner.provider, "name": name })]
    }

    /// `/api/command`: the latest `available_commands_update`.
    fn commands(&self) -> Vec<Value> {
        self.lock()
            .commands
            .iter()
            .map(|command| json!({ "name": command.name, "description": command.description, "input": command.hint }))
            .collect()
    }
}

fn option_row(option: &SessionConfigOption) -> OptionRow {
    let (current, choices) = match &option.kind {
        SessionConfigKind::Select(select) => {
            let choices = match &select.options {
                SessionConfigSelectOptions::Ungrouped(list) => {
                    list.iter().map(|option| (option.value.0.to_string(), option.name.clone())).collect()
                }
                SessionConfigSelectOptions::Grouped(groups) => groups
                    .iter()
                    .flat_map(|group| {
                        group
                            .options
                            .iter()
                            .map(|option| (option.value.0.to_string(), format!("{} · {}", group.name, option.name)))
                    })
                    .collect(),
                // A newer option shape than this crate knows: nothing to list.
                _ => Vec::new(),
            };
            (select.current_value.0.to_string(), choices)
        }
        SessionConfigKind::Boolean(boolean) => {
            let current = if boolean.current_value { "true" } else { "false" };
            let choices = vec![("true".to_owned(), "On".to_owned()), ("false".to_owned(), "Off".to_owned())];
            (current.to_owned(), choices)
        }
        // A newer option kind than this crate knows: listed, but with nothing to pick.
        _ => (String::new(), Vec::new()),
    };
    OptionRow { id: option.id.0.to_string(), category: option.category.clone(), current, choices }
}

fn is_model_category(option: &OptionRow) -> bool {
    matches!(
        option.category,
        Some(SessionConfigOptionCategory::Model | SessionConfigOptionCategory::ModelConfig)
    ) || option.id.eq_ignore_ascii_case("model")
}

/// An agent config value as `(provider, id, variant)`: its own `provider/id` or
/// `provider:id[:variant]` when it names one, else this connection's provider and the value whole.
/// The pickers split the same way (`pickers/worlds.rs:236`), so a row's key is `provider:id`.
fn model_parts(value: &str, provider: &str) -> (String, String, String) {
    let named = |head: &str| !head.is_empty() && !head.contains(char::is_whitespace) && head != value;
    let parts: Vec<&str> = value.split(':').filter(|part| !part.is_empty()).collect();
    if (2..=3).contains(&parts.len()) && named(parts[0]) {
        let variant = parts.get(2).map_or_else(String::new, |part| (*part).to_owned());
        return (parts[0].to_owned(), parts[1].to_owned(), variant);
    }
    if let Some((head, rest)) = value.split_once('/')
        && named(head)
        && !rest.is_empty()
    {
        return (head.to_owned(), rest.to_owned(), String::new());
    }
    (provider.to_owned(), value.to_owned(), String::new())
}

fn is_mode_category(option: &OptionRow) -> bool {
    matches!(option.category, Some(SessionConfigOptionCategory::Mode)) || option.id.eq_ignore_ascii_case("mode")
}

/// The §3.3 path router.
#[derive(Clone)]
pub struct Reader {
    store: Arc<dyn SessionStore>,
    view: Arc<View>,
    pending: Arc<Pending>,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader").field("directory", &self.view.directory()).finish_non_exhaustive()
    }
}

impl Reader {
    /// A router over the store, the agent's view and the pending requests.
    pub fn new(store: Arc<dyn SessionStore>, view: Arc<View>, pending: Arc<Pending>) -> Reader {
        Reader { store, view, pending }
    }

    /// `GET path`'s JSON, in OpenCode's shape.
    ///
    /// # Errors
    ///
    /// [`WireKind::Unsupported`] for a path this backend has no answer to: the panel behind it is
    /// hidden (§5), so the read fails quietly and typed rather than like a broken connection.
    pub fn read(&self, path: &str) -> Result<Value, WireError> {
        let (route, query) = path.split_once('?').unwrap_or((path, ""));
        let route = route.trim_end_matches('/');
        match route {
            "/api/session" => {
                let rows = self.sessions(query);
                Ok(json!({ "data": rows }))
            }
            "/api/session/active" => Ok(json!({ "data": self.view.running() })),
            "/api/agent" => Ok(json!({ "data": self.view.agents() })),
            "/api/model" => Ok(json!({ "data": self.view.models() })),
            "/api/provider" => Ok(json!({ "data": self.view.providers() })),
            "/api/command" => Ok(json!({ "data": self.view.commands() })),
            "/api/config" => Ok(json!({ "data": [] })),
            "/api/info" => Ok(json!({ "data": self.view.info() })),
            "/api/skill" => Ok(json!({ "data": [] })),
            "/api/experimental/flag" => Ok(json!({ "data": {} })),
            "/api/project" => Ok(json!([self.project()])),
            "/api/location" => Ok(json!({ "data": self.location() })),
            other => match session_path(other) {
                Some(SessionPath::Info(id)) => match self.store.get(id) {
                    Some(row) => Ok(json!({ "data": row })),
                    None => Err(not_found(path)),
                },
                Some(SessionPath::Messages(id)) => {
                    let (limit, cursor, newest_first) = message_query(query);
                    Ok(json!({ "data": self.store.messages(id, limit, cursor.as_deref(), newest_first) }))
                }
                Some(SessionPath::Permission(id)) => Ok(json!({ "data": self.pending.awaiting(id) })),
                Some(SessionPath::Form) => Ok(json!({ "data": [] })),
                None => Err(unsupported(path)),
            },
        }
    }

    /// `/api/session`'s rows, filtered the way the app asks (`parentID`, `archived`, `search`).
    ///
    /// `parentID=null` is the app's boot read for top-level sessions, and OpenCode spells "no
    /// parent" as a missing key or a JSON `null` — both match, so the sidebar is not empty.
    fn sessions(&self, query: &str) -> Vec<Value> {
        let params = params(query);
        let parent = params.get("parentID").map(String::as_str).filter(|parent| !parent.is_empty());
        let archived = match params.get("archived").map(String::as_str) {
            Some("true") => Some(true),
            Some("false") => Some(false),
            _ => None,
        };
        let search = params.get("search").map(|s| s.to_lowercase()).filter(|s| !s.is_empty());
        self.store
            .list()
            .into_iter()
            .filter(|row| match parent {
                Some("null") => row["parentID"].is_null(),
                Some(parent) => row["parentID"].as_str() == Some(parent),
                None => true,
            })
            .filter(|row| match archived {
                Some(archived) => row["time"]["archived"].is_number() == archived,
                None => true,
            })
            .filter(|row| match &search {
                Some(search) => row["title"].as_str().is_some_and(|title| title.to_lowercase().contains(search)),
                None => true,
            })
            .collect()
    }

    /// `/api/project`: one project, the subject directory the agent runs in (§3.3).
    fn project(&self) -> Value {
        let directory = self.view.directory();
        let name = directory.rsplit(['/', '\\']).next().unwrap_or(&directory).to_owned();
        json!({
            "id": project_id(),
            "name": name,
            "worktree": directory,
            "canonical": directory,
            "vcs": null,
            "sandboxes": [],
        })
    }

    /// `/api/location`: the subject directory resolved to the one project.
    fn location(&self) -> Value {
        let directory = self.view.directory();
        json!({ "directory": directory, "project": { "id": project_id(), "directory": self.view.directory(), "canonical": self.view.directory() } })
    }
}

/// The project id the one subject folder is registered under (a fixed slug: the store and the
/// project list both key on it, and a folder path may not be a valid id).
fn project_id() -> &'static str {
    "subject"
}

/// A session path's job, once the router has matched its shape.
enum SessionPath<'a> {
    /// `/api/session/{id}`.
    Info(&'a str),
    /// `/api/session/{id}/message`.
    Messages(&'a str),
    /// `/api/session/{id}/permission`.
    Permission(&'a str),
    /// `/api/session/{id}/form`.
    Form,
}

fn session_path(path: &str) -> Option<SessionPath<'_>> {
    let rest = path.strip_prefix("/api/session/")?;
    let (id, tail) = match rest.split_once('/') {
        Some((id, tail)) => (id, Some(tail)),
        None => (rest, None),
    };
    if id.is_empty() || id == "active" {
        return None;
    }
    match tail {
        None => Some(SessionPath::Info(id)),
        Some("message") | Some("message/") => Some(SessionPath::Messages(id)),
        Some("permission") => Some(SessionPath::Permission(id)),
        Some("form") => Some(SessionPath::Form),
        Some(_) => None,
    }
}

fn message_query(query: &str) -> (Option<usize>, Option<String>, bool) {
    let params = params(query);
    let limit = params.get("limit").and_then(|limit| limit.parse().ok());
    let cursor = params.get("cursor").filter(|c| !c.is_empty()).cloned();
    let newest_first = params.get("order").is_some_and(|order| order == "desc");
    (limit, cursor, newest_first)
}

/// A query string's `key=value` pairs, with `%XX` decoded and `+` read as a space.
fn params(query: &str) -> std::collections::HashMap<String, String> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((key, value)) => (decode(key), decode(value)),
            None => (decode(pair), String::new()),
        })
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => {
                out.push(b' ');
                at += 1;
            }
            b'%' if at + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).ok().and_then(|hex| u8::from_str_radix(hex, 16).ok());
                match hex {
                    Some(byte) => {
                        out.push(byte);
                        at += 3;
                    }
                    None => {
                        out.push(b'%');
                        at += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn unsupported(path: &str) -> WireError {
    WireError::new("GET", path, WireKind::Unsupported)
}

fn not_found(path: &str) -> WireError {
    WireError::new("GET", path, WireKind::Status { status: 404, tag: Some("SessionNotFoundError".to_owned()), message: None })
}
