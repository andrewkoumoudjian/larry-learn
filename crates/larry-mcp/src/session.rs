//! Session scoping: each ACP session gets its own opaque token, and the token is what maps a tool
//! call to the subject directory (and optional objective) it may write. The token rides in the MCP
//! server descriptor's `Authorization: Bearer` header (or `X-Larry-Session`), so tools always
//! resolve files relative to the right subject even when a provider pools MCP connections, and the
//! same token authorizes the stdio child's question bridge.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Where a bound session id is kept in the subject directory. A stdio child is started with the
/// descriptor's environment, which is made before `session/new` names the session, so it reads
/// the id the app bound here ([`Registry::set_session`]) at its first tool call.
pub const SESSION_FILE: &str = ".larry-session";

/// What one agent session is learning: the §3 subject directory, the objective it works in, and the
/// ACP session id evidence entries record.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionScope {
    /// `<library>/<subject-slug>`: every path a learn_* tool touches lives under it (or under the
    /// library root for the shared learner profile).
    pub subject_dir: PathBuf,
    pub subject_slug: String,
    pub objective: Option<String>,
    /// The ACP session id (`session/new`'s `sessionId`), for `evidence[].session`.
    pub session_id: String,
    /// A human label for the app's question dock ("Rust ownership · lesson").
    pub label: Option<String>,
}

impl SessionScope {
    /// A scope for `subject_dir` in no particular objective (the tools fall back to
    /// `subject.json`'s `active_objective`) with a label from the directory name.
    pub fn new(subject_dir: impl Into<PathBuf>, session_id: impl Into<String>) -> Self {
        let subject_dir = subject_dir.into();
        let subject_slug = slug_of_dir(&subject_dir);
        Self { subject_dir, subject_slug, objective: None, session_id: session_id.into(), label: None }
    }

    pub fn with_objective(mut self, objective: impl Into<String>) -> Self {
        self.objective = Some(objective.into());
        self
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// The scope plus the token it was registered under: what [`crate::LearnerIo`] sees and what the
/// question registry stores with a pending question.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionKey {
    pub token: String,
    pub scope: SessionScope,
}

impl SessionKey {
    pub fn session_id(&self) -> &str {
        &self.scope.session_id
    }

    pub fn subject_slug(&self) -> &str {
        &self.scope.subject_slug
    }

    pub fn subject_dir(&self) -> &Path {
        &self.scope.subject_dir
    }

    pub fn objective(&self) -> Option<&str> {
        self.scope.objective.as_deref()
    }
}

/// The sessions the app handed out, by token.
#[derive(Default)]
pub(crate) struct Registry {
    inner: Mutex<Sessions>,
}

#[derive(Default)]
struct Sessions {
    by_token: BTreeMap<String, SessionScope>,
    default_token: Option<String>,
}

impl Registry {
    /// Registers `scope` under `token` (a freshly generated one when `None`) and returns the token.
    /// The first registered scope is the default (what the app's `acp_server_descriptor` describes
    /// when no session is named); later ones never replace it. A stdio child adopts the token its
    /// descriptor carried, so the app's bridge recognizes it.
    pub fn adopt(&self, token: Option<String>, scope: SessionScope) -> String {
        let token = token.unwrap_or_else(random_token);
        if let Ok(mut sessions) = self.inner.lock() {
            sessions.by_token.insert(token.clone(), scope);
            if sessions.default_token.is_none() {
                sessions.default_token = Some(token.clone());
            }
        }
        token
    }

    /// The scope a request names, from its bearer token or its `X-Larry-Session` header.
    pub fn resolve(&self, bearer: Option<&str>, header: Option<&str>) -> Option<SessionKey> {
        let mut sessions = self.inner.lock().ok()?;
        let token = bearer
            .filter(|token| !token.is_empty())
            .or(header)
            .and_then(|candidate| sessions.by_token.contains_key(candidate).then_some(candidate))?;
        let scope = sessions.by_token.get_mut(token)?;
        adopt_bound(scope);
        let scope = scope.clone();
        Some(SessionKey { token: token.to_owned(), scope })
    }

    /// Points `token`'s scope at the session that is running there now: the app learns a session's
    /// id only after `session/new`, and `evidence[].session` must carry it
    /// (`docs/larry/PLAN.md` §3.1). `false` when the token is not one this server handed out.
    pub fn set_session(&self, token: &str, session_id: &str) -> bool {
        let Ok(mut sessions) = self.inner.lock() else {
            return false;
        };
        let Some(scope) = sessions.by_token.get_mut(token) else {
            return false;
        };
        scope.session_id = session_id.to_owned();
        // A stdio child has its own registry, made from the descriptor's environment: the file is
        // how it learns the id too.
        std::fs::write(scope.subject_dir.join(SESSION_FILE), session_id).ok();
        true
    }

    /// The scope for a token, without the HTTP header plumbing.
    pub fn scope_for(&self, token: &str) -> Option<SessionKey> {
        let mut sessions = self.inner.lock().ok()?;
        let scope = sessions.by_token.get_mut(token)?;
        adopt_bound(scope);
        let scope = scope.clone();
        Some(SessionKey { token: token.to_owned(), scope })
    }
}

/// Fills an empty `scope.session_id` from the id bound in its subject directory, so a server that
/// started before `session/new` named the session still records it.
fn adopt_bound(scope: &mut SessionScope) {
    if !scope.session_id.is_empty() {
        return;
    }
    if let Ok(bound) = std::fs::read_to_string(scope.subject_dir.join(SESSION_FILE)) {
        let bound = bound.trim();
        if !bound.is_empty() {
            scope.session_id = bound.to_owned();
        }
    }
}

/// A directory's name as a subject slug (`~/LarryLearn/rust-ownership` -> `rust-ownership`).
fn slug_of_dir(dir: &Path) -> String {
    dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// 128 bits of hex from the process's hasher seed, a counter and the monotonic clock: enough for a
/// loopback credential (the port is never reachable off the machine, and `Origin` is refused).
pub(crate) fn random_token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let mut hex = String::with_capacity(32);
    for _ in 0..2 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(NEXT.fetch_add(1, Ordering::Relaxed));
        hasher.write_u128(START.get_or_init(Instant::now).elapsed().as_nanos());
        hex.push_str(&format!("{:016x}", hasher.finish()));
    }
    hex
}
