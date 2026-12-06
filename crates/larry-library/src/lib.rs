//! Larry Learn's library on disk: the read model and the writers for PLAN.md §3.
//!
//! ```text
//! <root>/learner-profile.md  library.json
//! <root>/<subject>/subject.json  AGENTS.md  curriculum/  objectives/<slug>/{objective.json,
//!                  skill-map.json, plan.json, lessons/, problems/}  sources/  graph/  sessions/
//! ```
//!
//! The crate is pure Rust and strictly headless: no UI, no async, no Rune. The UI polls
//! [`Subject::fingerprint`] and rereads what changed; `larry-mcp` calls the writers directly.
//!
//! Every write is atomic (temporary file in the same directory, then rename) and every read
//! tolerates a missing file, so a half-built library still opens.
//!
//! Everything the Socratic method needs is here: [`ask`] holds the question types the question dock
//! renders, [`evidence`] the level rules, [`phase`] the objective's lifecycle, [`state`] the
//! `LARRY-STATE v1` save-state block.
//!
//! [`import`] brings an existing learner's record in from LearnHarness or codex-learn: levels as a
//! starting estimate, every entry marked with its origin, and nothing already written overwritten.
//!
//! Fields that go beyond the PLAN.md §3.1 JSON are all optional, so a §3.1 file parses unchanged:
//! `evidence[].tags` (`edge_case`, `challenge_defended`, `integrative`, `revealed`),
//! `evidence[].question_id`/`seq`/`move`/`reason`, `evidence[].result` (absent on a `told` or
//! imported entry), `subskills[].last_level_change` (RFC 3339, which defines "after the last level
//! change" — §3.1 has no field that could mean it), `subskills[].misconceptions`,
//! `subskills[].memory` (the FSRS memory state, absent until something is graded), `ask_seq`, and
//! `objective.json`'s `phase` and `diagnostic_skipped`.

#![forbid(unsafe_code)]

pub mod annotations;
pub mod ask;
pub mod course;
pub mod curriculum;
pub mod date;
pub mod evidence;
pub mod fingerprint;
pub mod graph;
pub mod import;
// The clock-injected writers (`SkillMap::*_at`); a module of their own so the level rules stay in
// `skillmap.rs` and both stay readable.
mod history;
pub mod lesson;
pub mod library;
pub mod memory;
pub mod objective;
pub mod paths;
pub mod phase;
pub mod plan;
pub mod problem;
pub mod session;
pub mod sitting;
pub mod skillmap;
pub mod source_link;
pub mod state;
pub mod subject;
pub mod templates;

mod error;

pub use annotations::{
    Annotation, AnnotationKind, Annotations, Author, InkColor, Stroke,
};
pub use ask::{
    Answer, AskKind, AskOutcome, ChoiceOption, MAY_EXPLAIN_AFTER, Move, Question, QuestionView,
    Reference,
};
pub use curriculum::{ConceptRow, Curriculum, CurriculumRow, PlacementRow};
pub use source_link::SourceTarget;
pub use error::{Error, Result};
pub use evidence::{
    CHALLENGE_DEFENDED_TAG, EDGE_CASE_TAG, Evidence, EvidenceKind, EvidenceResult, ExplainReason,
    INTEGRATIVE_TAG, LevelChange, REVEALED_TAG, Refusal, can_raise, is_spaced, last_told_seq,
    review_interval,
};
pub use fingerprint::fingerprint;
pub use graph::{Chain, Graph, Proposition};
pub use import::{ImportReport, Imported, Skipped, Source};
pub use lesson::LessonRecord;
pub use library::{Library, LibraryFile};
pub use memory::{CardState, DESIRED_RETENTION, Memory, ReviewRating, replay};
pub use objective::{Objective, ObjectiveMeta, ObjectiveStatus};
pub use phase::{LevelGap, Phase, PhaseEffect, PhaseEvent, PhaseRefusal, step, step_at};
pub use plan::{NodeState, Plan, PlanNode};
pub use problem::{Problem, ProblemOutcome};
pub use session::{SessionInfo, read_session};
pub use skillmap::{
    GradeOutcome, Grading, LEVEL_LABELS, Misconception, Placement, SkillMap, Subskill, level_label,
};
pub use state::{ImportedState, STATE_HEADER, export_state, import_state, render_state};
pub use subject::{COLORS, ICONS, SourceRow, Sources, Subject, SubjectMeta};
pub use course::{
    CodeMode, Course, CourseMethod, Deadline, DeadlineFeasibility, DeadlineKind, Feasibility,
    ProviderModel, QuizStyle, Roles, SubjectProfile, Verdict, feasibility,
};
pub use sitting::{
    Sitting, SittingEffect, SittingEvent, SittingMode, SittingOutcome, SittingRecord, SittingState,
    WrapReason, placement_probe, prereqs_unplaced, warmup,
};
