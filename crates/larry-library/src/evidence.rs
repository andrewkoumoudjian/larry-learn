//! Evidence entries, the strict level rules from the socratic doctrine, and spaced-review intervals.
//!
//! The rules are money here: a level is earned by performance, never granted. [`can_raise`]
//! implements SOCRATIC.md §3.2 exactly — two independent checks with distinct question ids, at
//! least one of them spaced from the last telling, a teach-back and an adversarial check at level 5
//! — and is shared by the `learn_skillmap_update` MCP tool, the UI and the demo, so the doctrine
//! holds under any model. A placement diagnostic is not one of those checks: it says where the
//! learner starts (§1.6), so it is recorded but never counted toward the next level.
//!
//! `prompted` is **computed** ([`is_spaced`]), never claimed: the legacy `prompted` field stays for
//! files written before questions had ids, and is ignored as soon as the entry carries a `seq`.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ask::Move;
use crate::date;
use crate::skillmap::Subskill;

/// One kind of checked understanding, as recorded in `skill-map.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EvidenceKind {
    /// Placement probing before any teaching.
    Diagnostic,
    /// A check inside a lesson.
    Check,
    /// Unprompted recall of earlier material.
    Recall,
    /// A spaced re-test of earlier material.
    Review,
    /// A practice problem.
    Practice,
    /// A final mixed assessment.
    Assessment,
    /// The learner explains the subskill back well enough to be trusted with it.
    Teachback,
    /// The final assessment's integrative problem, which spans the subskills.
    Integrative,
    /// The tutor asserted or explained this subskill, or the learner pressed *Just tell me*. Not
    /// graded, and the anchor for the spacing rule.
    Told,
    /// Carried in from a save-state block. Never counts toward a raise.
    Imported,
}

impl EvidenceKind {
    /// The wire name, as `skill-map.json` writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Diagnostic => "diagnostic",
            Self::Check => "check",
            Self::Recall => "recall",
            Self::Review => "review",
            Self::Practice => "practice",
            Self::Assessment => "assessment",
            Self::Teachback => "teachback",
            Self::Integrative => "integrative",
            Self::Told => "told",
            Self::Imported => "imported",
        }
    }

    /// Whether an entry of this kind can be a graded check at all.
    pub fn is_graded(self) -> bool {
        !matches!(self, Self::Told | Self::Imported)
    }
}

/// How an attempt went. `Partial` is not `Pass`: a vague answer earns nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EvidenceResult {
    /// Demonstrated, unprompted or prompted as recorded.
    Pass,
    /// Partly right; still not evidence of the level.
    Partial,
    /// Wrong, or could not answer.
    Fail,
}

impl EvidenceResult {
    /// The wire name, as `skill-map.json` writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Partial => "partial",
            Self::Fail => "fail",
        }
    }
}

/// Why the tutor explained directly. `learn_explain` must send one (SOCRATIC.md §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExplainReason {
    /// Genuinely new material the learner could not derive.
    Underivable,
    /// After two misses in a row; refused before that.
    AfterAttempts,
    /// The learner pressed *Just tell me*.
    LearnerRequested,
}

impl ExplainReason {
    /// The wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Underivable => "underivable",
            Self::AfterAttempts => "after_attempts",
            Self::LearnerRequested => "learner_requested",
        }
    }
}

/// The tag that marks an edge-case check, required for level 5 alongside a teach-back pass.
pub const EDGE_CASE_TAG: &str = "edge_case";

/// The tag that marks a pass which survived a devil's-advocate push. Also satisfies level 5.
pub const CHALLENGE_DEFENDED_TAG: &str = "challenge_defended";

/// The tag that marks the final assessment's integrative problem.
pub const INTEGRATIVE_TAG: &str = "integrative";

/// The tag that marks a question the learner asked to be told. Never spaced.
pub const REVEALED_TAG: &str = "revealed";

/// One recorded attempt against a subskill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    /// When it happened, RFC 3339 UTC.
    pub at: String,
    /// What kind of check it was.
    pub kind: EvidenceKind,
    /// How it went. Absent for a `told` entry and for imported evidence: a telling is not graded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<EvidenceResult>,
    /// Whether the question was asked because the learner raised it, or answered cold. Kept for
    /// files that predate [`is_spaced`]; the level rules compute spacing instead once `seq` is set.
    #[serde(default)]
    pub prompted: bool,
    /// A short note on the answer, in the tutor's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The ACP session it came from, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Where an entry that another tool recorded came from (`learnharness-import`,
    /// `codex-learn-import`), so the tutor can tell what it observed from what it was handed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Extra marks on the entry: `edge_case`, `challenge_defended`, `integrative`, `revealed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The question this graded (SOCRATIC.md §3.1). Two passes only earn a level when their ids
    /// differ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_id: Option<String>,
    /// The question's position in the objective's stream, from `skill_map.ask_seq`. Defines "two
    /// questions after the last telling".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// The Socratic move the question made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#move: Option<Move>,
    /// Why the tutor explained directly, on a `told` entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<ExplainReason>,
}

impl Evidence {
    /// An entry stamped now.
    pub fn new(kind: EvidenceKind, result: EvidenceResult, prompted: bool) -> Self {
        Self::new_at(kind, result, prompted, &date::now_rfc3339())
    }

    /// An entry stamped at `now` (RFC 3339) instead of the wall clock: how a recorded history is
    /// replayed or authored deterministically.
    pub fn new_at(kind: EvidenceKind, result: EvidenceResult, prompted: bool, now: &str) -> Self {
        Self {
            at: now.to_owned(),
            kind,
            result: Some(result),
            prompted,
            note: None,
            session: None,
            source: None,
            tags: Vec::new(),
            question_id: None,
            seq: None,
            r#move: None,
            reason: None,
        }
    }

    /// A pass, for the common case.
    pub fn pass(kind: EvidenceKind, prompted: bool) -> Self {
        Self::new(kind, EvidenceResult::Pass, prompted)
    }

    /// A fail, for the common case.
    pub fn fail(kind: EvidenceKind) -> Self {
        Self::new(kind, EvidenceResult::Fail, false)
    }

    /// A telling: an assertion, an explanation, or *Just tell me*. Not graded.
    pub fn told(reason: ExplainReason, summary: impl Into<String>) -> Self {
        Self::told_at(reason, summary, &date::now_rfc3339())
    }

    /// The same, stamped at `now` (RFC 3339).
    pub fn told_at(reason: ExplainReason, summary: impl Into<String>, now: &str) -> Self {
        Self {
            at: now.to_owned(),
            kind: EvidenceKind::Told,
            result: None,
            prompted: true,
            note: Some(summary.into()),
            session: None,
            source: None,
            tags: Vec::new(),
            question_id: None,
            seq: None,
            r#move: None,
            reason: Some(reason),
        }
    }

    /// Evidence carried in from a save-state block. Never counts toward a raise.
    pub fn imported(note: impl Into<String>) -> Self {
        Self::imported_at(note, &date::now_rfc3339())
    }

    /// The same, stamped at `now` (RFC 3339).
    pub fn imported_at(note: impl Into<String>, now: &str) -> Self {
        Self {
            at: now.to_owned(),
            kind: EvidenceKind::Imported,
            result: None,
            prompted: true,
            note: Some(note.into()),
            session: None,
            source: None,
            tags: Vec::new(),
            question_id: None,
            seq: None,
            r#move: None,
            reason: None,
        }
    }

    /// Attach the tutor's note.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Attach the session id it came from. A blank id is no id: memory reads entries that share a
    /// sitting as one sitting ([`crate::memory::replay`]), and `Some("")` would make every
    /// blank-session entry in the file look like the same one.
    pub fn with_session(mut self, session: impl Into<String>) -> Self {
        self.session = Some(session.into()).filter(|session| !session.trim().is_empty());
        self
    }

    /// Attach where an imported entry came from (`learnharness-import`, `codex-learn-import`).
    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }

    /// Attach the question it grades: the id, its place in the stream and its move.
    pub fn with_question(mut self, question_id: impl Into<String>, seq: u64, r#move: Move) -> Self {
        self.question_id = Some(question_id.into());
        self.seq = (seq > 0).then_some(seq);
        self.r#move = Some(r#move);
        self
    }

    /// Add a tag; `edge_case` marks an adversarial check.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    /// Mark this entry as an edge-case check.
    pub fn edge_case(self) -> Self {
        self.with_tag(EDGE_CASE_TAG)
    }

    /// Mark this entry as the learner asking to be told.
    pub fn revealed(self) -> Self {
        self.with_tag(REVEALED_TAG)
    }

    /// Whether this entry is marked as an edge-case check.
    pub fn is_edge_case(&self) -> bool {
        self.has_tag(EDGE_CASE_TAG)
    }

    /// Whether this entry survived a devil's-advocate push.
    pub fn is_challenge_defended(&self) -> bool {
        self.has_tag(CHALLENGE_DEFENDED_TAG)
    }

    /// Whether this entry is the assessment's integrative problem.
    pub fn is_integrative(&self) -> bool {
        self.has_tag(INTEGRATIVE_TAG) || self.kind == EvidenceKind::Integrative
    }

    /// Whether this entry came from *Just tell me*.
    pub fn is_revealed(&self) -> bool {
        self.has_tag(REVEALED_TAG)
    }

    /// Whether the entry carries `tag`.
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|mark| mark == tag)
    }

    /// Whether this entry is a graded pass the level rules can count.
    ///
    /// A diagnostic never counts, however well it went: a diagnostic measures where the learner
    /// *starts* (SOCRATIC.md §1.6), so the evidence that justified placing a subskill at a level
    /// cannot also earn the next one. Otherwise one good answer would buy two levels, and a placed
    /// subskill would sit one check from its raise. Countable passes come from checks met at the
    /// level being proved: a lesson, a review, practice, a teach-back or the assessment. The rule is
    /// keyed on the kind rather than on who recorded the entry, so the probes a Diagnose phase grades
    /// through `learn_grade` are excluded exactly like the placement's own record.
    pub fn is_countable_pass(&self) -> bool {
        self.kind.is_graded()
            && self.kind != EvidenceKind::Diagnostic
            && self.result == Some(EvidenceResult::Pass)
    }

    /// The entry's instant in Unix seconds, or `None` when `at` is not a timestamp.
    pub fn at_secs(&self) -> Option<i64> {
        date::parse_rfc3339_secs(&self.at)
    }
}

/// The level a subskill changed to (or stayed at) after an evidence entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelChange {
    /// Level before the entry.
    pub from: u8,
    /// Level after it.
    pub to: u8,
}

impl LevelChange {
    /// Whether the level moved.
    pub fn changed(self) -> bool {
        self.from != self.to
    }

    /// Whether the level moved down.
    pub fn lowered(self) -> bool {
        self.to < self.from
    }
}

/// Why a level could not be raised. The UI and the MCP tool both surface this verbatim, so the
/// learner is told exactly what is still missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The map has no subskill with that id.
    UnknownSubskill(String),
    /// The target level is outside 0-5.
    LevelOutOfRange(u8),
    /// The target is not above the current level.
    NotHigher {
        /// Current level.
        from: u8,
        /// Requested level.
        to: u8,
    },
    /// More than one level at once; levels are earned one step at a time (placement sets the start).
    OneStepAtATime {
        /// Current level.
        from: u8,
        /// Requested level.
        to: u8,
    },
    /// Fewer than two passes since the last level change.
    NeedTwoPasses {
        /// Passes recorded after the last level change.
        have: usize,
    },
    /// Two passes, but they came from the same question; a level needs two independent checks.
    NeedDistinctChecks {
        /// Distinct question ids among the passes.
        have: usize,
    },
    /// No pass far enough from the last telling. `prompted` is computed, not claimed.
    NeedSpacedRecall {
        /// The sequence number of the last telling on this subskill.
        last_told_seq: u64,
    },
    /// No unprompted recall among the passes, in a file too old to place the telling.
    NeedUnprompted,
    /// Level 5 without a teach-back pass.
    NeedTeachback,
    /// Level 5 without an edge-case or devil's-advocate pass.
    NeedEdgeCase,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSubskill(id) => write!(f, "no subskill '{id}' in the skill map"),
            Self::LevelOutOfRange(to) => write!(f, "level {to} is outside 0-5"),
            Self::OneStepAtATime { from, to } => write!(
                f,
                "levels rise one step at a time: raise {from} -> {} first, with fresh evidence for each step (requested {to})",
                from + 1
            ),
            Self::NotHigher { from, to } => {
                write!(f, "already at level {from}; {to} is not a raise")
            }
            Self::NeedTwoPasses { have } => write!(
                f,
                "needs 2 passes since the last level change, has {have}; keep checking before raising"
            ),
            Self::NeedDistinctChecks { have } => write!(
                f,
                "needs 2 different questions since the last level change, has {have}; asking the same question twice is one check, not two"
            ),
            Self::NeedSpacedRecall { last_told_seq } => write!(
                f,
                "the last pass was still too close to being told (question {last_told_seq} told it): re-test it cold, at least two questions later"
            ),
            Self::NeedUnprompted => write!(
                f,
                "needs at least one unprompted pass (answered cold, not explained first) since the last level change"
            ),
            Self::NeedTeachback => write!(
                f,
                "level 5 needs a teachback pass to be trusted to teach it"
            ),
            Self::NeedEdgeCase => write!(
                f,
                "level 5 needs an edge-case pass (tag \"{EDGE_CASE_TAG}\") or a defended challenge (tag \"{CHALLENGE_DEFENDED_TAG}\")"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// Whether `subskill`'s level is still a *start* rather than a result: nothing but placement
/// diagnostics (and the non-graded `told`/imported entries) is recorded, so a diagnostic may still
/// place it.
///
/// This is the door [`crate::SkillMap::place`] opens, and the rule that closes it. One graded check
/// that is not a placement diagnostic makes the level earned, and from then on only a raise earned
/// through [`can_raise`] or a failed review inside [`crate::SkillMap::record_grade`] moves it: a
/// number that a question earned must not be overwritable by a later placement, or the strictness of
/// §3.2 would mean nothing.
pub fn placement_open(subskill: &Subskill) -> bool {
    !subskill
        .evidence
        .iter()
        .any(|entry| entry.kind.is_graded() && entry.kind != EvidenceKind::Diagnostic)
}

/// Whether `subskill` may be raised to `to`, checked against SOCRATIC.md §3.2.
///
/// Two rules narrow the evidence this reads. Only entries recorded *after* the subskill's last level
/// change count, so a raise never reuses the passes that earned the previous level; and a diagnostic
/// never counts at all ([`Evidence::is_countable_pass`]), because a diagnostic measures where the
/// learner starts rather than proving the level. Together they mean the two passes that earn a raise
/// were gathered after the level was set, by checks met at that level: placing a subskill at 3 does
/// not leave it one probe from 4.
pub fn can_raise(subskill: &Subskill, to: u8) -> Result<(), Refusal> {
    if to > 5 {
        return Err(Refusal::LevelOutOfRange(to));
    }
    if to <= subskill.level {
        return Err(Refusal::NotHigher {
            from: subskill.level,
            to,
        });
    }
    if to > subskill.level + 1 {
        return Err(Refusal::OneStepAtATime {
            from: subskill.level,
            to,
        });
    }
    let after = since_last_change(subskill);
    let passes: Vec<&Evidence> = after
        .into_iter()
        .filter(|entry| entry.is_countable_pass())
        .collect();
    if passes.len() < 2 {
        return Err(Refusal::NeedTwoPasses { have: passes.len() });
    }
    let distinct = distinct_checks(&passes);
    if distinct < 2 {
        return Err(Refusal::NeedDistinctChecks { have: distinct });
    }
    if !passes.iter().any(|pass| is_spaced(subskill, pass)) {
        return Err(match blocking_told_seq(subskill, &passes) {
            Some(last_told_seq) => Refusal::NeedSpacedRecall { last_told_seq },
            None => Refusal::NeedUnprompted,
        });
    }
    if to == 5 {
        if !passes
            .iter()
            .any(|entry| entry.kind == EvidenceKind::Teachback)
        {
            return Err(Refusal::NeedTeachback);
        }
        if !passes
            .iter()
            .any(|entry| entry.is_edge_case() || entry.is_challenge_defended())
        {
            return Err(Refusal::NeedEdgeCase);
        }
    }
    Ok(())
}

/// Whether `pass` was answered far enough from the last telling to count as unprompted.
///
/// Prompted is **computed here, never claimed by the model** (SOCRATIC.md §3.2): a pass is spaced
/// iff it is not a *Just tell me*, no `told` entry on this subskill sits within the two questions
/// before it, and a pass in a later sitting than the last telling always counts. A file written
/// before questions had ids falls back to its own `prompted` flag.
///
/// Only tellings **at or before** the pass's own position count ([`last_told_before`]). The question
/// stream is monotonic, so a `told` recorded later happened after the answer: it cannot retroactively
/// turn a cold pass into a prompted one. Counting the newest `told` on the subskill regardless — which
/// is what this did — meant one later explanation re-labelled every pass before it, and the subskill
/// then sat one probe from its next level with a window §3.2 says was already earned.
pub fn is_spaced(subskill: &Subskill, pass: &Evidence) -> bool {
    if pass.is_revealed() {
        return false;
    }
    let Some(pass_seq) = pass.seq else {
        return !pass.prompted;
    };
    let Some((told_seq, told)) = last_told_before(subskill, pass_seq) else {
        return true;
    };
    // "A pass in a later sitting than the last `told` is always spaced" (§3.2). Both positions live
    // in one stream and `told_seq <= pass_seq`, so two known and different sittings mean the telling
    // belongs to the earlier one.
    if told
        .session
        .as_deref()
        .is_some_and(|told| pass.session.as_deref().is_some_and(|pass| pass != told))
    {
        return true;
    }
    pass_seq >= told_seq.saturating_add(3)
}

/// The `seq` of the last telling on this subskill, when the file records question positions.
///
/// The last telling *anywhere* in the trail, in either direction from a given pass: what a refusal
/// message reports, and not what [`is_spaced`] counts from.
pub fn last_told_seq(subskill: &Subskill) -> Option<u64> {
    last_told(subskill).map(|(seq, _)| seq)
}

/// The last `told` entry on the subskill, with its question position.
fn last_told(subskill: &Subskill) -> Option<(u64, &Evidence)> {
    subskill
        .evidence
        .iter()
        .filter(|entry| entry.kind == EvidenceKind::Told)
        .filter_map(|entry| entry.seq.map(|seq| (seq, entry)))
        .max_by_key(|(seq, _)| *seq)
}

/// The last `told` entry **at or before** `pass_seq`: the telling a pass could have been prompted by.
///
/// A telling after the pass cannot have prompted it, so it is not this pass's business, however new
/// it is in the trail. Entries with no `seq` predate the question stream and cannot be placed at all;
/// [`is_spaced`] answers for that older file from its own `prompted` flag instead.
fn last_told_before(subskill: &Subskill, pass_seq: u64) -> Option<(u64, &Evidence)> {
    subskill
        .evidence
        .iter()
        .filter(|entry| entry.kind == EvidenceKind::Told)
        .filter_map(|entry| entry.seq.map(|seq| (seq, entry)))
        .filter(|(seq, _)| *seq <= pass_seq)
        .max_by_key(|(seq, _)| *seq)
}

/// The telling that left every one of `passes` prompted: the newest `told` at or before any of them,
/// for the refusal message. `None` when no pass has a telling behind it, which is the legacy file
/// whose `prompted` flag was the only record.
fn blocking_told_seq(subskill: &Subskill, passes: &[&Evidence]) -> Option<u64> {
    passes
        .iter()
        .filter_map(|pass| pass.seq)
        .filter_map(|pass_seq| last_told_before(subskill, pass_seq).map(|(seq, _)| seq))
        .max()
        .or_else(|| last_told_seq(subskill))
}

/// How many independent checks the passes are: distinct question ids, plus one per entry that
/// predates question ids (each of those was its own check).
fn distinct_checks(passes: &[&Evidence]) -> usize {
    let mut seen: Vec<&str> = Vec::new();
    let mut distinct = 0;
    for pass in passes {
        match pass.question_id.as_deref() {
            Some(id) if seen.contains(&id) => {}
            Some(id) => {
                seen.push(id);
                distinct += 1;
            }
            None => distinct += 1,
        }
    }
    distinct
}

/// The evidence recorded after the subskill's last level change.
///
/// The window is the question stream whenever the file records it
/// ([`crate::skillmap::Subskill::last_level_change_seq`]): a graded entry counts only if its own `seq`
/// is strictly greater, because the timestamp beside it is whole seconds and a pass graded in the same
/// second as the change would otherwise still earn the next level. The change itself is dated on that
/// stream, so the evidence that set the level — a placement's diagnostic, the pass that earned a raise
/// — never counts again ([`crate::SkillMap::place`] writes its diagnostic at the change's own `seq`).
///
/// An entry with no `seq` was recorded outside the question stream: `apply_evidence` and the tools
/// that call it (a concluded problem, an imported entry) carry no question identity, so they fall back
/// to the timestamp, where an entry at or after the instant counts — and one with no readable
/// timestamp counts as recent, since dropping it would silently deny a pass the tutor did record. A
/// file written before the seq was recorded takes the same timestamp path.
pub fn since_last_change(subskill: &Subskill) -> Vec<&Evidence> {
    if let Some(changed_seq) = subskill.last_level_change_seq {
        let changed_at = subskill
            .last_level_change
            .as_deref()
            .and_then(date::parse_rfc3339_secs);
        return subskill
            .evidence
            .iter()
            .filter(|entry| match entry.seq {
                Some(seq) => seq > changed_seq,
                None => changed_at.is_none_or(|at| entry.at_secs().is_none_or(|own| own >= at)),
            })
            .collect();
    }
    let Some(changed_at) = subskill
        .last_level_change
        .as_deref()
        .and_then(date::parse_rfc3339_secs)
    else {
        return subskill.evidence.iter().collect();
    };
    subskill
        .evidence
        .iter()
        .filter(|entry| entry.at_secs().is_none_or(|at| at >= changed_at))
        .collect()
}

/// The fixed spaced-review interval in days for a level: 1, 2, 4, 7, 14, 30.
///
/// The pre-FSRS table. Review timing now comes from the memory model ([`crate::memory`]), which
/// schedules from stability rather than from the level, so this is the fallback for a subskill with
/// no graded evidence yet and the reader for files written before memory existed; ask a subskill's
/// [`crate::skillmap::Subskill::memory`], its `retrievability`, or [`crate::skillmap::SkillMap::due`]
/// instead wherever a memory exists.
pub fn review_interval(level: u8) -> i64 {
    legacy_interval(level)
}

/// The date of the next review for a level, counted from `today`.
///
/// The fallback for a subskill with no graded evidence, kept for the tools and views that only know a
/// subskill's level; once something is graded, `next_review` is a projection of the memory instead
/// ([`crate::memory::refresh`]).
pub fn next_review_date(level: u8, today: &str) -> Option<String> {
    date::add_days(today, legacy_interval(level))
}

/// The pre-FSRS interval table, used only where the memory model has nothing to say.
fn legacy_interval(level: u8) -> i64 {
    match level {
        0 => 1,
        1 => 2,
        2 => 4,
        3 => 7,
        4 => 14,
        _ => 30,
    }
}
