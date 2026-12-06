//! Larry Learn's **lesson panel**: the skill map, the plan's dependency graph and the spaced
//! reviews that are due, drawn beside the session timeline in the opencode-rune panel system.
//!
//! The panel is the visual counterpart of the socratic doctrine's ASCII map
//! ([`SkillMap::render_ascii`](larry_library::SkillMap::render_ascii)): one row per subskill with a
//! five-segment level meter, the level's own words (`0 unaware … 5 can teach it`), the
//! `<- current focus` marker, and a due badge; a row's evidence trail (kind, pass/partial/fail,
//! prompted or unprompted recall, the tutor's note, the day) and its still-open misconceptions open
//! in a card. The header carries the objective, the phase badge, the overall percentage and the
//! target level, and a segmented control switches between the map, the plan and the reviews.
//!
//! # Shape
//!
//! * [`state::LessonPanelState`] is the panel's explicit state machine: one enum,
//!   `step(&mut state, LessonEvent) -> Effects`, no flags. A data change is diffed inside `step`,
//!   so a level that moved starts exactly one [`state::LevelFx`] (a raise, or a review failure's
//!   drop) and the view only draws it.
//! * [`host::LessonHost`] is the object-safe boundary. Views read through `&dyn LessonHost`; a press
//!   steps the machine with [`host::dispatch`], and the [`host::LessonIntent`]s it returns
//!   (`AskForReview`, `FocusSubskill`, `StartFinalAssessment`, `OpenEvidence`) go back to the host.
//! * [`dag`] lays the plan out in pure Rust (longest-path layers, barycentre ordering, cubic edges)
//!   and [`view::plan`] draws it fitted to the pane, with a compact list for a narrow panel.
//!
//! # What it never does
//!
//! It does not write: `larry-library` owns the files, and `larry-mcp`'s `learn_*` tools write
//! them. It does not cue an open question either: with [`model::LessonData::question_open`] set,
//! no row is emphasised and no focus marker shows (docs/larry/SOCRATIC.md §3.4).
//!
//! Built on `opencode-ui` and `rune-kit` only, in light and dark themes; no cross-feature
//! dependency.

#![forbid(unsafe_code)]

pub mod dag;
pub mod host;
pub mod model;
pub mod state;
pub mod view;

pub use host::{LessonHost, LessonIntent, ObjectiveView, dispatch, wake_after};
pub use model::{
    LessonData, Misconception, SkillNode, SkillRow, TrailEntry, TrailKind, TrailResult,
};
pub use state::{
    Effects, FxKind, LessonEvent, LessonPanelState, LevelFx, Popover, Ready, Tab, step,
};
pub use view::{panel, skillmap};
