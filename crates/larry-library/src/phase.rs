//! The objective's lifecycle state machine (SOCRATIC.md §3.1), persisted as `objective.json.phase`.
//!
//! ```text
//! Diagnosing -> Learning <-> Reviewing -> Assessing -> Mastered
//! any -> Paused { previous } -> previous
//! ```
//!
//! One state, one transition function, effects returned rather than performed (AGENTS.md, "Explicit
//! state machines"): [`step`] moves the phase, hands back what the caller must do — persist the
//! phase, mark the objective mastered, lower a subskill the assessment failed — and refuses with the
//! exact reason otherwise. Timers and graded answers arrive as [`PhaseEvent`]s.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::date;
use crate::evidence::{Evidence, EvidenceKind, EvidenceResult};
use crate::skillmap::SkillMap;

/// How many graded diagnostic questions finish the diagnostic (SOCRATIC.md §3.1: "at least 3").
pub const DIAGNOSTIC_QUESTIONS: usize = 3;

/// Where an objective stands. Every variant carries only the data valid in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Phase {
    /// Placing the learner. Nothing is taught until it is done.
    Diagnosing,
    /// The Socratic tutoring loop.
    Learning,
    /// An unannounced spaced review sitting.
    Reviewing,
    /// The final mixed assessment, from `started_at`, identified by `run_id`.
    Assessing {
        /// The run the answers belong to.
        run_id: String,
        /// RFC 3339, the window the run's evidence is counted in.
        started_at: String,
    },
    /// Every subskill reached the target and the assessment passed.
    Mastered,
    /// Set aside deliberately; `previous` is where *Resume* goes back to.
    Paused {
        /// The phase to come back to.
        previous: Box<Phase>,
    },
}

impl Phase {
    /// The stable wire token, as `objective.json` and the save-state block write it.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Diagnosing => "diagnosing",
            Self::Learning => "learning",
            Self::Reviewing => "reviewing",
            Self::Assessing { .. } => "assessing",
            Self::Mastered => "mastered",
            Self::Paused { .. } => "paused",
        }
    }

    /// The badge the lesson panel shows.
    pub fn badge(&self) -> &'static str {
        match self {
            Self::Diagnosing => "Diagnosing",
            Self::Learning => "Learning",
            Self::Reviewing => "Reviewing",
            Self::Assessing { .. } => "Assessing",
            Self::Mastered => "Mastered",
            Self::Paused { .. } => "Paused",
        }
    }

    /// The phase a paused objective comes back to.
    pub fn previous(&self) -> Option<&Phase> {
        match self {
            Self::Paused { previous } => Some(previous),
            _ => None,
        }
    }

    /// Whether it is running (everything but `Paused`).
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Paused { .. })
    }

    /// Read a token back from a save-state block. `assessing` and `paused` cannot be rebuilt from a
    /// token — they carry a run or a previous phase — so they come back as `None`.
    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim() {
            "diagnosing" => Some(Self::Diagnosing),
            "learning" => Some(Self::Learning),
            "reviewing" => Some(Self::Reviewing),
            "mastered" => Some(Self::Mastered),
            _ => None,
        }
    }
}

impl fmt::Display for Phase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.badge())
    }
}

/// What happened, as the caller saw it. Graded answers become events, not calls into the phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhaseEvent {
    /// The diagnostic's last question was graded; `step` checks the count itself.
    FinishDiagnostic,
    /// The learner chose "start me at the beginning".
    SkipDiagnostic,
    /// Begin the final mixed assessment under this run id.
    StartAssessment {
        /// The run the answers will belong to.
        run_id: String,
    },
    /// The assessment's last answer was graded; grade the run.
    FinishAssessment,
    /// A spaced review sitting starts.
    ReviewStarted,
    /// A graded `review` question failed.
    ReviewFailed,
    /// Nothing is due any more.
    ReviewsSettled,
    /// The learner set the objective aside.
    Pause,
    /// The learner came back to it.
    Resume,
}

impl PhaseEvent {
    /// The wire name, for refusals and logs.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::FinishDiagnostic => "finish_diagnostic",
            Self::SkipDiagnostic => "skip_diagnostic",
            Self::StartAssessment { .. } => "start_assessment",
            Self::FinishAssessment => "finish_assessment",
            Self::ReviewStarted => "review_started",
            Self::ReviewFailed => "review_failed",
            Self::ReviewsSettled => "reviews_settled",
            Self::Pause => "pause",
            Self::Resume => "resume",
        }
    }
}

/// Something the caller must do. Effects are returned, never performed here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhaseEffect {
    /// Write the new phase into `objective.json`.
    SavePhase,
    /// Tell the UI the phase changed: badge, surface, which controls to show.
    Enter {
        /// The new phase's token.
        phase: &'static str,
    },
    /// The objective is mastered: set `objective.json.status` and show the final map.
    MarkMastered,
    /// The learner skipped the diagnostic: set `diagnostic_skipped` and leave every subskill at 0.
    MarkDiagnosticSkipped,
    /// The assessment run did not close the map.
    AssessmentFailed {
        /// Subskills without an assessment pass in the run.
        missing: Vec<String>,
        /// Whether the run's integrative problem passed.
        integrative: bool,
    },
    /// Lower a subskill by one; the caller applies it to the skill map and saves it.
    LowerLevel {
        /// The subskill.
        subskill: String,
        /// Level before.
        from: u8,
        /// Level after.
        to: u8,
    },
}

/// A subskill that has not reached the target, as the assessment refusal lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelGap {
    /// The subskill id.
    pub subskill: String,
    /// Its learner-facing name.
    pub name: String,
    /// Where it stands.
    pub level: u8,
    /// Where it has to be.
    pub target: u8,
}

/// Why a transition did not happen. The learner is told exactly this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhaseRefusal {
    /// The diagnostic does not have enough graded questions yet.
    NeedMoreDiagnostic {
        /// Graded diagnostic entries so far.
        have: usize,
        /// How many are needed.
        need: usize,
    },
    /// The assessment cannot start while subskills are below target.
    GapsRemain {
        /// The subskills below target, weakest first.
        gaps: Vec<LevelGap>,
    },
    /// The map has no subskills to assess.
    NoSubskills,
    /// The event does not belong to the phase the objective is in.
    NotNow {
        /// The current phase.
        phase: &'static str,
        /// The event that was refused.
        event: &'static str,
    },
}

impl fmt::Display for PhaseRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeedMoreDiagnostic { have, need } => write!(
                f,
                "the diagnostic needs {need} graded questions, has {have}; ask more, or skip it"
            ),
            Self::GapsRemain { gaps } => {
                write!(f, "cannot start the final assessment yet:")?;
                for gap in gaps {
                    write!(f, " {} {}/{};", gap.name, gap.level, gap.target)?;
                }
                f.write_str(" close the gaps first")
            }
            Self::NoSubskills => f.write_str(
                "the skill map has no subskills to assess; break the objective up first",
            ),
            Self::NotNow { phase, event } => {
                write!(f, "'{event}' does not apply while the objective is {phase}")
            }
        }
    }
}

impl std::error::Error for PhaseRefusal {}

/// Apply `event` to `phase`, or refuse with the reason.
pub fn step(
    phase: &mut Phase,
    event: PhaseEvent,
    map: &SkillMap,
) -> Result<Vec<PhaseEffect>, PhaseRefusal> {
    let now = date::now_rfc3339();
    step_at(phase, event, map, &now)
}

/// [`step`] with the clock injected: `StartAssessment` stamps the run's `started_at` from `now`
/// (RFC 3339) instead of the wall clock, so an assessment window recorded in the past replays and
/// grades deterministically.
pub fn step_at(
    phase: &mut Phase,
    event: PhaseEvent,
    map: &SkillMap,
    now: &str,
) -> Result<Vec<PhaseEffect>, PhaseRefusal> {
    let before = phase.clone();
    match (&before, event) {
        (Phase::Diagnosing, PhaseEvent::FinishDiagnostic) => {
            let have = diagnostic_count(map);
            if have < DIAGNOSTIC_QUESTIONS {
                return Err(PhaseRefusal::NeedMoreDiagnostic {
                    have,
                    need: DIAGNOSTIC_QUESTIONS,
                });
            }
            *phase = Phase::Learning;
            Ok(vec![
                PhaseEffect::SavePhase,
                PhaseEffect::Enter { phase: "learning" },
            ])
        }
        (Phase::Diagnosing, PhaseEvent::SkipDiagnostic) => {
            *phase = Phase::Learning;
            Ok(vec![
                PhaseEffect::MarkDiagnosticSkipped,
                PhaseEffect::SavePhase,
                PhaseEffect::Enter { phase: "learning" },
            ])
        }
        (Phase::Learning | Phase::Reviewing, PhaseEvent::StartAssessment { run_id }) => {
            if map.subskills.is_empty() {
                return Err(PhaseRefusal::NoSubskills);
            }
            let gaps = gaps(map);
            if !gaps.is_empty() {
                return Err(PhaseRefusal::GapsRemain { gaps });
            }
            *phase = Phase::Assessing {
                run_id,
                started_at: now.to_owned(),
            };
            Ok(vec![
                PhaseEffect::SavePhase,
                PhaseEffect::Enter { phase: "assessing" },
            ])
        }
        (Phase::Assessing { started_at, .. }, PhaseEvent::FinishAssessment) => {
            let grade = grade_run(started_at, map);
            if grade.missing.is_empty() && grade.integrative {
                *phase = Phase::Mastered;
                return Ok(vec![
                    PhaseEffect::MarkMastered,
                    PhaseEffect::SavePhase,
                    PhaseEffect::Enter { phase: "mastered" },
                ]);
            }
            *phase = Phase::Learning;
            let mut effects = vec![PhaseEffect::AssessmentFailed {
                missing: grade
                    .missing
                    .iter()
                    .map(|gap| gap.subskill.clone())
                    .collect(),
                integrative: grade.integrative,
            }];
            for gap in &grade.missing {
                if gap.level > 0 {
                    effects.push(PhaseEffect::LowerLevel {
                        subskill: gap.subskill.clone(),
                        from: gap.level,
                        to: gap.level - 1,
                    });
                }
            }
            effects.push(PhaseEffect::SavePhase);
            effects.push(PhaseEffect::Enter { phase: "learning" });
            Ok(effects)
        }
        (Phase::Mastered, PhaseEvent::ReviewFailed) => {
            *phase = Phase::Reviewing;
            Ok(vec![
                PhaseEffect::SavePhase,
                PhaseEffect::Enter { phase: "reviewing" },
            ])
        }
        (Phase::Reviewing, PhaseEvent::ReviewFailed | PhaseEvent::ReviewStarted) => Ok(Vec::new()),
        (Phase::Learning | Phase::Mastered, PhaseEvent::ReviewStarted) => {
            *phase = Phase::Reviewing;
            Ok(vec![
                PhaseEffect::SavePhase,
                PhaseEffect::Enter { phase: "reviewing" },
            ])
        }
        (Phase::Reviewing, PhaseEvent::ReviewsSettled) => {
            *phase = Phase::Learning;
            Ok(vec![
                PhaseEffect::SavePhase,
                PhaseEffect::Enter { phase: "learning" },
            ])
        }
        (Phase::Mastered, PhaseEvent::ReviewsSettled) => Ok(Vec::new()),
        (Phase::Paused { previous }, PhaseEvent::Resume) => {
            *phase = (**previous).clone();
            Ok(vec![
                PhaseEffect::SavePhase,
                PhaseEffect::Enter {
                    phase: phase.as_str(),
                },
            ])
        }
        (Phase::Paused { .. }, other) => Err(PhaseRefusal::NotNow {
            phase: "paused",
            event: other.as_str(),
        }),
        (_, PhaseEvent::Pause) => {
            *phase = Phase::Paused {
                previous: Box::new(before),
            };
            Ok(vec![
                PhaseEffect::SavePhase,
                PhaseEffect::Enter { phase: "paused" },
            ])
        }
        (_, other) => Err(PhaseRefusal::NotNow {
            phase: before.as_str(),
            event: other.as_str(),
        }),
    }
}

/// The graded diagnostic entries across every subskill.
pub fn diagnostic_count(map: &SkillMap) -> usize {
    map.subskills
        .iter()
        .flat_map(|subskill| &subskill.evidence)
        .filter(|entry| entry.kind == EvidenceKind::Diagnostic && entry.result.is_some())
        .count()
}

/// The subskills below the target level, weakest first.
pub fn gaps(map: &SkillMap) -> Vec<LevelGap> {
    let mut gaps: Vec<LevelGap> = map
        .subskills
        .iter()
        .filter(|subskill| subskill.level < map.target_level)
        .map(|subskill| LevelGap {
            subskill: subskill.id.clone(),
            name: subskill.name.clone(),
            level: subskill.level,
            target: map.target_level,
        })
        .collect();
    gaps.sort_by(|a, b| {
        a.level
            .cmp(&b.level)
            .then_with(|| a.subskill.cmp(&b.subskill))
    });
    gaps
}

/// What one assessment run closed.
struct RunGrade {
    /// Subskills without an assessment pass inside the run.
    missing: Vec<LevelGap>,
    /// Whether the run's integrative problem passed.
    integrative: bool,
}

/// Grade the assessment run that started at `started_at`: a pass per subskill, plus an integrative
/// pass, all inside the run's window.
fn grade_run(started_at: &str, map: &SkillMap) -> RunGrade {
    let started = date::parse_rfc3339_secs(started_at);
    let in_run = |entry: &Evidence| -> bool {
        entry.result == Some(EvidenceResult::Pass)
            && started.is_none_or(|start| entry.at_secs().is_none_or(|at| at >= start))
    };
    let mut missing = Vec::new();
    for subskill in &map.subskills {
        let passed = subskill
            .evidence
            .iter()
            .any(|entry| entry.kind == EvidenceKind::Assessment && in_run(entry));
        if !passed {
            missing.push(LevelGap {
                subskill: subskill.id.clone(),
                name: subskill.name.clone(),
                level: subskill.level,
                target: map.target_level,
            });
        }
    }
    let integrative = map.subskills.iter().any(|subskill| {
        subskill
            .evidence
            .iter()
            .any(|entry| entry.is_integrative() && in_run(entry))
    });
    RunGrade {
        missing,
        integrative,
    }
}
