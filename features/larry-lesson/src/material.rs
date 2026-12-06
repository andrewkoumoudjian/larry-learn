//! Adding a material: the explicit machine behind the Sources tab's *Add material* row.
//!
//! A press asks the host to pick files, and the host copies them into the subject's `sources/`.
//! Each of those is a state here, so the row can say what is happening without a `busy` flag
//! beside a `failed` flag: [`MaterialState`] carries how many files were chosen while they copy,
//! and the one sentence only when something went wrong.
//!
//! The panel never touches a file. [`step`] returns [`MaterialEffects`] — draw again, and ask the
//! host to show its picker — and the copied files need no event after [`MaterialEvent::Copied`]:
//! the indexer finds them on its own next pass over the folder (`crate::indexing`), the same pass
//! that finds a material the learner dropped in by hand.

use crate::host::LessonHost;

/// Adding a material, as the tab's state machine.
///
/// `Copying` carries how many files were chosen so the row can say `Adding…` and the header
/// `copying 2 files`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MaterialState {
    /// Nothing being added.
    #[default]
    Idle,
    /// The host's picker is open.
    Picking,
    /// The chosen files are being copied into `sources/`.
    Copying {
        /// How many files the picker returned.
        files: usize,
    },
    /// Something stopped: a picker that could not show, or a copy that failed.
    Failed {
        /// The one sentence the tab shows.
        message: String,
    },
}

impl MaterialState {
    /// Whether the host should show its picker this frame.
    pub fn wants_picker(&self) -> bool {
        matches!(self, Self::Picking)
    }

    /// The sentence a failed add shows, if it failed.
    pub fn failure(&self) -> Option<&str> {
        match self {
            Self::Failed { message } => Some(message),
            Self::Idle | Self::Picking | Self::Copying { .. } => None,
        }
    }

    /// `copying 1 file`, for the section's weak count.
    pub fn summary(&self) -> Option<String> {
        match self {
            Self::Copying { files } => Some(match files {
                1 => "copying 1 file".to_owned(),
                files => format!("copying {files} files"),
            }),
            Self::Idle | Self::Picking | Self::Failed { .. } => None,
        }
    }
}

/// What the tab is asked to do about materials.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaterialEvent {
    /// *Add material* was pressed.
    Add,
    /// The picker closed: how many files it returned (0 when the learner cancelled).
    Picked {
        /// Chosen files.
        files: usize,
    },
    /// The copies landed, and the indexer will find them on its next pass.
    Copied,
    /// Nothing could be added, with the sentence to show.
    Failed {
        /// Why.
        message: String,
    },
    /// The failure was dismissed.
    Dismiss,
}

/// What the caller must do after a step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialEffects {
    /// The tab's rows changed: draw again.
    pub redraw: bool,
    /// Show the host's file picker (bar the native dialog, which the host owns).
    pub pick: bool,
}

impl MaterialEffects {
    /// Nothing to do.
    pub const NONE: Self = Self {
        redraw: false,
        pick: false,
    };

    fn redraw() -> Self {
        Self {
            redraw: true,
            pick: false,
        }
    }
}

/// The one transition: `(state, event) -> effects`.
pub fn step(state: &mut MaterialState, event: MaterialEvent) -> MaterialEffects {
    match event {
        MaterialEvent::Add => add(state),
        MaterialEvent::Picked { files } => picked(state, files),
        MaterialEvent::Copied => copied(state),
        MaterialEvent::Failed { message } => {
            *state = MaterialState::Failed { message };
            MaterialEffects::redraw()
        }
        MaterialEvent::Dismiss => {
            if matches!(state, MaterialState::Failed { .. }) {
                *state = MaterialState::Idle;
                return MaterialEffects::redraw();
            }
            MaterialEffects::NONE
        }
    }
}

/// Step the tab for `event`: the machine's state, and the host's picker when it asks for one.
pub fn dispatch<H: LessonHost + ?Sized>(host: &mut H, event: MaterialEvent) -> MaterialEffects {
    let effects = step(host.material_mut(), event);
    if effects.pick {
        host.pick_materials();
    }
    effects
}

fn add(state: &mut MaterialState) -> MaterialEffects {
    // A second press while the picker is up would be a second dialog: the runtime refuses those.
    if !matches!(state, MaterialState::Idle | MaterialState::Failed { .. }) {
        return MaterialEffects::NONE;
    }
    *state = MaterialState::Picking;
    MaterialEffects {
        redraw: true,
        pick: true,
    }
}

fn picked(state: &mut MaterialState, files: usize) -> MaterialEffects {
    if !matches!(state, MaterialState::Picking) {
        return MaterialEffects::NONE;
    }
    *state = if files == 0 {
        MaterialState::Idle
    } else {
        MaterialState::Copying { files }
    };
    MaterialEffects::redraw()
}

fn copied(state: &mut MaterialState) -> MaterialEffects {
    if !matches!(state, MaterialState::Copying { .. }) {
        return MaterialEffects::NONE;
    }
    // The rows say the rest: the copy moved the subject's fingerprint, so the panel reads
    // `sources/` again and the new file is a row the indexer is already on.
    *state = MaterialState::Idle;
    MaterialEffects::redraw()
}
