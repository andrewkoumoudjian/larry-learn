//! The boundary between the panel and its host: object-safe reads, and intents the panel asks
//! the host to perform.
//!
//! Views take `&dyn LessonHost` and never mutate it: a press event steps the machine with
//! [`dispatch`], which hands the resulting [`LessonIntent`]s back to the host. That keeps a view
//! a pure function of the state it draws (Tier 2 feature rules, ARCHITECTURE.md).

use larry_library::SourceTarget;

use crate::indexing::IndexState;
use crate::knowledge::KnowledgeBase;
use crate::material::MaterialState;
use crate::sources::RowStage;
use crate::state::{Effects, LessonEvent, LessonPanelState, step};
use crate::view::curriculum::CurriculumState;
use crate::view::sources::SourcesState;

/// What the panel asks the host to do. The host owns the session, the question dock and the
/// library writers, so the panel only names the action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LessonIntent {
    /// The learner pressed *Review* on a due subskill: run an unannounced spaced re-test.
    AskForReview { subskill: String },
    /// The learner pressed *Focus here*: steer the sitting's start (SOCRATIC.md §3.4).
    FocusSubskill { subskill: String },
    /// The learner opened the evidence card for a subskill (for hosts that keep a detail page).
    OpenEvidence { subskill: String },
    /// The learner started the final mixed assessment from the mastery state.
    StartFinalAssessment,
}

impl LessonIntent {
    /// The subskill the intent is about, when it is about one.
    pub fn subskill(&self) -> Option<&str> {
        match self {
            Self::AskForReview { subskill }
            | Self::FocusSubskill { subskill }
            | Self::OpenEvidence { subskill } => Some(subskill),
            Self::StartFinalAssessment => None,
        }
    }
}

/// The panel's tabs, in the strip's order: the lesson itself, then the whole course, then the
/// materials it all came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// The skill map and the plan of the objective beside the timeline.
    #[default]
    Lesson,
    /// The whole course: its header, every unit, every objective, the curriculum and progress.
    Curriculum,
    /// Everything the learner provided, and what the index made of it.
    Sources,
}

impl Tab {
    /// The tab a strip id names: `lesson`, `curriculum`, `sources`; anything else is the lesson.
    pub fn from_id(id: &str) -> Self {
        match id {
            "curriculum" => Self::Curriculum,
            "sources" => Self::Sources,
            _ => Self::Lesson,
        }
    }

    /// The tab's id, as the provider's `PanelTabDesc` list writes it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Lesson => "lesson",
            Self::Curriculum => "curriculum",
            Self::Sources => "sources",
        }
    }

    /// The tab's title in the strip.
    pub fn title(self) -> &'static str {
        match self {
            Self::Lesson => "Lesson",
            Self::Curriculum => "Curriculum",
            Self::Sources => "Sources",
        }
    }
}

/// The objective the panel sits beside: what the header reads.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ObjectiveView {
    /// The objective's title, from `objective.json`.
    pub title: String,
    /// The sitting's mode, from the mode picker: "Learn", "Review", "Practice", "Diagnose",
    /// "Assess", "Ask".
    pub mode: String,
}

/// What the panel reads and asks for. Object-safe: every view is built from `&dyn LessonHost`.
pub trait LessonHost {
    /// The panel's state.
    fn lesson(&self) -> &LessonPanelState;
    /// The panel's state, for stepping.
    fn lesson_mut(&mut self) -> &mut LessonPanelState;
    /// The objective beside the timeline.
    fn objective(&self) -> ObjectiveView;
    /// The pane's width in points, so the panel can fall back to its compact layouts and never
    /// read a hard-coded viewport.
    fn panel_width(&self) -> f32;
    /// The pane's height in points: the evidence popover caps its list to the room it has.
    fn panel_height(&self) -> f32;
    /// Take an intent. The panel calls this from [`dispatch`]; a host that keeps a queue pushes
    /// it there and runs it after the frame.
    fn request(&mut self, intent: LessonIntent);
    /// The Curriculum tab's state: what is shown, and which objectives are open.
    fn curriculum(&self) -> &CurriculumState;
    /// The Curriculum tab's state, for stepping.
    fn curriculum_mut(&mut self) -> &mut CurriculumState;
    /// The Sources tab's state: what is shown, and which outlines are open.
    fn sources_tab(&self) -> &SourcesState;
    /// The Sources tab's state, for stepping.
    fn sources_tab_mut(&mut self) -> &mut SourcesState;
    /// The subject's knowledge base as the host last read it: `None` until it has read one.
    ///
    /// The index is native-only (`crates/larry-kb`), so the host opens it read-only off the frame
    /// thread and caches the read by the subject's fingerprint; the panel only reads what it is
    /// given. A host with no index answers `None` and the tabs lose their chips, not their shape.
    fn knowledge(&self) -> Option<&KnowledgeBase> {
        None
    }
    /// Open a place in a source: `crates/larry-library/src/source_link.rs`'s target, in the source
    /// viewer (`surfaces/larry/sources.rs::open_source` in the app).
    fn open_source(&mut self, _target: SourceTarget) {}
    /// *Add material*: the shell opens a file picker and copies what it gets into the subject's
    /// `sources/`, where the indexer finds it on its next pass (`crate::indexing`). The panel asks;
    /// it never touches a file. A host that keeps [`MaterialState`](crate::material::MaterialState)
    /// steps it here with `crate::material::dispatch(self, MaterialEvent::Add)`.
    fn add_material(&mut self) {}
    /// Adding a material's state: the picker, and the copy landing.
    fn material(&self) -> &MaterialState {
        const IDLE: MaterialState = MaterialState::Idle;
        &IDLE
    }
    /// Indexing the subject's materials: the pass over `sources/`, and the worker's percentage
    /// (`crate::indexing`). A host with no indexer answers `Idle` and the rows show the index as
    /// the host last read it.
    fn index(&self) -> &IndexState {
        const IDLE: IndexState = IndexState::Idle;
        &IDLE
    }
    /// What `path`'s row says while the indexer is on it: the pass's own percentage, or the
    /// sentence after it gave up. A host may add the files it has just handed to the index but not
    /// yet read back, so a row never falls back to `not indexed` for a frame in between.
    fn index_row(&self, path: &str) -> Option<RowStage> {
        self.index().stage(path)
    }
    /// Adding a material's state, for stepping.
    fn material_mut(&mut self) -> &mut MaterialState;
    /// Show the host's picker for materials. The panel asks through
    /// [`MaterialEvent::Add`](crate::material::MaterialEvent); the answer comes back as
    /// `MaterialEvent::Picked { files }`, and a host that cannot open one now sends
    /// `MaterialEvent::Failed`.
    fn pick_materials(&mut self) {}
}

/// Step the host's panel for `event`, then run the intents the step produced.
///
/// The returned effects still carry `wake_after`, for a host that schedules its own frames.
pub fn dispatch<H: LessonHost + ?Sized>(host: &mut H, event: LessonEvent) -> Effects {
    let effects = step(host.lesson_mut(), event);
    for intent in &effects.intents {
        host.request(intent.clone());
    }
    effects
}

/// The panel's next frame deadline: a running level animation wants a tick, nothing else does.
pub fn wake_after(state: &LessonPanelState) -> Option<f64> {
    let ready = state.ready_state()?;
    ready
        .fx
        .iter()
        .map(|fx| fx.remaining(ready.now))
        .fold(None, |soonest: Option<f64>, left| {
            Some(soonest.map_or(left, |soon: f64| soon.min(left)))
        })
}
