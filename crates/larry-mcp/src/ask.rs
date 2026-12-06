//! The question dock's registry, over `larry-library`'s question types: the model blocks on
//! [`QuestionRegistry::pose`], the app polls [`QuestionRegistry::pending`] for learner-safe
//! [`QuestionView`]s and answers with [`QuestionRegistry::answer`] or cancels.
//!
//! The types are the library's (SOCRATIC.md §3.3): the model poses a `Question` with its move, kind,
//! committed answer and rubric; the learner only ever sees the view. An explicit state machine
//! ([`State`], [`step`]) keeps a late answer from changing a settled question.

use std::collections::BTreeMap;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use larry_library::ask::{Answer, Question, QuestionView};
use serde::{Deserialize, Serialize};

use crate::session::SessionKey;

/// How long `learn_ask` waits for the learner before returning a timed-out result. A question
/// answered after ten minutes is rarely the same lesson, and a model must not hang forever when
/// nobody is looking at the dock.
pub const DEFAULT_ASK_TIMEOUT: Duration = Duration::from_secs(600);

/// How a blocked `learn_ask` ended.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Settled {
    Answered(Answer),
    Cancelled,
    TimedOut,
}

impl Settled {
    pub fn state(&self) -> State {
        match self {
            Settled::Answered(_) => State::Answered,
            Settled::Cancelled => State::Cancelled,
            Settled::TimedOut => State::TimedOut,
        }
    }

    pub fn answer(&self) -> Option<&Answer> {
        match self {
            Settled::Answered(answer) => Some(answer),
            _ => None,
        }
    }
}

/// An app that answers questions itself, instead of polling the registry (fixtures, headless runs).
pub trait LearnerIo: Send + Sync {
    fn ask(&self, session: &SessionKey, question: &Question) -> Settled;
}

/// The life of a posed question. Settled states are final; a late answer changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Pending,
    Answered,
    Cancelled,
    TimedOut,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Pending => "pending",
            State::Answered => "answered",
            State::Cancelled => "cancelled",
            State::TimedOut => "timed_out",
        }
    }

    pub fn settled(self) -> bool {
        !matches!(self, State::Pending)
    }
}

/// What moves a question.
#[derive(Clone, Debug)]
pub enum Event {
    Answer(Answer),
    Cancel,
    Timeout,
}

/// What the transition asks its caller to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// The dock's pending list changed.
    Dock,
    /// A waiter is blocked on this question: wake it.
    Wake,
}

/// Why an answer was not accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerError {
    Unknown,
    Settled,
    Invalid(String),
}

impl std::fmt::Display for AnswerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AnswerError::Unknown => f.write_str("no such question"),
            AnswerError::Settled => f.write_str("the question is already settled"),
            AnswerError::Invalid(why) => f.write_str(why),
        }
    }
}

/// One question as the registry holds it: the model's record, and the learner's answer.
#[derive(Clone, Debug)]
struct Entry {
    question: Question,
    session: SessionKey,
    state: State,
    answer: Option<Answer>,
    /// True once `pose()` has read the settled outcome and exited its wait loop.
    waiter_done: bool,
    /// True if `dismiss()` was called before `pose()` woke up, so `pose()` removes it on exit.
    dismissed: bool,
}

/// A pending question as the app renders it: the learner-safe view, and who it belongs to.
#[derive(Clone, Debug, Serialize)]
pub struct PendingQuestion {
    pub session: SessionKey,
    pub view: QuestionView,
}

/// The transition function `(state, event) -> (state, effects)`: the only place a question's state
/// changes.
fn step(entry: &mut Entry, event: Event) -> Vec<Effect> {
    if entry.state.settled() {
        return Vec::new();
    }
    match event {
        Event::Answer(answer) => {
            entry.state = State::Answered;
            entry.answer = Some(answer);
        }
        Event::Cancel => entry.state = State::Cancelled,
        Event::Timeout => entry.state = State::TimedOut,
    }
    vec![Effect::Dock, Effect::Wake]
}

/// The pending-question registry: one question at a time, blocked on the model's side, answered in
/// the app's dock.
pub struct QuestionRegistry {
    inner: Mutex<Inner>,
    resolved: Condvar,
    timeout: Duration,
}

#[derive(Default)]
struct Inner {
    entries: BTreeMap<String, Entry>,
    order: Vec<String>,
    closed: bool,
}

impl Default for QuestionRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl QuestionRegistry {
    pub fn new() -> Self {
        Self::with_timeout(DEFAULT_ASK_TIMEOUT)
    }

    pub fn with_timeout(timeout: Duration) -> Self {
        Self { inner: Mutex::new(Inner::default()), resolved: Condvar::new(), timeout }
    }

    /// Poses `question` and blocks until it is answered, cancelled or `timeout` passes (or the
    /// registry closes, which cancels it).
    pub fn pose(&self, session: SessionKey, question: Question, timeout: Duration) -> Settled {
        let id = question.question_id.clone();
        let started = Instant::now();
        let Ok(mut inner) = self.inner.lock() else {
            return Settled::Cancelled;
        };
        prune(&mut inner);
        inner.order.push(id.clone());
        inner.entries.insert(
            id.clone(),
            Entry { question, session, state: State::Pending, answer: None, waiter_done: false, dismissed: false },
        );
        let outcome = loop {
            if let Some(entry) = inner.entries.get(&id)
                && entry.state.settled()
            {
                break settle(entry.state, entry.answer.clone());
            }
            if inner.closed {
                if let Some(entry) = inner.entries.get_mut(&id) {
                    step(entry, Event::Cancel);
                }
                break Settled::Cancelled;
            }
            let left = timeout.saturating_sub(started.elapsed());
            if left.is_zero() {
                if let Some(entry) = inner.entries.get_mut(&id) {
                    step(entry, Event::Timeout);
                }
                break Settled::TimedOut;
            }
            inner = match self.resolved.wait_timeout(inner, left.min(Duration::from_millis(500))) {
                Ok((guard, _)) => guard,
                Err(_) => return Settled::Cancelled,
            };
        };
        let remove = if let Some(entry) = inner.entries.get_mut(&id) {
            entry.waiter_done = true;
            entry.dismissed
        } else {
            false
        };
        if remove {
            inner.entries.remove(&id);
            inner.order.retain(|queued| queued != &id);
        }
        self.resolved.notify_all();
        outcome
    }

    /// The questions waiting for an answer, oldest first: learner-safe views only.
    pub fn pending(&self) -> Vec<PendingQuestion> {
        let Ok(inner) = self.inner.lock() else {
            return Vec::new();
        };
        inner
            .order
            .iter()
            .filter_map(|id| inner.entries.get(id))
            .filter(|entry| entry.state == State::Pending)
            .map(|entry| PendingQuestion { session: entry.session.clone(), view: entry.question.view() })
            .collect()
    }

    /// Answers question `id` with the learner's answer.
    pub fn answer(&self, id: &str, answer: Answer) -> Result<(), AnswerError> {
        let Ok(mut inner) = self.inner.lock() else {
            return Err(AnswerError::Unknown);
        };
        let Some(entry) = inner.entries.get_mut(id) else {
            return Err(AnswerError::Unknown);
        };
        if entry.state.settled() {
            return Err(AnswerError::Settled);
        }
        check(&entry.question, &answer).map_err(AnswerError::Invalid)?;
        let effects = step(entry, Event::Answer(answer));
        drop(inner);
        if effects.is_empty() {
            return Err(AnswerError::Settled);
        }
        self.resolved.notify_all();
        Ok(())
    }

    /// Cancels question `id` (the learner dismissed the dock).
    pub fn cancel(&self, id: &str) -> bool {
        self.settle(id, Event::Cancel)
    }

    /// Cancels any pending question belonging to `session_token` (e.g. when the MCP client
    /// disconnects or cancels an in-flight `learn_ask` request).
    pub fn cancel_session(&self, session_token: &str) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        let mut changed = false;
        for entry in inner.entries.values_mut() {
            if entry.session.token == session_token && entry.state == State::Pending {
                step(entry, Event::Cancel);
                changed = true;
            }
        }
        drop(inner);
        if changed {
            self.resolved.notify_all();
        }
        changed
    }

    fn settle(&self, id: &str, event: Event) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        let Some(entry) = inner.entries.get_mut(id) else {
            return false;
        };
        let effects = step(entry, event);
        drop(inner);
        if effects.is_empty() {
            return false;
        }
        self.resolved.notify_all();
        true
    }

    /// Forgets a settled question. A pending one is cancelled first; its entry stays in the map
    /// until `pose()` wakes and consumes the cancellation, so `pose()` can never miss the wakeup
    /// and block until timeout.
    pub fn dismiss(&self, id: &str) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        let Some(entry) = inner.entries.get_mut(id) else {
            return false;
        };
        if entry.state == State::Pending {
            step(entry, Event::Cancel);
        }
        let waiter_done = entry.waiter_done;
        if waiter_done {
            inner.entries.remove(id);
            inner.order.retain(|queued| queued != id);
        } else {
            entry.dismissed = true;
        }
        drop(inner);
        self.resolved.notify_all();
        true
    }

    /// The state of question `id`, for a dock that reconnects.
    pub fn state(&self, id: &str) -> Option<State> {
        self.inner.lock().ok()?.entries.get(id).map(|entry| entry.state)
    }

    /// Whether anything is waiting: a cheap check for the app's frame loop.
    pub fn has_pending(&self) -> bool {
        self.inner
            .lock()
            .map(|inner| inner.entries.values().any(|entry| entry.state == State::Pending))
            .unwrap_or(false)
    }

    /// Cancels everything and refuses new questions: the app is quitting.
    pub fn close(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.closed = true;
            for entry in inner.entries.values_mut() {
                step(entry, Event::Cancel);
            }
        }
        self.resolved.notify_all();
    }

    pub fn is_closed(&self) -> bool {
        self.inner.lock().map(|inner| inner.closed).unwrap_or(true)
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }
}

impl LearnerIo for QuestionRegistry {
    fn ask(&self, session: &SessionKey, question: &Question) -> Settled {
        self.pose(session.clone(), question.clone(), self.timeout)
    }
}

/// An answer is only accepted when it answers the question that is on screen: a text answer for a
/// free question, a selection for a choice, a confidence for confidence — or a reveal.
fn check(question: &Question, answer: &Answer) -> Result<(), String> {
    if answer.revealed {
        return Ok(());
    }
    match question.kind {
        larry_library::ask::AskKind::Choice => {
            if answer.selected.is_empty() {
                return Err("a choice question needs at least one selected option".to_owned());
            }
            for id in &answer.selected {
                if !question.options.iter().any(|option| &option.id == id) {
                    return Err(format!("`{id}` is not one of this question's options"));
                }
            }
            Ok(())
        }
        larry_library::ask::AskKind::Free => {
            if answer.text.trim().is_empty() {
                return Err("a free question needs a written answer".to_owned());
            }
            Ok(())
        }
        larry_library::ask::AskKind::Confidence => match answer.confidence {
            Some(confidence) if (1..=5).contains(&confidence) => Ok(()),
            _ => Err("a confidence question needs a rating from 1 to 5".to_owned()),
        },
    }
}

fn prune(inner: &mut Inner) {
    inner.entries.retain(|_, entry| entry.state == State::Pending || !entry.waiter_done);
    inner.order.retain(|id| inner.entries.contains_key(id));
}

fn settle(state: State, answer: Option<Answer>) -> Settled {
    match (state, answer) {
        (State::Answered, Some(answer)) => Settled::Answered(answer),
        (State::TimedOut, _) => Settled::TimedOut,
        _ => Settled::Cancelled,
    }
}
