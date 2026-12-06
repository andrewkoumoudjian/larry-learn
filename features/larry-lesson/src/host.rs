//! The boundary between the panel and its host: object-safe reads, and intents the panel asks
//! the host to perform.
//!
//! Views take `&dyn LessonHost` and never mutate it: a press event steps the machine with
//! [`dispatch`], which hands the resulting [`LessonIntent`]s back to the host. That keeps a view
//! a pure function of the state it draws (Tier 2 feature rules, ARCHITECTURE.md).

use crate::state::{Effects, LessonEvent, LessonPanelState, step};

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
