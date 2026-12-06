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
//! Two fields go beyond the PLAN.md §3.1 JSON, both optional so a §3.1 file parses unchanged:
//! `evidence[].tags` (used for `"edge_case"`, which level 5 requires) and
//! `subskills[].last_level_change` (RFC 3339, which defines "after the last level change" — §3.1 has
//! no field that could mean it).

#![forbid(unsafe_code)]

pub mod curriculum;
pub mod date;
pub mod evidence;
pub mod fingerprint;
pub mod graph;
pub mod lesson;
pub mod library;
pub mod objective;
pub mod paths;
pub mod plan;
pub mod problem;
pub mod session;
pub mod skillmap;
pub mod subject;
pub mod templates;

mod error;

pub use curriculum::{ConceptRow, Curriculum, CurriculumRow, PlacementRow};
pub use error::{Error, Result};
pub use evidence::{
    EDGE_CASE_TAG, Evidence, EvidenceKind, EvidenceResult, LevelChange, Refusal, can_raise,
    review_interval,
};
pub use fingerprint::fingerprint;
pub use graph::{Chain, Graph, Proposition};
pub use lesson::LessonRecord;
pub use library::{Library, LibraryFile};
pub use objective::{Objective, ObjectiveMeta, ObjectiveStatus};
pub use plan::{NodeState, Plan, PlanNode};
pub use problem::{Problem, ProblemOutcome};
pub use session::SessionInfo;
pub use skillmap::{LEVEL_LABELS, SkillMap, Subskill, level_label};
pub use subject::{COLORS, ICONS, SourceRow, Sources, Subject, SubjectMeta};
