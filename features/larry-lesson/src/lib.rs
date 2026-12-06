//! Larry Learn's **lesson panel**: the skill map and the plan, drawn beside the session timeline
//! in the opencode-rune panel system.
//!
//! It is built the way the file panel is (docs/larry/DESIGN.md §1): the map's rows are tree rows,
//! the panel's tabs are the strip's, the plan's rows are the agent todo list's
//! (`opencode_ui::plan_list`), and the evidence trail opens on the app's popover surface. One
//! accent — the current focus — and one ink for every level: the meter says how far a subskill
//! has come, and a number never repeats it.
//!
//! It is the visual counterpart of the socratic doctrine's ASCII map
//! ([`SkillMap::render_ascii`](larry_library::SkillMap::render_ascii)): the level as five
//! segments, `<- current focus` as the accent rail, and the level's own words in the meter's
//! tooltip (`0 unaware … 5 can teach it`).
//!
//! # Shape
//!
//! * [`state::LessonPanelState`] is the panel's explicit state machine: one enum,
//!   `step(&mut state, LessonEvent) -> Effects`, no flags. A data change is diffed inside `step`,
//!   so a level that moved starts exactly one [`state::LevelFx`] — a segment filling, or the one
//!   a failed review lost emptying — and the view only draws it.
//! * [`host::LessonHost`] is the object-safe boundary. Views read through `&dyn LessonHost`; a press
//!   steps the machine with [`host::dispatch`], and the [`host::LessonIntent`]s it returns
//!   (`AskForReview`, `FocusSubskill`, `StartFinalAssessment`, `OpenEvidence`) go back to the host.
//! * [`model`] turns `larry-library`'s files into rows: the level words, the due line, the trail,
//!   the misconceptions.
//!
//! # What it never does
//!
//! It does not write: `larry-library` owns the files, and `larry-mcp`'s `learn_*` tools write
//! them. It does not cue an open question either: with [`model::LessonData::question_open`] set,
//! no row carries the focus rail and no name takes the strong ink (docs/larry/SOCRATIC.md §3.4).
//!
//! Built on `opencode-ui`, `rune-kit` and rune's own theme, in light and dark; no cross-feature
//! dependency.

#![forbid(unsafe_code)]

pub mod curriculum;
pub mod host;
pub mod indexing;
pub mod knowledge;
pub mod material;
pub mod model;
pub mod sources;
pub mod state;
pub mod view;

pub use curriculum::{
    CourseHeader, CurriculumData, ExamCountdown, ObjectiveEntry, Step, StepState, UnitRow,
    UnitStatus, load as load_curriculum,
};
pub use host::{LessonHost, LessonIntent, ObjectiveView, Tab, dispatch, wake_after};
pub use knowledge::{
    AnchorKind, AnchorState, KbAnchor, KbAnchorTarget, KbOutline, KbSource, KnowledgeBase,
    OutlineNode, OutlineRow, Reference,
};
pub use indexing::{Failure, IndexEffects, IndexEvent, IndexState};
pub use material::{MaterialEffects, MaterialEvent, MaterialState, step as step_material};
pub use model::{
    LessonData, Misconception, SkillNode, SkillRow, TrailEntry, TrailKind, TrailResult,
};
pub use sources::{
    FileKind, RowStage, SourceEntry, SourcesData, load as load_sources,
};
pub use state::{Effects, FxKind, LessonEvent, LessonPanelState, LevelFx, Popover, Ready, step};
pub use material::dispatch as dispatch_material;
pub use view::curriculum::{CurriculumEvent, CurriculumState, dispatch as dispatch_curriculum};
pub use view::sources::{SourcesEvent, SourcesState, dispatch as dispatch_sources};
pub use view::{panel, panel_for, skillmap};
