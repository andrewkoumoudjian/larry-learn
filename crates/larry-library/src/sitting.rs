//! VISION P1: sittings — one ACP session with a time budget.
//!
//! A sitting is what a learner actually does ("I have 40 min"). It opens from the subject
//! dashboard, starts with a warm-up of due reviews and the last lesson's next-time line, and closes
//! on time with `learn_lesson_save` and a new next-time line. Continuity lives in the files, not in
//! the transcript, so each sitting is a fresh session seeded from them.
//!
//! A sitting is not a transcript. `wp-c` stores the ACP session as `<subject>/sessions/<id>.jsonl`
//! (`crates/larry-backend/src/store/`) and this module never touches it: the sitting index is
//! `<subject>/sessions/sittings.jsonl`, one [`SittingRecord`] per line, append-only and beside the
//! transcripts.
//!
//! The lifecycle is one explicit state machine (AGENTS.md, "Explicit state machines"):
//!
//! ```text
//! Planned --Start{now}--> WarmingUp --WarmupDone--> Working
//! WarmingUp | Working --Tick{now}--> same state, or WrappingUp{time} at the wrap minute
//! WarmingUp | Working --LearnerStop--> WrappingUp{learner}
//! WarmingUp | Working --GoalReached--> WrappingUp{goal}
//! WrappingUp --LessonSaved{now}--> Closed
//! WarmingUp | Working | WrappingUp --AppClosed{now}--> Abandoned
//! everything else: the event does not apply and the state is left alone
//! ```
//!
//! Effects are declarative: [`SittingEffect::ShowTimer`] says what the timer should read, not "set
//! the timer once", so a caller may apply every effect it is handed on every tick.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::date;
use crate::error::Result;
use crate::objective::Objective;
use crate::paths;
use crate::plan::{Plan, PlanNode};
use crate::skillmap::SkillMap;
use crate::subject::Subject;

/// The budget a sitting gets when the caller does not say.
pub const DEFAULT_BUDGET_MIN: u32 = 40;

/// How many due reviews the warm-up opens with: the point is to wake the memory up, not to empty
/// the review queue before the sitting has started.
pub const WARMUP_MAX: usize = 5;

/// The wrap-up warning, in minutes before the end, for a sitting long enough to spare them.
pub const WRAP_MARGIN_MIN: u32 = 5;

/// The wrap-up warning for a short budget, as a share of it.
pub const WRAP_MARGIN_PERCENT: u32 = 15;

/// Below this budget (in minutes) a fixed [`WRAP_MARGIN_MIN`] warning is too much of the sitting and
/// the share applies instead.
pub const SHORT_BUDGET_MIN: u32 = 30;

/// The minute at which a sitting starts wrapping up.
///
/// Five minutes before the end, because a wrap-up is a saved lesson record and a next-time line and
/// five minutes is about what that takes. Under [`SHORT_BUDGET_MIN`] five minutes is more than a
/// sixth of the sitting, so the window becomes [`WRAP_MARGIN_PERCENT`] of the budget — never less
/// than one minute, so even a very short sitting gets a chance to tie up instead of being cut off
/// mid-sentence.
pub fn wrap_at_min(budget_min: u32) -> u32 {
    budget_min.saturating_sub(wrap_margin_min(budget_min))
}

/// The length of the wrap-up window: [`WRAP_MARGIN_MIN`], or [`WRAP_MARGIN_PERCENT`] of a short
/// budget, never more than the budget itself.
pub fn wrap_margin_min(budget_min: u32) -> u32 {
    if budget_min < SHORT_BUDGET_MIN {
        (budget_min * WRAP_MARGIN_PERCENT / 100)
            .max(1)
            .min(budget_min)
    } else {
        WRAP_MARGIN_MIN.min(budget_min)
    }
}

/// Which sitting this is: the mode picked when it opened (SOCRATIC.md §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SittingMode {
    /// The Socratic tutoring loop (the default).
    Learn,
    /// An unannounced spaced review.
    Review,
    /// Varied problems, the needed idea not named first.
    Practice,
    /// Probing what is already there.
    Diagnose,
    /// A timed mixed assessment.
    Assess,
}

impl SittingMode {
    /// The wire token, also what the session header records.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Learn => "learn",
            Self::Review => "review",
            Self::Practice => "practice",
            Self::Diagnose => "diagnose",
            Self::Assess => "assess",
        }
    }

    /// Read a token back; unknown text is `None`.
    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim() {
            "learn" => Some(Self::Learn),
            "review" => Some(Self::Review),
            "practice" => Some(Self::Practice),
            "diagnose" => Some(Self::Diagnose),
            "assess" => Some(Self::Assess),
            _ => None,
        }
    }

    /// The badge the lesson panel shows.
    pub fn badge(self) -> &'static str {
        match self {
            Self::Learn => "Learning",
            Self::Review => "Reviewing",
            Self::Practice => "Practising",
            Self::Diagnose => "Diagnosing",
            Self::Assess => "Assessing",
        }
    }
}

/// Why the sitting stopped teaching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapReason {
    /// The budget is nearly spent (or spent).
    Time,
    /// The learner pressed stop.
    Learner,
    /// The sitting's goal, or the objective, is reached.
    Goal,
}

impl WrapReason {
    /// The wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Learner => "learner",
            Self::Goal => "goal",
        }
    }
}

/// The sitting's lifecycle. Each variant carries only the data that is valid in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SittingState {
    /// Chosen from the dashboard, not started. The due reviews are computed when the sitting is
    /// planned ([`warmup`]), so starting the clock needs no access to the skill maps.
    Planned {
        budget_min: u32,
        mode: SittingMode,
        objective: Option<String>,
        due_reviews: Vec<String>,
    },
    /// The warm-up is running, with the due reviews it opened from.
    WarmingUp {
        started: String,
        budget_min: u32,
        mode: SittingMode,
        due_reviews: Vec<String>,
    },
    /// Teaching towards the objective.
    Working { started: String, budget_min: u32 },
    /// Tying up: no new material, the lesson record is on its way.
    WrappingUp {
        started: String,
        budget_min: u32,
        reason: WrapReason,
    },
    /// Closed with a lesson record. `summary_written` is a fact about the closing transition, not a
    /// pending flag: a failed write is retried by the caller from this same state.
    Closed {
        started: String,
        ended: String,
        summary_written: bool,
    },
    /// Larry closed (or crashed) while it ran, so an abandoned sitting is never counted as a
    /// completed one.
    Abandoned { started: String, ended: String },
}

impl SittingState {
    /// The wire token.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Planned { .. } => "planned",
            Self::WarmingUp { .. } => "warming_up",
            Self::Working { .. } => "working",
            Self::WrappingUp { .. } => "wrapping_up",
            Self::Closed { .. } => "closed",
            Self::Abandoned { .. } => "abandoned",
        }
    }

    /// Whether the sitting is over.
    pub fn is_finished(&self) -> bool {
        matches!(self, Self::Closed { .. } | Self::Abandoned { .. })
    }

    /// When the clock started, once it has.
    pub fn started(&self) -> Option<&str> {
        match self {
            Self::Planned { .. } => None,
            Self::WarmingUp { started, .. }
            | Self::Working { started, .. }
            | Self::WrappingUp { started, .. }
            | Self::Closed { started, .. }
            | Self::Abandoned { started, .. } => Some(started),
        }
    }

    /// When it ended, once it has.
    pub fn ended(&self) -> Option<&str> {
        match self {
            Self::Closed { ended, .. } | Self::Abandoned { ended, .. } => Some(ended),
            _ => None,
        }
    }

    /// The budget, while there is one.
    pub fn budget_min(&self) -> Option<u32> {
        match self {
            Self::Planned { budget_min, .. }
            | Self::WarmingUp { budget_min, .. }
            | Self::Working { budget_min, .. }
            | Self::WrappingUp { budget_min, .. } => Some(*budget_min),
            _ => None,
        }
    }

    /// What the timer should read at `now`, saturating at zero.
    pub fn minutes_left(&self, now: &str) -> Option<u32> {
        let started = self.started()?;
        let budget = self.budget_min()?;
        Some(budget.saturating_sub(elapsed_min(started, now)?))
    }
}

/// What can happen to a sitting.
///
/// `LessonSaved` and `AppClosed` carry the clock because they are the two events that end a sitting:
/// the record needs an end time, and a `Closed` state that cannot say when it closed would be worse
/// than the event carrying one argument more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SittingEvent {
    /// The learner pressed Start: the clock starts at `now` (RFC 3339).
    Start { now: String },
    /// The warm-up's last due review was graded.
    WarmupDone,
    /// The clock reached `now` (RFC 3339).
    Tick { now: String },
    /// The learner pressed stop.
    LearnerStop,
    /// The sitting's goal, or the objective, is reached.
    GoalReached,
    /// The lesson record is saved; `now` (RFC 3339) is when the sitting ended.
    LessonSaved { now: String },
    /// Larry is closing at `now` (RFC 3339): a sitting still running is abandoned, not closed.
    AppClosed { now: String },
}

/// Something the caller must do. Returned, never performed here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SittingEffect {
    /// The budget line reads this many minutes left. Declarative: repeated on every tick.
    ShowTimer { minutes_left: u32 },
    /// Open the warm-up with these due reviews, then recap the last lesson's next-time line.
    StartWarmUp { due_reviews: Vec<String> },
    /// Cue the tutor to wrap up: no new material, finish and tie up. `minutes_left` is `0` once the
    /// budget is spent.
    PromptWrapUp {
        minutes_left: u32,
        reason: WrapReason,
    },
    /// The sitting cannot close without a lesson record; true until it closes.
    RequireLessonSave,
    /// The ACP session is over: close it.
    CloseSession,
    /// Append the record to `<subject>/sessions/sittings.jsonl`.
    WriteRecord,
    /// The phase changed: redraw the badge and the controls.
    Enter { state: &'static str },
    /// The event does not apply in this state; nothing happened.
    NotApplied,
}

/// Step the lifecycle and hand back what the caller must do.
///
/// An event that does not apply in the current state leaves it untouched and returns
/// [`SittingEffect::NotApplied`], so a duplicate `Tick`, a late `LessonSaved` on a closed sitting or
/// a `Start` on a warming-up one is harmless.
pub fn step(state: &mut SittingState, event: SittingEvent) -> Vec<SittingEffect> {
    match transition(state, event) {
        Some((next, effects)) => {
            *state = next;
            effects
        }
        None => vec![SittingEffect::NotApplied],
    }
}

/// The pure transition: the next state and its effects, or `None` when the event does not apply.
fn transition(
    state: &SittingState,
    event: SittingEvent,
) -> Option<(SittingState, Vec<SittingEffect>)> {
    match (state, event) {
        (
            SittingState::Planned {
                budget_min,
                mode,
                due_reviews,
                ..
            },
            SittingEvent::Start { now },
        ) => {
            let reviews = due_reviews.clone();
            let next = SittingState::WarmingUp {
                started: now,
                budget_min: *budget_min,
                mode: *mode,
                due_reviews: reviews.clone(),
            };
            Some((
                next,
                vec![
                    SittingEffect::ShowTimer {
                        minutes_left: *budget_min,
                    },
                    SittingEffect::StartWarmUp {
                        due_reviews: reviews,
                    },
                    enter("warming_up"),
                ],
            ))
        }
        (
            SittingState::WarmingUp {
                started,
                budget_min,
                ..
            },
            SittingEvent::WarmupDone,
        ) => Some((
            SittingState::Working {
                started: started.clone(),
                budget_min: *budget_min,
            },
            vec![enter("working")],
        )),
        (
            state @ (SittingState::WarmingUp { .. } | SittingState::Working { .. }),
            SittingEvent::Tick { now },
        ) => running_tick(state, &now),
        (SittingState::WrappingUp { started, .. }, SittingEvent::Tick { now }) => {
            let elapsed = elapsed_min(started, &now)?;
            let mut effects = vec![SittingEffect::ShowTimer {
                minutes_left: budget_left(state, elapsed),
            }];
            if state.budget_min().is_some_and(|budget| elapsed >= budget) {
                effects.push(SittingEffect::RequireLessonSave);
            }
            Some((state.clone(), effects))
        }
        (
            SittingState::WarmingUp { .. } | SittingState::Working { .. },
            SittingEvent::LearnerStop,
        ) => wrap(state, WrapReason::Learner),
        (
            SittingState::WarmingUp { .. } | SittingState::Working { .. },
            SittingEvent::GoalReached,
        ) => wrap(state, WrapReason::Goal),
        (SittingState::WrappingUp { started, .. }, SittingEvent::LessonSaved { now }) => Some((
            SittingState::Closed {
                started: started.clone(),
                ended: now,
                summary_written: true,
            },
            vec![
                SittingEffect::CloseSession,
                SittingEffect::WriteRecord,
                enter("closed"),
            ],
        )),
        (
            state @ (SittingState::WarmingUp { .. }
            | SittingState::Working { .. }
            | SittingState::WrappingUp { .. }),
            SittingEvent::AppClosed { now },
        ) => Some((
            SittingState::Abandoned {
                started: state.started()?.to_owned(),
                ended: now,
            },
            vec![SittingEffect::WriteRecord, enter("abandoned")],
        )),
        _ => None,
    }
}

/// A tick while the sitting is still teaching: update the clock, and cross into the wrap-up when the
/// wrap minute arrives.
fn running_tick(state: &SittingState, now: &str) -> Option<(SittingState, Vec<SittingEffect>)> {
    let started = state.started()?;
    let budget_min = state.budget_min()?;
    let elapsed = elapsed_min(started, now)?;
    if elapsed < wrap_at_min(budget_min) {
        return Some((
            state.clone(),
            vec![SittingEffect::ShowTimer {
                minutes_left: budget_min.saturating_sub(elapsed),
            }],
        ));
    }
    let reason = WrapReason::Time;
    let left = budget_left(state, elapsed);
    Some((
        wrap_state(started, budget_min, reason),
        vec![
            SittingEffect::ShowTimer { minutes_left: left },
            SittingEffect::PromptWrapUp {
                minutes_left: left,
                reason,
            },
            SittingEffect::RequireLessonSave,
            enter("wrapping_up"),
        ],
    ))
}

/// Minutes left in the budget at `elapsed`, saturating at zero.
fn budget_left(state: &SittingState, elapsed: u32) -> u32 {
    state
        .budget_min()
        .map_or(0, |budget| budget.saturating_sub(elapsed))
}

/// The redraw effect for a state token.
fn enter(state: &'static str) -> SittingEffect {
    SittingEffect::Enter { state }
}

/// The `WrappingUp` state for a sitting that started at `started`.
fn wrap_state(started: &str, budget_min: u32, reason: WrapReason) -> SittingState {
    SittingState::WrappingUp {
        started: started.to_owned(),
        budget_min,
        reason,
    }
}

/// Start wrapping up because the learner or the goal stopped the teaching.
fn wrap(state: &SittingState, reason: WrapReason) -> Option<(SittingState, Vec<SittingEffect>)> {
    let started = state.started()?;
    let budget_min = state.budget_min()?;
    Some((
        wrap_state(started, budget_min, reason),
        vec![SittingEffect::RequireLessonSave, enter("wrapping_up")],
    ))
}

/// Whole minutes between two RFC 3339 instants, saturating at zero; `None` if either is unparsable.
pub fn elapsed_min(started: &str, now: &str) -> Option<u32> {
    let start = date::parse_rfc3339_secs(started)?;
    let at = date::parse_rfc3339_secs(now)?;
    Some(u32::try_from((at - start).max(0) / 60).unwrap_or(u32::MAX))
}

/// How a sitting ended, as the record says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SittingOutcome {
    /// It reached `Closed` with a lesson record.
    Completed,
    /// Larry closed, or crashed, while it was running.
    Abandoned,
}

impl SittingOutcome {
    /// The wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Abandoned => "abandoned",
        }
    }
}

/// One line of `<subject>/sessions/sittings.jsonl`.
///
/// `id` is `sit_<session id>` because one sitting drives one ACP session; `session_id` is that
/// session, i.e. the `.jsonl` transcript `wp-c` writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SittingRecord {
    /// This sitting.
    pub id: String,
    /// The ACP session it drove.
    pub session_id: String,
    /// The mode it ran.
    pub mode: SittingMode,
    /// The objective it served, when it served one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objective: Option<String>,
    /// The budget it was given.
    pub budget_min: u32,
    /// When the clock started, RFC 3339.
    pub started: String,
    /// When it ended, RFC 3339.
    pub ended: String,
    /// How it ended.
    pub outcome: SittingOutcome,
    /// The line the tutor wrote for the next sitting, when it wrote one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_time: Option<String>,
}

/// A sitting and the identity the state machine deliberately does not carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sitting {
    /// `sit_<session id>`.
    pub id: String,
    /// The ACP session it drives.
    pub session_id: String,
    /// The mode it runs.
    pub mode: SittingMode,
    /// The objective it serves, when it serves one.
    pub objective: Option<String>,
    /// The minutes the learner has.
    pub budget_min: u32,
    /// The due reviews the warm-up opens with.
    pub due_reviews: Vec<String>,
    /// The next-time line the tutor wrote at the wrap-up.
    pub next_time: Option<String>,
    /// Where it is.
    pub state: SittingState,
}

impl Sitting {
    /// A planned sitting; [`Sitting::with_session`] gives it its identity.
    pub fn plan(
        mode: SittingMode,
        objective: Option<String>,
        budget_min: u32,
        due_reviews: Vec<String>,
    ) -> Self {
        let budget_min = budget_min.max(1);
        let state = SittingState::Planned {
            budget_min,
            mode,
            objective: objective.clone(),
            due_reviews: due_reviews.clone(),
        };
        Self {
            id: String::new(),
            session_id: String::new(),
            mode,
            objective,
            budget_min,
            due_reviews,
            next_time: None,
            state,
        }
    }

    /// Tie the sitting to the ACP session it drives, which also names it.
    pub fn with_session(mut self, session_id: &str) -> Self {
        self.session_id = session_id.to_owned();
        self.id = format!("sit_{}", paths::safe_id(session_id));
        self
    }

    /// The event that starts it.
    pub fn start_event(&self, now: &str) -> SittingEvent {
        SittingEvent::Start {
            now: now.to_owned(),
        }
    }

    /// Step the lifecycle.
    pub fn advance(&mut self, event: SittingEvent) -> Vec<SittingEffect> {
        step(&mut self.state, event)
    }

    /// The record, once the sitting is over: `None` while it runs, because a sitting writes its
    /// line when it closes or is abandoned, not when it starts.
    pub fn record(&self) -> Option<SittingRecord> {
        let outcome = match self.state {
            SittingState::Closed { .. } => SittingOutcome::Completed,
            SittingState::Abandoned { .. } => SittingOutcome::Abandoned,
            _ => return None,
        };
        Some(SittingRecord {
            id: self.id.clone(),
            session_id: self.session_id.clone(),
            mode: self.mode,
            objective: self.objective.clone(),
            budget_min: self.budget_min,
            started: self.state.started()?.to_owned(),
            ended: self.state.ended()?.to_owned(),
            outcome,
            next_time: self.next_time.clone(),
        })
    }

    /// Append the record when the sitting is over; nothing is written while it runs.
    pub fn finish(&self, subject_dir: &Path) -> Result<Option<PathBuf>> {
        match self.record() {
            Some(record) => append_sitting_record(subject_dir, &record).map(Some),
            None => Ok(None),
        }
    }
}

/// `<subject>/sessions`.
pub fn sessions_dir(subject_dir: &Path) -> PathBuf {
    subject_dir.join("sessions")
}

/// `<subject>/sessions/sittings.jsonl`, the sitting index.
pub fn sittings_path(subject_dir: &Path) -> PathBuf {
    sessions_dir(subject_dir).join("sittings.jsonl")
}

/// Append one record to the sitting index, creating the file when it is missing.
pub fn append_sitting_record(subject_dir: &Path, record: &SittingRecord) -> Result<PathBuf> {
    let path = sittings_path(subject_dir);
    paths::append_json_line(&path, record)?;
    Ok(path)
}

/// Every record in the sitting index, in the order written.
///
/// Tolerant by design: the file is append-only and the app can be killed mid-write, so a line that
/// does not parse is skipped rather than losing the whole history.
pub fn read_sitting_records(subject_dir: &Path) -> Result<Vec<SittingRecord>> {
    let text = paths::read_or_empty(&sittings_path(subject_dir))?;
    Ok(text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<SittingRecord>(line).ok())
        .collect())
}

/// The most recent record, for the dashboard's "last sitting" line.
pub fn last_sitting_record(subject_dir: &Path) -> Result<Option<SittingRecord>> {
    Ok(read_sitting_records(subject_dir)?.pop())
}

/// The due reviews to open a sitting with.
///
/// [`SkillMap::due`] is the memory model's queue (FSRS, most overdue first); a map written before it
/// falls back to its own `next_review` days, so an old file still answers.
pub fn warmup(map: &SkillMap, now: &str) -> Vec<String> {
    map.due(now)
        .into_iter()
        .take(WARMUP_MAX)
        .map(|subskill| subskill.id.clone())
        .collect()
}

/// The warm-up for a whole subject: the due reviews of every objective, interleaved and capped at
/// [`WARMUP_MAX`].
///
/// Interleaved rather than concatenated, because the warm-up is a memory warm-up and mixing two
/// objectives is harder — and therefore better practice — than five items from one.
pub fn warmup_across(subject: &Subject, now: &str) -> Result<Vec<String>> {
    let mut queues: Vec<Vec<String>> = Vec::new();
    for objective in subject.objectives()? {
        let due: Vec<String> = objective
            .skill_map()?
            .due(now)
            .into_iter()
            .map(|subskill| subskill.id.clone())
            .collect();
        if !due.is_empty() {
            queues.push(due);
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut round = 0usize;
    while out.len() < WARMUP_MAX {
        let mut added = false;
        for queue in &queues {
            if out.len() >= WARMUP_MAX {
                break;
            }
            if let Some(id) = queue.get(round) {
                out.push(id.clone());
                added = true;
            }
        }
        if !added {
            break;
        }
        round += 1;
    }
    Ok(out)
}

/// P8: the prerequisites of `next_node` that placement never covered, in plan order.
///
/// Placement runs once per objective, can be skipped, and can be done incrementally; this is the
/// incremental query. Before teaching a node the tutor probes only that node's prerequisites (its
/// dependency closure, transitively) that the diagnostic did not place. Unplaced means level 0 with
/// no graded evidence at all: a level 0 subskill with a failed diagnostic attempt was placed as
/// "heard of it, badly", while one with nothing behind it was never asked about. There is no
/// `placed` flag to add — `objective.json`'s existing `diagnostic_skipped` records that placement
/// was skipped outright, and this query answers the same question either way.
pub fn prereqs_unplaced(plan: &Plan, map: &SkillMap, next_node: &PlanNode) -> Vec<String> {
    let mut seen: Vec<&str> = Vec::new();
    let mut stack: Vec<&str> = next_node.deps.iter().map(String::as_str).collect();
    let mut unplaced: Vec<String> = Vec::new();
    while let Some(id) = stack.pop() {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let Some(node) = plan.node(id) else {
            continue;
        };
        stack.extend(node.deps.iter().map(String::as_str));
        let Some(subskill) = node.subskill.as_deref() else {
            continue;
        };
        let placed = map.subskill(subskill).is_some_and(|entry| {
            entry.level > 0
                || entry
                    .evidence
                    .iter()
                    .any(|evidence| evidence.result.is_some())
        });
        if !placed && !unplaced.iter().any(|existing| existing == subskill) {
            unplaced.push(subskill.to_owned());
        }
    }
    unplaced.sort_by_key(|id| {
        plan.nodes
            .iter()
            .position(|node| node.subskill.as_deref() == Some(id.as_str()))
            .unwrap_or(usize::MAX)
    });
    unplaced
}

/// P8: what the tutor should probe just in time before the plan's next node.
///
/// Empty when the diagnostic placed every subskill, because then nothing is missing; when the
/// learner chose "start me at the beginning", `objective.json` records `diagnostic_skipped` and the
/// probes are [`prereqs_unplaced`] of the next node.
pub fn placement_probe(objective: &Objective, plan: &Plan, map: &SkillMap) -> Vec<String> {
    if !objective.diagnostic_skipped() {
        return Vec::new();
    }
    plan.next_node()
        .map(|node| prereqs_unplaced(plan, map, node))
        .unwrap_or_default()
}
