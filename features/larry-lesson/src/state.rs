//! The lesson panel's explicit state machine: one enum, one `step`, and effects handed back to
//! the caller (AGENTS.md, "Explicit state machines").
//!
//! Every change to what the panel shows arrives as a [`LessonEvent`]. Data changes are diffed
//! here, not in the view, so a raised or lowered level starts its animation exactly once:
//! [`LevelFx`] carries which subskill moved, which way, and when, and [`AnimationTick`] retires it.
//!
//! [`AnimationTick`]: LessonEvent::AnimationTick

use crate::host::LessonIntent;
use crate::model::LessonData;

/// Which of the panel's three views the segmented header selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    /// The skill map, full size (the panel's home).
    #[default]
    SkillMap,
    /// The plan's dependency graph.
    Plan,
    /// Subskills whose spaced review is due.
    Reviews,
}

impl Tab {
    /// The header's labels, in order.
    pub const ALL: [Tab; 3] = [Tab::SkillMap, Tab::Plan, Tab::Reviews];

    /// A segment's word. Short enough for a 240 pt panel.
    pub fn label(self) -> &'static str {
        match self {
            Self::SkillMap => "Skill map",
            Self::Plan => "Plan",
            Self::Reviews => "Reviews",
        }
    }

    /// A segment's word in a narrow pane.
    pub fn short_label(self) -> &'static str {
        match self {
            Self::SkillMap => "Map",
            Self::Plan => "Plan",
            Self::Reviews => "Due",
        }
    }

    /// The tab's index in [`Self::ALL`].
    pub fn index(self) -> usize {
        match self {
            Self::SkillMap => 0,
            Self::Plan => 1,
            Self::Reviews => 2,
        }
    }

    /// A tab from its index, for the segmented control's callback.
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}

/// The evidence popover: closed, previewed under the pointer, or pinned by a press.
///
/// Two open states rather than a `pinned` flag: a preview closes when the pointer leaves,
/// a pinned card closes only when dismissed, and each state carries exactly that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Popover {
    Closed,
    /// Open because the pointer is on the row; leaving it closes.
    Preview {
        subskill: String,
    },
    /// Opened by a press; it stays until dismissed or another row is pinned.
    Pinned {
        subskill: String,
    },
}

impl Popover {
    /// The subskill the card is about, if it is open.
    pub fn subskill(&self) -> Option<&str> {
        match self {
            Self::Closed => None,
            Self::Preview { subskill } | Self::Pinned { subskill } => Some(subskill),
        }
    }

    /// Whether a press on `subskill` would open or close the card.
    pub fn is_pinned_to(&self, subskill: &str) -> bool {
        matches!(self, Self::Pinned { subskill: pinned } if pinned == subskill)
    }
}

/// Which way a level moved, for its animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxKind {
    /// A level was earned: a warm wash, and the newest segment lights.
    Raise,
    /// A spaced review failed and lowered the level (SOCRATIC.md §3.2): a dry red edge, no bounce.
    Drop,
}

/// A level change being drawn, with when it started.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelFx {
    pub subskill: String,
    pub kind: FxKind,
    /// Seconds on the panel's clock when the change arrived.
    pub at: f64,
}

/// How long a raise and a drop are drawn, in seconds.
pub const RAISE_SECS: f64 = 0.9;
pub const DROP_SECS: f64 = 1.2;

impl LevelFx {
    /// 0 at the moment of the change, 1 when the animation is over.
    pub fn progress(&self, now: f64) -> f32 {
        let secs = match self.kind {
            FxKind::Raise => RAISE_SECS,
            FxKind::Drop => DROP_SECS,
        };
        (((now - self.at) / secs).clamp(0.0, 1.0)) as f32
    }

    /// Seconds until it is over, from `now`.
    pub fn remaining(&self, now: f64) -> f64 {
        let secs = match self.kind {
            FxKind::Raise => RAISE_SECS,
            FxKind::Drop => DROP_SECS,
        };
        (self.at + secs - now).max(0.0)
    }
}

/// The panel with a map to show.
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    pub tab: Tab,
    pub data: LessonData,
    pub popover: Popover,
    /// Level changes still being drawn, oldest first.
    pub fx: Vec<LevelFx>,
    /// The panel's clock: the last tick or data event, for animation progress.
    pub now: f64,
    /// When mastery began, so its one restrained entrance plays once.
    pub mastered_at: Option<f64>,
}

impl Ready {
    fn new(data: LessonData, now: f64) -> Self {
        let mastered_at = data.view.mastered.then_some(now);
        Self {
            tab: Tab::SkillMap,
            data,
            popover: Popover::Closed,
            fx: Vec::new(),
            now,
            mastered_at,
        }
    }

    /// The level change being drawn for `subskill`, if any.
    pub fn fx_for(&self, subskill: &str) -> Option<&LevelFx> {
        self.fx.iter().find(|fx| fx.subskill == subskill)
    }

    /// Whether any animation is running (the caller should keep ticking).
    pub fn animating(&self) -> bool {
        !self.fx.is_empty()
    }
}

/// The lesson panel: no map yet, or a map with its plan and reviews.
///
/// A state enum rather than `data: Option<_>` plus `popover: Option<_>` flags: the empty state
/// has no tab, popover or animation to be in, so it carries none.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum LessonPanelState {
    /// Placement has not built a map for this objective yet.
    #[default]
    Empty,
    /// The map (and usually the plan) is on disk.
    Ready(Box<Ready>),
}

impl LessonPanelState {
    /// The panel with a map showing.
    pub fn ready(data: LessonData, now: f64) -> Self {
        Self::Ready(Box::new(Ready::new(data, now)))
    }

    /// The shown data, if there is any.
    pub fn data(&self) -> Option<&LessonData> {
        match self {
            Self::Empty => None,
            Self::Ready(ready) => Some(&ready.data),
        }
    }

    /// The shown data mutably.
    pub fn data_mut(&mut self) -> Option<&mut LessonData> {
        match self {
            Self::Empty => None,
            Self::Ready(ready) => Some(&mut ready.data),
        }
    }

    /// The tab in view; the empty state has no header to select one.
    pub fn tab(&self) -> Tab {
        match self {
            Self::Empty => Tab::SkillMap,
            Self::Ready(ready) => ready.tab,
        }
    }

    /// The open popover, if any.
    pub fn popover(&self) -> Option<&str> {
        match self {
            Self::Empty => None,
            Self::Ready(ready) => ready.popover.subskill(),
        }
    }

    /// The last clock the panel saw.
    pub fn now(&self) -> f64 {
        match self {
            Self::Empty => 0.0,
            Self::Ready(ready) => ready.now,
        }
    }

    /// The panel with a map showing, if it has one.
    pub fn ready_state(&self) -> Option<&Ready> {
        match self {
            Self::Empty => None,
            Self::Ready(ready) => Some(ready),
        }
    }

    /// Whether the panel's own animation wants another frame.
    pub fn animating(&self) -> bool {
        self.ready_state().is_some_and(Ready::animating)
    }
}

/// The panel's inputs. Everything the panel does starts here.
///
/// A one-shot value: an event is built, stepped and dropped, so the size `LessonData` gives
/// `DataChanged` costs nothing to carry. (Clippy's `large_enum_variant` measures what is never
/// stored.)
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum LessonEvent {
    /// The library's files changed (or were first read): `None` means there is no map yet.
    DataChanged {
        data: Option<LessonData>,
        /// The panel's clock at the change, so a raise starts where the reader is.
        now: f64,
    },
    /// The header's segmented control picked a view.
    SelectTab(Tab),
    /// The pointer entered (`over`) or left a subskill row.
    HoverSubskill { subskill: String, over: bool },
    /// A row was pressed: pin or unpin its evidence card.
    PressSubskill { subskill: String },
    /// Escape, or a press outside: close the card.
    DismissPopover,
    /// A frame's clock: retires finished level animations.
    AnimationTick { now: f64 },
    /// *Focus here* on a row: the learner steers where the sitting starts.
    FocusSubskill { subskill: String },
    /// *Review* on a due row.
    AskReview { subskill: String },
    /// *Start final assessment* in the mastery state.
    StartFinalAssessment,
}

/// What the caller must do after a step: draw, run intents, or come back for the next frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effects {
    /// The panel's pixels changed: rebuild the view. A host whose runtime caches its tree
    /// schedules the frame itself (return `true` from its poll, or invalidate the runtime);
    /// drawing again from the same tree shows the old frame.
    pub redraw: bool,
    /// The host's work, in order.
    pub intents: Vec<LessonIntent>,
    /// Ask for a frame this many seconds from now, while a level animation runs.
    pub wake_after: Option<f64>,
}

impl Effects {
    /// Nothing to do.
    pub const NONE: Self = Self {
        redraw: false,
        intents: Vec::new(),
        wake_after: None,
    };

    fn redraw() -> Self {
        Self {
            redraw: true,
            ..Self::NONE
        }
    }

    fn intent(intent: LessonIntent) -> Self {
        Self {
            intents: vec![intent],
            ..Self::NONE
        }
    }
}

/// The one transition function: `(state, event) -> effects`.
pub fn step(state: &mut LessonPanelState, event: LessonEvent) -> Effects {
    match event {
        LessonEvent::DataChanged { data, now } => data_changed(state, data, now),
        LessonEvent::SelectTab(tab) => select_tab(state, tab),
        LessonEvent::HoverSubskill { subskill, over } => hover(state, &subskill, over),
        LessonEvent::PressSubskill { subskill } => press(state, &subskill),
        LessonEvent::DismissPopover => dismiss(state),
        LessonEvent::AnimationTick { now } => tick(state, now),
        LessonEvent::FocusSubskill { subskill } => {
            Effects::intent(LessonIntent::FocusSubskill { subskill })
        }
        LessonEvent::AskReview { subskill } => {
            Effects::intent(LessonIntent::AskForReview { subskill })
        }
        LessonEvent::StartFinalAssessment => Effects::intent(LessonIntent::StartFinalAssessment),
    }
}

fn data_changed(state: &mut LessonPanelState, data: Option<LessonData>, now: f64) -> Effects {
    let Some(data) = data else {
        let changed = !matches!(state, LessonPanelState::Empty);
        *state = LessonPanelState::Empty;
        return Effects {
            redraw: changed,
            ..Effects::NONE
        };
    };
    let carried: Option<&Ready> = match state {
        LessonPanelState::Empty => None,
        LessonPanelState::Ready(ready) => Some(&*ready),
    };
    let (tab, popover, fx) = match carried {
        Some(ready) => (
            ready.tab,
            keep_popover(&ready.popover, &data),
            changed_levels(&ready.data, &data, now),
        ),
        None => (Tab::SkillMap, Popover::Closed, Vec::new()),
    };
    let was_mastered = carried.is_some_and(|ready| ready.data.view.mastered);
    let master_began = data.view.mastered && !was_mastered;
    let carried_mastery = carried.and_then(|ready| ready.mastered_at);
    *state = LessonPanelState::Ready(Box::new(Ready {
        tab,
        mastered_at: if master_began {
            Some(now)
        } else if data.view.mastered {
            carried_mastery.or(Some(now))
        } else {
            None
        },
        popover,
        fx,
        now,
        data,
    }));
    Effects::redraw()
}

/// A popover whose subskill is gone closes; one still in the map stays open.
fn keep_popover(popover: &Popover, data: &LessonData) -> Popover {
    match popover.subskill() {
        Some(subskill) if data.node(subskill).is_some() => popover.clone(),
        _ => Popover::Closed,
    }
}

/// The level moves between two reads of the map, newest last.
///
/// This is where a raise is earned as an animation: only a real level change starts one, and a
/// subskill appearing or disappearing from the map does not (a placement builds levels; it does
/// not raise them).
fn changed_levels(old: &LessonData, new: &LessonData, now: f64) -> Vec<LevelFx> {
    let mut fx = Vec::new();
    for row in &new.view.rows {
        let Some(before) = old.node(&row.node.id) else {
            continue;
        };
        let kind = match row.node.level.cmp(&before.level) {
            std::cmp::Ordering::Greater => FxKind::Raise,
            std::cmp::Ordering::Less => FxKind::Drop,
            std::cmp::Ordering::Equal => continue,
        };
        fx.push(LevelFx {
            subskill: row.node.id.clone(),
            kind,
            at: now,
        });
    }
    fx
}

fn select_tab(state: &mut LessonPanelState, tab: Tab) -> Effects {
    let LessonPanelState::Ready(ready) = state else {
        return Effects::NONE;
    };
    if ready.tab == tab {
        return Effects::NONE;
    }
    ready.tab = tab;
    // The evidence card is anchored to a row of the map, so it cannot outlive the map's tab.
    ready.popover = Popover::Closed;
    Effects::redraw()
}

fn hover(state: &mut LessonPanelState, subskill: &str, over: bool) -> Effects {
    let LessonPanelState::Ready(ready) = state else {
        return Effects::NONE;
    };
    if ready.tab != Tab::SkillMap {
        return Effects::NONE;
    }
    // A preview closes on its own row's leave only: moving between rows delivers the leave and
    // the enter in either order, and a pinned card ignores both.
    if over {
        if ready.popover.is_pinned_to(subskill) {
            return Effects::NONE;
        }
        ready.popover = Popover::Preview {
            subskill: subskill.to_owned(),
        };
        return Effects::redraw();
    }
    if matches!(&ready.popover, Popover::Preview { subskill: open } if open == subskill) {
        ready.popover = Popover::Closed;
        return Effects::redraw();
    }
    Effects::NONE
}

fn press(state: &mut LessonPanelState, subskill: &str) -> Effects {
    let LessonPanelState::Ready(ready) = state else {
        return Effects::NONE;
    };
    if ready.tab != Tab::SkillMap {
        return Effects::NONE;
    }
    ready.popover = if ready.popover.is_pinned_to(subskill) {
        Popover::Closed
    } else {
        Popover::Pinned {
            subskill: subskill.to_owned(),
        }
    };
    Effects::redraw()
}

fn dismiss(state: &mut LessonPanelState) -> Effects {
    let LessonPanelState::Ready(ready) = state else {
        return Effects::NONE;
    };
    if ready.popover == Popover::Closed {
        return Effects::NONE;
    }
    ready.popover = Popover::Closed;
    Effects::redraw()
}

fn tick(state: &mut LessonPanelState, now: f64) -> Effects {
    let LessonPanelState::Ready(ready) = state else {
        return Effects::NONE;
    };
    ready.now = now;
    let was_animating = !ready.fx.is_empty();
    ready.fx.retain(|fx| fx.remaining(now) > 0.0);
    let wake_after = ready
        .fx
        .iter()
        .map(|fx| fx.remaining(now))
        .fold(None, |soonest: Option<f64>, left| {
            Some(soonest.map_or(left, |soon: f64| soon.min(left)))
        });
    Effects {
        redraw: was_animating,
        intents: Vec::new(),
        wake_after,
    }
}
