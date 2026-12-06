//! Evidence entries, the strict level rules from the socratic doctrine, and spaced-review intervals.
//!
//! The rules are money here: a level is earned by performance, never granted. `can_raise` implements
//! PLAN.md §3.1 exactly, and is shared by the `learn_skillmap_update` MCP tool, the UI, and the demo,
//! so the doctrine holds under any model.

use std::fmt;

use serde::{Deserialize, Serialize};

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
        }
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

/// The tag that marks an edge-case check, required for level 5 alongside a teach-back pass.
pub const EDGE_CASE_TAG: &str = "edge_case";

/// One recorded attempt against a subskill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    /// When it happened, RFC 3339 UTC.
    pub at: String,
    /// What kind of check it was.
    pub kind: EvidenceKind,
    /// How it went.
    pub result: EvidenceResult,
    /// Whether the question was asked because the learner raised it, or answered cold.
    pub prompted: bool,
    /// A short note on the answer, in the tutor's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The ACP session it came from, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Extra marks on the entry. `["edge_case"]` marks an adversarial edge-case check, which
    /// `raise(.., 5)` requires; the field is an addition to PLAN.md §3.1 (see the crate docs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl Evidence {
    /// An entry stamped now.
    pub fn new(kind: EvidenceKind, result: EvidenceResult, prompted: bool) -> Self {
        Self {
            at: date::now_rfc3339(),
            kind,
            result,
            prompted,
            note: None,
            session: None,
            tags: Vec::new(),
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

    /// Attach the tutor's note.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Attach the session id it came from.
    pub fn with_session(mut self, session: impl Into<String>) -> Self {
        self.session = Some(session.into());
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

    /// Whether this entry is marked as an edge-case check.
    pub fn is_edge_case(&self) -> bool {
        self.tags.iter().any(|tag| tag == EDGE_CASE_TAG)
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
    /// No unprompted recall among those passes.
    NeedUnprompted,
    /// Level 5 without a teach-back pass.
    NeedTeachback,
    /// Level 5 without an edge-case pass.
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
            Self::NeedUnprompted => {
                write!(
                    f,
                    "needs at least one unprompted pass (prompted: false) since the last level change"
                )
            }
            Self::NeedTeachback => write!(
                f,
                "level 5 needs a teachback pass to be trusted to teach it"
            ),
            Self::NeedEdgeCase => {
                write!(
                    f,
                    "level 5 needs an edge-case pass (evidence tagged \"{EDGE_CASE_TAG}\")"
                )
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// Whether `subskill` may be raised to `to`, checked against PLAN.md §3.1.
///
/// Only evidence recorded *after* the subskill's last level change counts, so a raise never reuses
/// the passes that earned the previous level.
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
        .iter()
        .copied()
        .filter(|entry| entry.result == EvidenceResult::Pass)
        .collect();
    if passes.len() < 2 {
        return Err(Refusal::NeedTwoPasses { have: passes.len() });
    }
    if !passes.iter().any(|entry| !entry.prompted) {
        return Err(Refusal::NeedUnprompted);
    }
    if to == 5 {
        if !passes
            .iter()
            .any(|entry| entry.kind == EvidenceKind::Teachback)
        {
            return Err(Refusal::NeedTeachback);
        }
        if !passes.iter().any(|entry| entry.is_edge_case()) {
            return Err(Refusal::NeedEdgeCase);
        }
    }
    Ok(())
}

/// The evidence recorded after the subskill's last level change.
///
/// When an entry has no readable timestamp it counts as recent: dropping it would silently deny a
/// pass the tutor did record.
pub fn since_last_change(subskill: &Subskill) -> Vec<&Evidence> {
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

/// The spaced-review interval in days for a level: 1, 2, 4, 7, 14, 30.
pub fn review_interval(level: u8) -> i64 {
    match level {
        0 => 1,
        1 => 2,
        2 => 4,
        3 => 7,
        4 => 14,
        _ => 30,
    }
}

/// The date of the next review for a level, counted from `today`.
pub fn next_review_date(level: u8, today: &str) -> Option<String> {
    date::add_days(today, review_interval(level))
}
