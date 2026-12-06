//! Shared state behind both transports: the sessions the app handed out, the questions posed and
//! answered, and where a blocked `learn_ask` is answered.
//!
//! One server, one library, one dock. The HTTP transport (the app) answers questions through
//! [`QuestionRegistry`]; a stdio child process has no dock of its own, so it forwards its questions
//! to the app's `/v1/ask` bridge ([`Bridge`]) and blocks on that answer instead. Posed questions are
//! kept here so `learn_grade` can find the move, subskill and `seq` a question was asked with: the
//! model only sends the id back.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use larry_library::ask::Question;
use larry_library::{EvidenceResult, Library};
use serde_json::json;

use crate::ask::{LearnerIo, QuestionRegistry, Settled, DEFAULT_ASK_TIMEOUT};
use crate::error::{Error, Result};
use crate::session::{Registry, SessionKey};

/// How many asked questions the server remembers for `learn_grade`.
const ASKED_CAP: usize = 1_024;

/// One question this process posed, remembered so `learn_grade` and `learn_viz_check` can look up
/// its objective, committed answer, and choice `auto_result`.
#[derive(Clone, Debug)]
pub struct AskedRecord {
    pub objective: String,
    pub question: Question,
    pub auto_result: Option<EvidenceResult>,
}

/// Everything a transport needs, shared by the app's HTTP service and a stdio child's handler.
pub struct Server {
    /// The library root (`~/LarryLearn` by default, `larry.libraryRoot` in settings).
    pub library_root: PathBuf,
    pub sessions: Registry,
    pub questions: QuestionRegistry,
    /// An app that answers questions itself (fixtures, headless runs) replaces the dock.
    pub learner: Option<Arc<dyn LearnerIo>>,
    /// Set only in a stdio child: the app's question bridge.
    pub bridge: Option<Bridge>,
    pub ask_timeout: Duration,
    /// The questions posed in this process, by id.
    asked: Mutex<BTreeMap<String, AskedRecord>>,
}

impl Server {
    pub fn new(library_root: PathBuf) -> Self {
        Self {
            library_root,
            sessions: Registry::default(),
            questions: QuestionRegistry::new(),
            learner: None,
            bridge: None,
            ask_timeout: DEFAULT_ASK_TIMEOUT,
            asked: Mutex::new(BTreeMap::new()),
        }
    }

    /// The library the sessions write (the root is shared; the session names the subject).
    pub fn library(&self) -> Result<Library> {
        Library::open(&self.library_root).map_err(|e| Error::tool("library", e))
    }

    /// Remembers the question a `learn_grade` may refer to later.
    pub fn remember(&self, objective: &str, question: &Question) {
        if let Ok(mut asked) = self.asked.lock() {
            asked.insert(
                question.question_id.clone(),
                AskedRecord {
                    objective: objective.to_owned(),
                    question: question.clone(),
                    auto_result: None,
                },
            );
            while asked.len() > ASKED_CAP {
                let Some(oldest) = asked.keys().next().cloned() else {
                    break;
                };
                asked.remove(&oldest);
            }
        }
    }

    /// Removes an unanswered question (cancelled or timed out) so it cannot be graded later.
    pub fn forget(&self, id: &str) {
        if let Ok(mut asked) = self.asked.lock() {
            asked.remove(id);
        }
    }

    /// Stores the automatic result computed for a choice question once the learner answers.
    pub fn record_auto_result(&self, id: &str, auto_result: Option<EvidenceResult>) {
        if let Ok(mut asked) = self.asked.lock()
            && let Some(record) = asked.get_mut(id)
        {
            record.auto_result = auto_result;
        }
    }

    /// The objective, question, and choice `auto_result` for `id`, when this process remembers it.
    pub fn question(&self, id: &str) -> Option<AskedRecord> {
        self.asked.lock().ok()?.get(id).cloned()
    }

    /// Asks the learner, wherever this server's questions are answered. `timeout` overrides the
    /// server's own wait (a tool call may ask for a shorter one).
    pub fn ask(&self, session: &SessionKey, question: &Question, timeout: Option<Duration>) -> Result<Settled> {
        let timeout = timeout.unwrap_or(self.ask_timeout);
        if let Some(learner) = &self.learner {
            return Ok(learner.ask(session, question));
        }
        if let Some(bridge) = &self.bridge {
            return bridge.ask(session, question, timeout);
        }
        Ok(self.questions.pose(session.clone(), question.clone(), timeout))
    }
}

/// The app's question bridge, as a stdio child sees it: the loopback URL plus the session token that
/// authenticates and identifies the session.
#[derive(Clone, Debug)]
pub struct Bridge {
    pub url: String,
}

impl Bridge {
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }

    /// Posts `question` to the app and blocks until the dock answers, the learner dismisses it, or
    /// the app's timeout passes.
    pub fn ask(&self, session: &SessionKey, question: &Question, timeout: Duration) -> Result<Settled> {
        let body = serde_json::to_string(&json!({
            "session": session.token,
            "question": question,
            "timeout_seconds": timeout.as_secs().clamp(5, 3_600),
        }))
            .map_err(|e| Error::new(format!("learn_ask: could not encode the question: {e}")))?;
        let agent: ureq::Agent = net_trust::agent_config()
            .timeout_global(Some(timeout + Duration::from_secs(30)))
            .build()
            .into();
        let mut response = agent
            .post(&self.url)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {}", session.token))
            .send(body.as_str())
            .map_err(|e| {
                Error::new(format!(
                    "learn_ask: the Larry app did not answer its question bridge at {} ({e}). Start the app, or ask the question in a session served over HTTP",
                    self.url
                ))
            })?;
        let text = response.body_mut().read_to_string().map_err(|e| {
            Error::new(format!("learn_ask: could not read the app's answer from {}: {e}", self.url))
        })?;
        serde_json::from_str(&text).map_err(|e| {
            Error::new(format!("learn_ask: the app answered the bridge with something unexpected: {e}"))
        })
    }
}
