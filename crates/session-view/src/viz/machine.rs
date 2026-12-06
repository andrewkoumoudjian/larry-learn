//! The visual's own state machine: a fence compiles once, animates while it is on screen and the
//! reader allows motion, and rests on its last frame otherwise (`docs/larry/VIZ.md` §3).
//!
//! One [`VizState`] whose variants carry only what is true in them, one [`step`] that returns the
//! work to do instead of doing it. Frame ticks arrive as events; nothing here polls, draws or
//! touches the host.

use super::VizError;
use super::VizScript;

/// Where one fence's script is.
pub enum VizState {
    /// The source is known, its script is not (the first frame, or a recompile).
    Compiling,
    /// Running on the frame clock: on screen, and motion is allowed.
    Live {
        script: Box<dyn VizScript>,
        /// The frame clock its last frame saw, which its final frame keeps.
        now: f64,
    },
    /// Off screen or under reduced motion: it keeps the script, and the frame it last drew.
    Paused {
        script: Box<dyn VizScript>,
        now: f64,
    },
    /// It can't draw: the errors are the source's, with the fence's line numbers.
    Failed { errors: Vec<VizError> },
}

impl VizState {
    /// The script this fence holds, if it has one yet.
    pub fn script(&self) -> Option<&dyn VizScript> {
        match self {
            VizState::Live { script, .. } | VizState::Paused { script, .. } => Some(script.as_ref()),
            VizState::Compiling | VizState::Failed { .. } => None,
        }
    }

    /// The frame clock this fence draws at: its last frame, for a paused one too.
    pub fn now(&self) -> f64 {
        match self {
            VizState::Live { now, .. } | VizState::Paused { now, .. } => *now,
            VizState::Compiling | VizState::Failed { .. } => 0.0,
        }
    }

    /// The errors that stopped it, if any.
    pub fn errors(&self) -> Option<&[VizError]> {
        match self {
            VizState::Failed { errors } => Some(errors),
            _ => None,
        }
    }

    /// Whether it still runs on the frame clock.
    pub fn live(&self) -> bool {
        matches!(self, VizState::Live { .. })
    }
}

/// What happens to a fence.
pub enum VizEvent {
    /// The compile finished: one script, or the errors its source has.
    Compiled(Result<Box<dyn VizScript>, Vec<VizError>>),
    /// A poll found the script can't draw any more (a budget it went over, a prop it doesn't know).
    Broke(Vec<VizError>),
    /// Whether it may animate now: it is on screen and reduced motion is off. Both conditions are
    /// one input because either alone settles it the same way.
    Motion(bool),
    /// The frame clock: `now`, and whether `poll` at that frame ran the script.
    Ticked { now: f64, ran: bool },
}

/// What the caller does after [`step`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VizEffect {
    /// Poll the script on the coming frame.
    Poll,
    /// Draw it again: what it shows changed.
    Redraw,
    /// Leave it: the frame it drew stays, and nothing polls it.
    Rest,
}

/// Advances one fence by one event.
pub fn step(state: &mut VizState, event: VizEvent) -> VizEffect {
    match event {
        VizEvent::Compiled(Ok(script)) => {
            *state = VizState::Live { script, now: 0.0 };
            VizEffect::Poll
        }
        VizEvent::Compiled(Err(errors)) | VizEvent::Broke(errors) => {
            *state = VizState::Failed { errors };
            VizEffect::Redraw
        }
        VizEvent::Motion(motion) => settle(state, motion, None),
        VizEvent::Ticked { now, ran } => settle(state, false, Some((now, ran))),
    }
}

/// The animation side: `motion` says whether it may run now, `tick` is this frame's clock reading.
///
/// A frame tick only moves a live fence's clock (and asks for the redraw a script that ran needs);
/// coming into motion wakes a paused one, and leaving it rests a live one on its last frame.
fn settle(state: &mut VizState, motion: bool, tick: Option<(f64, bool)>) -> VizEffect {
    let current = std::mem::replace(state, VizState::Compiling);
    let (next, effect) = match (current, motion, tick) {
        (VizState::Live { script, now: _ }, _, Some((now, ran))) => (
            VizState::Live { script, now },
            if ran { VizEffect::Redraw } else { VizEffect::Rest },
        ),
        (VizState::Live { script, now }, true, None) => (VizState::Live { script, now }, VizEffect::Poll),
        (VizState::Live { script, now }, false, None) => (VizState::Paused { script, now }, VizEffect::Rest),
        (VizState::Paused { script, now }, true, None) => (VizState::Live { script, now }, VizEffect::Poll),
        (paused @ VizState::Paused { .. }, _, None) => (paused, VizEffect::Rest),
        (other, ..) => (other, VizEffect::Rest),
    };
    *state = next;
    effect
}
