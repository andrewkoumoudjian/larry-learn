//! VISION P2: FSRS memory state per subskill (worker M owns this file).
//!
//! A level says what the learner can do; memory says whether they would still recall it. The
//! level keeps its strict Socratic rules ([`crate::evidence::can_raise`]); this module decides only
//! *when* a subskill comes back for review, so a review is scheduled from a real memory model
//! instead of the fixed 1/2/4/7/14/30-day table `PLAN.md` §3.1 started with.
//!
//! The scheduler is FSRS-5, the open-spaced-repetition algorithm
//! (<https://github.com/open-spaced-repetition/fsrs4anki/wiki/The-Algorithm>), taken from the
//! `rs-fsrs` crate's `Parameters`: its 19 default weights and a desired retention of 0.9, with
//! fuzz off, so the same evidence trail always schedules the same day. That crate is the scheduler
//! half of the family — the optimizer and its ML dependencies live in the heavier `fsrs` crate —
//! so it costs one dependency line, and the weights it ships are the published defaults, with no
//! optimizer to fit them per learner (out of scope for P2). `rs_fsrs::BasicScheduler` is
//! deliberately not used: its boundary type is `chrono::DateTime<Utc>`, while every date here is
//! this crate's own RFC 3339 [`crate::date`] text (the `chrono` that comes in transitively is never
//! called), and AGENTS.md wants an explicit state machine ([`CardState`]) rather than an implicit
//! one, so the card's transitions live here where they can be read.
//!
//! Three rules keep the model honest:
//!
//! - **Only graded evidence moves memory.** A `told` or imported entry is not a check and moves
//!   nothing — an explanation must never buy stability — with the one exception of *Just tell me*:
//!   a reveal is the learner saying they could not get there, so it rates `Again`.
//! - **The evidence trail is the authority; [`Memory`] is a cache.** [`replay`] recomputes it from
//!   the trail, and [`refresh`] overwrites the stored copy after every write, so a stale or
//!   hand-edited `skill-map.json` heals on the next graded answer.
//! - **One sitting, one step.** FSRS schedules from whole days, so the first rated entry of a
//!   sitting moves the card and the rest of that sitting leaves it there: a second correct answer
//!   ten minutes later confirms short-term recall, it is not another day of memory.
//!
//! `subskills[].memory` is an optional field (§3.1 has no memory), so every existing
//! `skill-map.json` parses unchanged; a subskill with no graded evidence simply has no memory yet.

use rs_fsrs::{Parameters, Rating};
use serde::{Deserialize, Serialize};

use crate::ask::Move;
use crate::date;
use crate::evidence::{Evidence, EvidenceKind, EvidenceResult, REVEALED_TAG};
use crate::skillmap::Subskill;

/// Seconds in a day, the unit the review dates and the overdue count use.
pub const SECS_PER_DAY: i64 = 86_400;

/// The probability of recall a review aims for when it schedules the next one (FSRS
/// `request_retention`).
pub const DESIRED_RETENTION: f64 = 0.9;

/// The learning steps, in seconds, of a card the learner has only just answered (FSRS-5 defaults).
const NEW_AGAIN_SECS: i64 = 60;
const NEW_HARD_SECS: i64 = 300;
const NEW_GOOD_SECS: i64 = 600;
/// A card already in the short-term steps comes back after these (FSRS-5 defaults).
const SHORT_AGAIN_SECS: i64 = 300;
const SHORT_HARD_SECS: i64 = 600;

/// Where a subskill's card is in the FSRS schedule. The explicit machine AGENTS.md asks for: the
/// variant carries the only meaningful fact about the card's phase, and [`Memory::reviewed`] is the
/// single transition function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardState {
    /// Never graded: nothing has been stored, so there is no memory to measure.
    #[default]
    New,
    /// Graded, but still on the minute-long steps of the first answers.
    Learning,
    /// On the long-term schedule: `due` comes from stability.
    Review,
    /// A long-term card that failed; it drops back to short steps until it passes again.
    Relearning,
}

impl CardState {
    /// The wire name, as `skill-map.json` writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Learning => "learning",
            Self::Review => "review",
            Self::Relearning => "relearning",
        }
    }

    /// Whether the card is still on the minute-long steps, so its due time is hours rather than
    /// days away.
    pub fn is_short_term(self) -> bool {
        matches!(self, Self::Learning | Self::Relearning)
    }
}

/// How well a graded answer went, as one of FSRS's four grades: the bridge between the Socratic
/// evidence result and the memory model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewRating {
    /// Wrong, or could not answer.
    Again,
    /// Partly right: not evidence of the level, but something was there (`partial`).
    Hard,
    /// Demonstrated (`pass`).
    Good,
    /// Demonstrated cold, against an edge case or after a devil's-advocate push.
    Easy,
}

impl ReviewRating {
    /// The wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Again => "again",
            Self::Hard => "hard",
            Self::Good => "good",
            Self::Easy => "easy",
        }
    }

    /// The grade an evidence entry earns, or `None` when it is not a check at all.
    ///
    /// An unprompted pass is `Easy` when it carries `edge_case` or `challenge_defended`, and `Good`
    /// otherwise; a prompted pass is `Hard`, because an answer that came after a telling is
    /// recognition rather than retrieval (`prompted` is computed by
    /// [`crate::evidence::is_spaced`], never claimed by the model). A `partial` is `Hard` and a
    /// `fail` is `Again`. Two exceptions keep the model honest:
    ///
    /// - A telling is not retrieval, so it earns nothing — except *Just tell me*. A reveal
    ///   (`revealed`) is the learner saying they could not get there, which is FSRS's `Again`;
    ///   an imported entry never rates.
    /// - A failed placement probe is not a memory. `diagnostic` runs before anything is taught, so
    ///   only a diagnostic **pass** initialises the card: "not taught yet" is not "forgotten"
    ///   (SOCRATIC.md §3.1).
    pub fn of(entry: &Evidence) -> Option<Self> {
        if !entry.kind.is_graded() {
            return (entry.kind == EvidenceKind::Told && entry.has_tag(REVEALED_TAG))
                .then_some(Self::Again);
        }
        let result = entry.result?;
        if entry.kind == EvidenceKind::Diagnostic && result != EvidenceResult::Pass {
            return None;
        }
        Some(match result {
            EvidenceResult::Pass => {
                if entry.prompted {
                    // A pass that came after a telling is weak evidence of the level, and the same
                    // for memory: the learner recognised the answer, they did not retrieve it.
                    Self::Hard
                } else if entry.is_edge_case() || entry.is_challenge_defended() {
                    Self::Easy
                } else {
                    Self::Good
                }
            }
            EvidenceResult::Partial => Self::Hard,
            EvidenceResult::Fail => Self::Again,
        })
    }

    /// The FSRS grade behind it.
    fn fsrs(self) -> Rating {
        match self {
            Self::Again => Rating::Again,
            Self::Hard => Rating::Hard,
            Self::Good => Rating::Good,
            Self::Easy => Rating::Easy,
        }
    }
}

/// The memory model's state for one subskill: FSRS's stability and difficulty, plus the dates and
/// counters the UI and the review queue read.
///
/// Every field has a default, so a `memory` object written by an older or partial writer still
/// parses. [`Memory::default`] is a `new` card: no memory yet.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// Days of memory before recall falls to [`DESIRED_RETENTION`]. Higher means better remembered.
    pub stability: f64,
    /// How hard the material is for this learner, 1-10 in FSRS. Higher means harder.
    pub difficulty: f64,
    /// When the last graded answer happened, RFC 3339 UTC.
    pub last_review: String,
    /// When this subskill next falls due, RFC 3339 UTC.
    pub due: String,
    /// Graded answers applied so far.
    pub reps: u32,
    /// How many of those were a long-term review that failed.
    pub lapses: u32,
    /// Where the card is in the schedule.
    pub state: CardState,
}

impl Memory {
    /// Whether a graded answer has been applied yet. A `new` card has no memory to measure, so its
    /// retrievability is `0.0` rather than a number invented from nothing.
    pub fn is_new(&self) -> bool {
        self.reps == 0 || self.state == CardState::New
    }

    /// The last graded answer, in Unix seconds, or `None` when the stored text is not a timestamp.
    pub fn last_review_secs(&self) -> Option<i64> {
        date::parse_rfc3339_secs(&self.last_review)
    }

    /// The due instant, in Unix seconds, or `None` when the stored text is not a timestamp.
    pub fn due_secs(&self) -> Option<i64> {
        date::parse_rfc3339_secs(&self.due)
    }

    /// The calendar day of the last graded answer, `YYYY-MM-DD`.
    pub fn last_review_date(&self) -> Option<String> {
        Some(day_of(self.last_review_secs()?))
    }

    /// The calendar day the review falls due, `YYYY-MM-DD` (legacy `next_review`'s shape).
    pub fn due_date(&self) -> Option<String> {
        Some(day_of(self.due_secs()?))
    }

    /// Whole days the model scheduled between the last answer and the due date. Zero while the card
    /// is on minute-long steps.
    pub fn interval_days(&self) -> i64 {
        match (self.last_review_secs(), self.due_secs()) {
            (Some(last), Some(due)) => (due - last) / SECS_PER_DAY,
            _ => 0,
        }
    }

    /// The chance the learner still recalls this subskill at `now_secs`, from FSRS's forgetting
    /// curve `R(t, S) = (1 + FACTOR · t / S)^DECAY`. Elapsed time is taken in fractional days: a
    /// sitting is hours, not whole days, and the curve is defined on a real `t`.
    pub fn retrievability(&self, now_secs: i64) -> f64 {
        if self.is_new() || self.stability <= 0.0 {
            return 0.0;
        }
        let Some(last) = self.last_review_secs() else {
            return 0.0;
        };
        Parameters::forgetting_curve(self.elapsed_days(now_secs, last), self.stability)
    }

    /// Whole days past due, `Some(0)` on the due day itself, `None` while it is still ahead.
    pub fn overdue_days(&self, now_secs: i64) -> Option<i64> {
        let due = self.due_secs()?;
        (due <= now_secs).then(|| (now_secs - due) / SECS_PER_DAY)
    }

    /// The card after a graded answer at `at` (RFC 3339): the transition function of the state
    /// machine, and the only way a `Memory` moves.
    ///
    /// An unreadable `at` leaves the card where it is: a date that cannot be placed cannot schedule
    /// anything, and inventing one would break the replay [`replay`] promises.
    pub fn reviewed(&self, rating: ReviewRating, at: &str) -> Self {
        let Some(at_secs) = date::parse_rfc3339_secs(at) else {
            return self.clone();
        };
        let parameters = parameters();
        let grade = rating.fsrs();
        let elapsed = self.elapsed_days(at_secs, self.last_review_secs().unwrap_or(at_secs));
        let step = match self.state {
            CardState::New => self.first_step(&parameters, grade),
            CardState::Learning | CardState::Relearning => {
                self.short_step(&parameters, grade, elapsed)
            }
            CardState::Review => self.long_step(&parameters, grade, elapsed),
        };
        Self {
            stability: step.stability,
            difficulty: step.difficulty,
            last_review: at.to_owned(),
            due: date::rfc3339_from_secs(at_secs + step.delay_secs),
            reps: self.reps.saturating_add(1),
            lapses: self.lapses
                + u32::from(rating == ReviewRating::Again && self.state == CardState::Review),
            state: step.state,
        }
    }

    /// Days between two instants, never negative.
    fn elapsed_days(&self, now_secs: i64, last_secs: i64) -> f64 {
        (now_secs - last_secs).max(0) as f64 / SECS_PER_DAY as f64
    }

    /// The first grade of a `new` card: FSRS's initial stability and difficulty, then the
    /// minute-long learning steps, or straight to the long-term schedule on `Easy`.
    fn first_step(&self, parameters: &Parameters, grade: Rating) -> Step {
        let stability = parameters.init_stability(grade);
        let difficulty = parameters.init_difficulty(grade);
        let (state, delay_secs) = match grade {
            Rating::Again => (CardState::Learning, NEW_AGAIN_SECS),
            Rating::Hard => (CardState::Learning, NEW_HARD_SECS),
            Rating::Good => (CardState::Learning, NEW_GOOD_SECS),
            Rating::Easy => (
                CardState::Review,
                days_secs(parameters.next_interval(stability, 0)),
            ),
        };
        Step {
            state,
            stability,
            difficulty,
            delay_secs,
        }
    }

    /// A card on the short-term steps: same-day stability growth, then either another short step or
    /// the long-term schedule.
    fn short_step(&self, parameters: &Parameters, grade: Rating, elapsed: f64) -> Step {
        let difficulty = parameters.next_difficulty(self.difficulty, grade);
        let stability = parameters.short_term_stability(self.stability, grade);
        let elapsed_days = elapsed as i64;
        let (state, delay_secs) = match grade {
            Rating::Again => (self.state, SHORT_AGAIN_SECS),
            Rating::Hard => (self.state, SHORT_HARD_SECS),
            Rating::Good => (
                CardState::Review,
                days_secs(parameters.next_interval(stability, elapsed_days)),
            ),
            Rating::Easy => {
                let good_stability = parameters.short_term_stability(self.stability, Rating::Good);
                let easy = parameters
                    .next_interval(stability, elapsed_days)
                    .max(parameters.next_interval(good_stability, elapsed_days) + 1.0);
                (CardState::Review, days_secs(easy))
            }
        };
        Step {
            state,
            stability,
            difficulty,
            delay_secs,
        }
    }

    /// A card on the long-term schedule: recall stability grows, a fail drops it into relearning
    /// with the forgetting stability.
    fn long_step(&self, parameters: &Parameters, grade: Rating, elapsed: f64) -> Step {
        let retrievability = Parameters::forgetting_curve(elapsed, self.stability);
        let difficulty = parameters.next_difficulty(self.difficulty, grade);
        if grade == Rating::Again {
            let stability =
                parameters.next_forget_stability(self.difficulty, self.stability, retrievability);
            return Step {
                state: CardState::Relearning,
                stability,
                difficulty,
                delay_secs: SHORT_AGAIN_SECS,
            };
        }
        let recall = |grade| {
            parameters.next_recall_stability(self.difficulty, self.stability, retrievability, grade)
        };
        let (stability, stability_hard, stability_good, stability_easy) = (
            recall(grade),
            recall(Rating::Hard),
            recall(Rating::Good),
            recall(Rating::Easy),
        );
        let elapsed_days = elapsed as i64;
        let interval = |stability: f64| parameters.next_interval(stability, elapsed_days);
        // The ordering FSRS-5's scheduler applies, so Hard never overtakes Good or Good Easy.
        let hard = interval(stability_hard).min(interval(stability_good));
        let good = interval(stability_good).max(hard + 1.0);
        let easy = interval(stability_easy).max(good + 1.0);
        let scheduled = match grade {
            Rating::Hard => hard,
            Rating::Easy => easy,
            _ => good,
        };
        Step {
            state: CardState::Review,
            stability,
            difficulty,
            delay_secs: days_secs(scheduled),
        }
    }
}

/// The result of one transition, before the counters are folded in.
struct Step {
    state: CardState,
    stability: f64,
    difficulty: f64,
    delay_secs: i64,
}

/// The memory a subskill's whole evidence trail earns, or `None` when nothing was ever graded.
///
/// This is the authority: it reads the trail in file order, applies a rated entry through
/// [`Memory::reviewed`], and skips the rest (a `told`, an imported note, an entry whose timestamp
/// cannot be read). The stored [`Memory`] is only a cache of this answer.
///
/// **One sitting, one step.** A sitting asks several graded questions per subskill by design, and
/// FSRS schedules from whole days: a second correct answer ten minutes later confirms short-term
/// recall but is not another day of memory, and rating every entry would inflate stability for
/// free. So the first rated entry of a sitting (`Evidence::session`) moves the card and the rest of
/// that sitting leaves it at the first rating — FSRS's own same-day handling. A sitting that fails
/// its first question and passes the next one therefore keeps the failed step on purpose: the
/// recovery is the same day's, and the pass still earns its place under the level rules
/// ([`crate::evidence::can_raise`]), because memory only decides *when* the subskill comes back, not
/// what the learner proved. A reveal rates `Again` on the same terms, so it moves the card when it is
/// the sitting's first rated entry. An entry with no session cannot be tied to a sitting and moves
/// the card on its own.
///
/// A blank session id is no sitting ([`sitting`]): treating `Some("")` as one would make every
/// blank-session entry in the file share a sitting, and the second of them onwards would be skipped
/// for every future replay — the card would never move again.
///
/// A `predict` is asked *before* the material is taught, so the first prediction on a subskill is
/// that pre-teaching probe and says nothing about memory; once the trail holds anything else, a
/// prediction is a real retrieval.
pub fn replay(evidence: &[Evidence]) -> Option<Memory> {
    let mut memory = Memory::default();
    let mut stepped: Option<&str> = None;
    let mut exposed = false;
    for entry in evidence {
        let first = !exposed;
        exposed = true;
        let Some(rating) = ReviewRating::of(entry) else {
            continue;
        };
        if first && entry.r#move == Some(Move::Predict) {
            continue;
        }
        match sitting(entry.session.as_deref()) {
            Some(session) if stepped != Some(session) => stepped = Some(session),
            Some(_) => continue,
            None => stepped = None,
        }
        memory = memory.reviewed(rating, &entry.at);
    }
    (!memory.is_new()).then_some(memory)
}

/// A session id as a sitting: `None` for absent, empty and whitespace-only ids.
///
/// `Some("")` names no sitting, and a writer that stamped it (an empty ACP session id, a
/// half-filled import) must not be read as one. [`replay`] compares these, so a blank id taken as a
/// sitting would freeze the card: the first blank entry steps it and every later blank entry — in
/// this sitting or any future one — is skipped as already stepped.
pub fn sitting(session: Option<&str>) -> Option<&str> {
    session.map(str::trim).filter(|session| !session.is_empty())
}

/// Recompute a subskill's cached memory from its evidence trail, and keep the legacy review dates
/// pointing at it.
///
/// `next_review` and `last_reviewed` predate the memory model and are still written for the readers
/// that only know those two days; they are a projection of the memory, not an independent schedule.
/// A subskill with no graded evidence keeps whatever those fields already held.
pub fn refresh(subskill: &mut Subskill) {
    subskill.memory = replay(&subskill.evidence);
    if let Some(memory) = &subskill.memory {
        subskill.last_reviewed = memory.last_review_date();
        subskill.next_review = memory.due_date();
    }
}

/// A stored timestamp as Unix seconds: RFC 3339, or a bare `YYYY-MM-DD` day at midnight UTC (which
/// is what the MCP tools and the UI pass for "now").
pub fn instant(text: &str) -> Option<i64> {
    date::parse_rfc3339_secs(text).or_else(|| date::parse_ymd(text).map(|day| day * SECS_PER_DAY))
}

/// The scheduler's parameters: FSRS-5's 19 default weights (the crate's), a desired retention of
/// 0.9 and fuzz off, so scheduling is deterministic and a replay is reproducible. The crate seeds
/// its fuzz generator from the clock; with fuzz off that seed is never read.
fn parameters() -> Parameters {
    Parameters {
        request_retention: DESIRED_RETENTION,
        enable_fuzz: false,
        ..Parameters::default()
    }
}

/// `YYYY-MM-DD` for an instant.
fn day_of(secs: i64) -> String {
    date::ymd_from_days(secs.div_euclid(SECS_PER_DAY))
}

/// A scheduled interval in days, converted to seconds. FSRS already clamps to at least one day.
fn days_secs(days: f64) -> i64 {
    (days.max(1.0).round() as i64) * SECS_PER_DAY
}
