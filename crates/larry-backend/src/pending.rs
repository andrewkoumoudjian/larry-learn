//! Pending permissions: the dock's requests, and the answers it sends back (`docs/larry/BACKEND_SEAM.md`
//! §3.4, "Permission").
//!
//! ACP `session/request_permission` is a *client* method: the agent blocks until we answer with
//! one of the options it offered. The app has its own shape for the same thing — `Pending::Permission`
//! (`crates/opencode-kit/src/model/pending.rs:7-27`), read from `permission.asked` — so this module
//! keeps the requests in flight, hands them out in that shape, and maps the dock's three decisions
//! (`once`, `always`, `reject`) back onto option ids **the agent actually offered**. A fourth kind
//! of answer — an earlier "always" — is remembered for the process's lifetime (§3.5: agents forget
//! on respawn, so the adapter remembers for them).

use std::sync::{Mutex, MutexGuard, PoisonError};

use larry_acp::schema::{
    PermissionOptionId, PermissionOptionKind, RequestId, RequestPermissionOutcome,
    RequestPermissionRequest, SelectedPermissionOutcome, ToolKind,
};
use serde_json::{Value, json};

use crate::translate::now_ms;

/// The options this request offers, and which of them an "always" remembered.
#[derive(Clone, Debug)]
struct Entry {
    /// The id the dock and `GET …/permission` use; ours, so it stays a string whatever the
    /// agent's JSON-RPC id is.
    id: String,
    /// The agent's own request id, which the answer must repeat.
    request_id: RequestId,
    /// The app session the request belongs to.
    session: String,
    /// `permission.asked`'s payload, and one row of `GET /api/session/{id}/permission`.
    data: Value,
    /// The options the agent offered, in its own order.
    options: Vec<(PermissionOptionKind, PermissionOptionId)>,
}

/// A permission remembered by an "always": the same action on the same resources is allowed
/// without asking again, for as long as this agent process lives (§3.5).
#[derive(Clone, Debug)]
struct Allowed {
    action: String,
    resources: Vec<String>,
}

/// What to do with a permission request the agent just made.
#[derive(Clone, Debug)]
pub enum Ask {
    /// Ask the dock: this is `permission.asked`'s payload.
    Person(Value),
    /// Answer without asking: an earlier "always" covers it.
    Auto(RequestPermissionOutcome),
}

/// The permission requests in flight, and the "always" answers given so far.
#[derive(Debug, Default)]
pub struct Pending {
    entries: Mutex<Vec<Entry>>,
    allowed: Mutex<Vec<Allowed>>,
    next: Mutex<u64>,
}

impl Pending {
    /// An empty map.
    pub fn new() -> Pending {
        Pending::default()
    }

    /// Records the agent's request for `session`, and says whether a person must answer it.
    ///
    /// `session` is the app's id for the session: ACP's own id never reaches the dock, because
    /// the app keys its pending requests by the session it shows (`data.sessionID`).
    pub fn request(&self, session: &str, request_id: RequestId, request: &RequestPermissionRequest) -> Ask {
        let action = action_of(request);
        let resources = resources_of(request);
        if let Some(option) = self.remembered(&action, &resources, &request.options) {
            return Ask::Auto(RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option)));
        }
        let id = self.next_id();
        let offers_save = request.options.iter().any(|option| option.kind == PermissionOptionKind::AllowAlways);
        // The dock draws only the options the agent actually offered, in its own order
        // (`allow_once`, `reject_once`, …): the same kinds [`Pending::reply`] maps a decision back
        // onto, so a button the agent never offered is never shown.
        let offered: Vec<&str> = request.options.iter().map(|option| kind_wire(option.kind)).collect();
        let data = json!({
            "id": id,
            "sessionID": session,
            "action": action,
            "resources": resources,
            "options": offered,
            // The dock's waiting age, as the event stream stamps it on `permission.asked`.
            "eventCreated": now_ms(),
            "message": request.tool_call.fields.title.clone().unwrap_or_default(),
            "metadata": {
                "input": request.tool_call.fields.raw_input.clone().unwrap_or_else(|| json!({})),
                "required": true,
            },
            "save": if offers_save { resources.clone() } else { Vec::new() },
        });
        let entry = Entry {
            id: id.clone(),
            request_id,
            session: session.to_owned(),
            data: data.clone(),
            options: request
                .options
                .iter()
                .map(|option| (option.kind, option.option_id.clone()))
                .collect(),
        };
        self.lock().push(entry);
        Ask::Person(data)
    }

    /// The permission requests of `session` still in flight, as `GET /api/session/{id}/permission`
    /// answers them.
    pub fn awaiting(&self, session: &str) -> Vec<Value> {
        self.lock()
            .iter()
            .filter(|entry| entry.session == session)
            .map(|entry| entry.data.clone())
            .collect()
    }

    /// The dock's answer to permission `id`: `"once"`, `"always"` or `"reject"` (§3.4).
    ///
    /// The request leaves the map either way — an answer is only ever given once.
    pub fn reply(&self, id: &str, decision: &str) -> (RequestId, RequestPermissionOutcome) {
        let Some(entry) = self.take(id) else {
            // Nothing was asked under that id: the turn ended, or the dock answered twice. The
            // agent gets nothing, and the app's `permission.replied` is what matters.
            return (RequestId::Null, RequestPermissionOutcome::Cancelled);
        };
        let wanted: &[PermissionOptionKind] = match decision {
            "always" => &[PermissionOptionKind::AllowAlways, PermissionOptionKind::AllowOnce],
            "reject" => &[PermissionOptionKind::RejectOnce, PermissionOptionKind::RejectAlways],
            _ => &[PermissionOptionKind::AllowOnce, PermissionOptionKind::AllowAlways],
        };
        let chosen = wanted.iter().find_map(|kind| {
            entry.options.iter().find(|(offered, _)| offered == kind).map(|(_, option)| option.clone())
        });
        let outcome = match chosen {
            Some(option) => {
                if decision == "always" {
                    self.remember(&entry);
                }
                RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option))
            }
            // The agent offered nothing this decision could mean (a question with only "allow"),
            // so the turn is cancelled rather than answered with a choice it never gave.
            None => RequestPermissionOutcome::Cancelled,
        };
        (entry.request_id, outcome)
    }

    /// Drops `session`'s requests without answering them: its turn ended (§7: a cancelled turn
    /// answers `cancelled`, and a request the agent withdrew can never be answered).
    pub fn forget(&self, session: &str) {
        self.lock().retain(|entry| entry.session != session);
    }

    /// The request an earlier "always" covers, as one of `offered`'s own option ids.
    fn remembered(&self, action: &str, resources: &[String], offered: &[larry_acp::schema::PermissionOption]) -> Option<PermissionOptionId> {
        let matches = self
            .allowed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|allowed| allowed.action == action && allowed.resources == resources);
        if !matches {
            return None;
        }
        [PermissionOptionKind::AllowAlways, PermissionOptionKind::AllowOnce]
            .iter()
            .find_map(|kind| offered.iter().find(|option| option.kind == *kind).map(|option| option.option_id.clone()))
    }

    fn remember(&self, entry: &Entry) {
        let action = entry.data["action"].as_str().unwrap_or_default().to_owned();
        let resources: Vec<String> = entry.data["resources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|resource| resource.as_str().map(str::to_owned))
            .collect();
        self.allowed.lock().unwrap_or_else(PoisonError::into_inner).push(Allowed { action, resources });
    }

    fn take(&self, id: &str) -> Option<Entry> {
        let mut entries = self.lock();
        let at = entries.iter().position(|entry| entry.id == id)?;
        Some(entries.remove(at))
    }

    fn next_id(&self) -> String {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        *next += 1;
        format!("per_acp_{next}")
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A `PermissionOptionKind` as the wire name ACP spells it (`allow_once`, `reject_always`, …),
/// which is what the dock keys its buttons by.
fn kind_wire(kind: PermissionOptionKind) -> &'static str {
    match kind {
        PermissionOptionKind::AllowOnce => "allow_once",
        PermissionOptionKind::AllowAlways => "allow_always",
        PermissionOptionKind::RejectOnce => "reject_once",
        PermissionOptionKind::RejectAlways => "reject_always",
        _ => "other",
    }
}

/// `toolCall.kind` as the dock's `action` (§3.4's table).
fn action_of(request: &RequestPermissionRequest) -> String {
    match request.tool_call.fields.kind.unwrap_or_default() {
        ToolKind::Read => "read",
        ToolKind::Edit => "edit",
        ToolKind::Delete => "delete",
        ToolKind::Move => "move",
        ToolKind::Search => "search",
        ToolKind::Execute => "execute",
        ToolKind::Think => "think",
        ToolKind::Fetch => "fetch",
        ToolKind::SwitchMode => "switch_mode",
        ToolKind::Other => "other",
        _ => "other",
    }
    .to_owned()
}

/// `toolCall.locations[].path`, the dock's `resources`.
fn resources_of(request: &RequestPermissionRequest) -> Vec<String> {
    request
        .tool_call
        .fields
        .locations
        .as_ref()
        .map(|locations| locations.iter().map(|location| location.path.display().to_string()).collect())
        .unwrap_or_default()
}
