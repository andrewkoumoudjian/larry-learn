//! Adding a material: the explicit machine behind the Sources tab's *Add material* row.
//!
//! A press asks the host to pick files, the host copies them into the subject's `sources/`, and
//! the indexer reads them in the background. Each of those is a state here, so the row can say
//! what is happening without a `busy` flag beside a `failed` flag: [`MaterialState`] carries the
//! jobs while they run and the one sentence only when something went wrong.
//!
//! The panel never touches a file. [`step`] returns [`MaterialEffects`] — draw again, and ask the
//! host to show its picker — and the host's own poll feeds the indexer's progress back in as
//! [`MaterialEvent::Progress`] (`larry-mcp`'s `Sources::job`, once a second).

use crate::host::LessonHost;

/// How one ingest job ended, or that it is still running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobOutcome {
    /// Still indexing.
    Running,
    /// The index has it.
    Done,
    /// It failed, with the one line the row shows.
    Failed {
        /// Why, as the indexer words it.
        message: String,
    },
}

impl JobOutcome {
    /// Whether the job has stopped, however it ended.
    pub fn settled(&self) -> bool {
        !matches!(self, Self::Running)
    }
}

/// One file on its way into the subject's `sources/` and through the indexer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialJob {
    /// The ingest job's id (`larry-mcp`'s `Sources::job`), empty for a file this build copies
    /// without indexing (only PDFs are indexed today).
    pub id: String,
    /// The file's path relative to `sources/`: the row it belongs to.
    pub path: String,
    /// The phase the indexer reports (`queued`, `extracting text`, `174 chunks in the index`).
    pub stage: String,
    /// How it ended, or that it is running.
    pub outcome: JobOutcome,
}

/// What one material's row says while it is being added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowStage {
    /// The picker is open, or the files are being copied.
    Preparing,
    /// The indexer is on it, with its own word for where it is.
    Indexing(String),
    /// It failed, with the one line the row shows in the danger ink.
    Failed(String),
}

/// Adding a material, as the tab's state machine.
///
/// `Copying` carries how many files were chosen so the row can say `Copying 2 files`; `Indexing`
/// carries every job so a failure lands on the right row and a finished one stops the poll.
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
    /// The indexer is reading them.
    Indexing {
        /// Every job, in the order they started.
        jobs: Vec<MaterialJob>,
    },
    /// Something stopped: a picker that could not show, a copy that failed, or every job failing.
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

    /// Whether the poll has work: a copy still landing, or a job still running.
    pub fn busy(&self) -> bool {
        match self {
            Self::Copying { .. } => true,
            Self::Indexing { jobs } => jobs.iter().any(|job| !job.outcome.settled()),
            Self::Idle | Self::Picking | Self::Failed { .. } => false,
        }
    }

    /// The index jobs still being watched, if any.
    pub fn jobs(&self) -> &[MaterialJob] {
        match self {
            Self::Indexing { jobs } => jobs,
            Self::Idle | Self::Picking | Self::Copying { .. } | Self::Failed { .. } => &[],
        }
    }

    /// What `path`'s row says about this material, when it is one being added.
    pub fn row_stage(&self, path: &str) -> Option<RowStage> {
        match self {
            Self::Copying { .. } => Some(RowStage::Preparing),
            Self::Indexing { jobs } => jobs.iter().find(|job| job.path == path).map(|job| match &job.outcome {
                JobOutcome::Running => RowStage::Indexing(job.stage.clone()),
                JobOutcome::Done => RowStage::Indexing(if job.stage.is_empty() { "indexed".to_owned() } else { job.stage.clone() }),
                JobOutcome::Failed { message } => RowStage::Failed(message.clone()),
            }),
            Self::Idle | Self::Picking | Self::Failed { .. } => None,
        }
    }

    /// The sentence a failed add shows, if it failed.
    pub fn failure(&self) -> Option<&str> {
        match self {
            Self::Failed { message } => Some(message),
            Self::Idle | Self::Picking | Self::Copying { .. } | Self::Indexing { .. } => None,
        }
    }

    /// `Indexing 1 of 3`, for the section's weak count.
    pub fn summary(&self) -> Option<String> {
        match self {
            Self::Copying { files } => Some(match files {
                1 => "copying 1 file".to_owned(),
                files => format!("copying {files} files"),
            }),
            Self::Indexing { jobs } if !jobs.is_empty() => {
                let done = jobs.iter().filter(|job| job.outcome.settled()).count();
                Some(format!("indexing {done} of {}", jobs.len()))
            }
            Self::Idle | Self::Picking | Self::Indexing { .. } | Self::Failed { .. } => None,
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
    /// The copies landed and the indexer has these jobs.
    Copied {
        /// The jobs, one per file that will be indexed.
        jobs: Vec<MaterialJob>,
    },
    /// The indexer's progress, as the host last read it.
    Progress {
        /// The jobs, replaced whole.
        jobs: Vec<MaterialJob>,
    },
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
    /// Ask the host for the next indexer progress soon.
    pub poll: bool,
}

impl MaterialEffects {
    /// Nothing to do.
    pub const NONE: Self = Self {
        redraw: false,
        pick: false,
        poll: false,
    };

    fn pick() -> Self {
        Self {
            redraw: true,
            pick: true,
            poll: false,
        }
    }

    fn redraw(poll: bool) -> Self {
        Self {
            redraw: true,
            pick: false,
            poll,
        }
    }
}

/// The one transition: `(state, event) -> effects`.
pub fn step(state: &mut MaterialState, event: MaterialEvent) -> MaterialEffects {
    match event {
        MaterialEvent::Add => add(state),
        MaterialEvent::Picked { files } => picked(state, files),
        MaterialEvent::Copied { jobs } => copied(state, jobs),
        MaterialEvent::Progress { jobs } => progress(state, jobs),
        MaterialEvent::Failed { message } => {
            *state = MaterialState::Failed { message };
            MaterialEffects::redraw(false)
        }
        MaterialEvent::Dismiss => {
            if matches!(state, MaterialState::Failed { .. }) {
                *state = MaterialState::Idle;
                return MaterialEffects::redraw(false);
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
    MaterialEffects::pick()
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
    MaterialEffects::redraw(files > 0)
}

fn copied(state: &mut MaterialState, jobs: Vec<MaterialJob>) -> MaterialEffects {
    if !matches!(state, MaterialState::Copying { .. }) {
        return MaterialEffects::NONE;
    }
    if jobs.is_empty() {
        *state = MaterialState::Idle;
        return MaterialEffects::redraw(false);
    }
    let poll = jobs.iter().any(|job| !job.outcome.settled());
    *state = MaterialState::Indexing { jobs };
    MaterialEffects::redraw(poll)
}

fn progress(state: &mut MaterialState, jobs: Vec<MaterialJob>) -> MaterialEffects {
    if !matches!(state, MaterialState::Indexing { .. }) {
        return MaterialEffects::NONE;
    }
    let running = jobs.iter().any(|job| !job.outcome.settled());
    let failure = jobs.iter().find_map(|job| match &job.outcome {
        JobOutcome::Failed { message } => Some(message.clone()),
        JobOutcome::Running | JobOutcome::Done => None,
    });
    // Once every job has stopped the rows go back to what the index says: the caller re-reads it,
    // and a row that kept its old stage would then be the only stale line on screen.
    *state = match (running, failure) {
        (false, Some(message)) => MaterialState::Failed { message },
        (false, None) => MaterialState::Idle,
        (true, _) => MaterialState::Indexing { jobs },
    };
    MaterialEffects::redraw(running)
}
