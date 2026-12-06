//! Indexing what the learner put in a subject's `sources/`: the machine behind `Indexing… 42%`,
//! `PDF · 214 pages` and `Couldn't index: …`.
//!
//! One pass over a folder at a time, and one file in it at a time. The host scans `sources/`,
//! offers the files the index does not hold as [`IndexEvent::Wanted`], and [`step`] hands back the
//! path to read next in [`IndexEffects::start`]; the worker thread reports a percentage per phase
//! and one of two endings, as [`IndexEvent::Progress`], [`IndexEvent::Landed`] and
//! [`IndexEvent::Stopped`]. Nothing here touches a file, a thread or a clock: a transition performs
//! no I/O (`AGENTS.md`, "Explicit state machines"), and the host runs the effects.
//!
//! A failure is a fact about a file, not a mode beside the pass. It stays on that file's row while
//! the rest of the queue goes through, and is dropped only when that same file is offered again.
//! Whether it *is* offered again is the host's decision — it remembers the size and mtime the file
//! had when the indexer gave up, so a broken PDF is reported once instead of every second, and it
//! leaves alone the files another indexer holds while that job runs
//! (`surfaces/larry/indexing.rs` in the app).

use crate::sources::RowStage;

/// One file the indexer could not read, with the line its row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// The file's path relative to `<subject>/sources/`, which is what a row is keyed by.
    pub path: String,
    /// Why, short enough for one row (`no text on any page`).
    pub message: String,
}

impl Failure {
    /// What the row says, in the danger ink: `Couldn't index: no text on any page`.
    pub fn words(&self) -> String {
        format!("Couldn't index: {}", self.message)
    }
}

/// A subject's index as work in progress: what is being read, what is queued, what gave up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum IndexState {
    /// The index holds every file the folder has.
    #[default]
    Idle,
    /// `source` (position `at` of `total`) is being read, `percent` of the way through; `queue` is
    /// what follows it, and `failed` is what this pass has already given up on.
    Indexing {
        /// The file being read, relative to `sources/`.
        source: String,
        /// Its position in this pass, 1-based: `indexing 2 of 5`.
        at: usize,
        /// How many files this pass was asked to read.
        total: usize,
        /// How far the worker is, 0 before its first phase lands.
        percent: u8,
        /// The rest of the pass, in the order the folder listed them.
        queue: Vec<String>,
        /// The files of this pass that could not be read.
        failed: Vec<Failure>,
    },
    /// The pass is over and these files could not be read: their rows keep saying so.
    Failed {
        /// The files the indexer gave up on, with why.
        failed: Vec<Failure>,
    },
}

impl IndexState {
    /// Whether a pass is running: the host offers no second one until it ends.
    pub fn busy(&self) -> bool {
        matches!(self, Self::Indexing { .. })
    }

    /// What `path`'s row says while the indexer is on it, waiting for it, or has given up on it.
    ///
    /// A file waiting its turn says `Indexing…` with no figure: it is in this pass, and the
    /// section's `indexing 2 of 5` says where the pass is. Only the file being read has a
    /// percentage, because only it has a worker to report one.
    pub fn stage(&self, path: &str) -> Option<RowStage> {
        if let Self::Indexing {
            source,
            percent,
            queue,
            ..
        } = self
            && (source == path || queue.iter().any(|waiting| waiting == path))
        {
            let how = match (source == path, *percent) {
                (true, percent) if percent > 0 => format!("{percent}%"),
                _ => String::new(),
            };
            return Some(RowStage::Indexing(how));
        }
        self.failures()
            .iter()
            .find(|failure| failure.path == path)
            .map(|failure| RowStage::Failed(failure.words()))
    }

    /// The files the indexer could not read, since the last time they were offered.
    pub fn failures(&self) -> &[Failure] {
        match self {
            Self::Idle => &[],
            Self::Indexing { failed, .. } | Self::Failed { failed } => failed,
        }
    }

    /// `indexing 2 of 5`, for the section's weak count, while a pass runs.
    pub fn summary(&self) -> Option<String> {
        match self {
            Self::Indexing { at, total, .. } => Some(match total {
                1 => "indexing".to_owned(),
                total => format!("indexing {at} of {total}"),
            }),
            Self::Idle | Self::Failed { .. } => None,
        }
    }
}

/// What the pass is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexEvent {
    /// The folder's files the index does not hold, in the order they were found. Ignored while a
    /// pass runs: what appears meanwhile is offered again when it ends.
    Wanted {
        /// Paths relative to `<subject>/sources/`, first one first.
        pending: Vec<String>,
    },
    /// The worker is `percent` through the file it was given.
    Progress {
        /// The file being read.
        source: String,
        /// How far, 0–100. A figure that goes backwards is ignored.
        percent: u8,
    },
    /// The file is off this pass's hands — the worker read it into the index, or another indexer
    /// took it first: the pass moves to the next file, and the index is read again either way.
    Landed {
        /// The file that was read, or taken.
        source: String,
    },
    /// The worker stopped on `source` with `message`: its row says so, and the pass moves on.
    Stopped {
        /// The file the worker gave up on.
        source: String,
        /// Why, short enough for a row.
        message: String,
    },
}

/// What the caller must do after a step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexEffects {
    /// Start reading this file, relative to `sources/`, on a thread of the host's.
    pub start: Option<String>,
    /// The index on disk changed: read it again, so the row shows its pages instead of a percent.
    pub reread: bool,
    /// The rows changed: draw again.
    pub redraw: bool,
}

impl IndexEffects {
    /// Nothing to do.
    pub const NONE: Self = Self {
        start: None,
        reread: false,
        redraw: false,
    };

    fn redraw() -> Self {
        Self {
            start: None,
            reread: false,
            redraw: true,
        }
    }
}

/// The one transition: `(state, event) -> effects`.
pub fn step(state: &mut IndexState, event: IndexEvent) -> IndexEffects {
    match event {
        IndexEvent::Wanted { pending } => wanted(state, pending),
        IndexEvent::Progress { source, percent } => progress(state, &source, percent),
        IndexEvent::Landed { source } => finish(state, &source, Outcome::Landed),
        IndexEvent::Stopped { source, message } => finish(state, &source, Outcome::Stopped(message)),
    }
}

/// How a file the worker was given ended.
enum Outcome {
    /// The index holds it.
    Landed,
    /// It stopped, with the line its row shows.
    Stopped(String),
}

/// A new pass, unless one is running or there is nothing to read.
fn wanted(state: &mut IndexState, pending: Vec<String>) -> IndexEffects {
    if state.busy() {
        return IndexEffects::NONE;
    }
    let mut pending = pending.into_iter();
    let Some(source) = pending.next() else {
        // Nothing to read. A pass that gave up keeps its sentences; an idle one stays idle.
        return IndexEffects::NONE;
    };
    let queue: Vec<String> = pending.collect();
    let total = queue.len() + 1;
    // A file that gave up before, and is not part of this pass, keeps its sentence: its row is not
    // being retried, so it still says why it is missing from the index.
    let carried: Vec<Failure> = state
        .failures()
        .iter()
        .filter(|failure| failure.path != source && !queue.contains(&failure.path))
        .cloned()
        .collect();
    *state = IndexState::Indexing {
        source: source.clone(),
        at: 1,
        total,
        percent: 0,
        queue,
        failed: carried,
    };
    IndexEffects {
        start: Some(source),
        reread: false,
        redraw: true,
    }
}

/// The worker's phase for the file it holds; a figure that went backwards is ignored.
fn progress(state: &mut IndexState, source: &str, percent: u8) -> IndexEffects {
    let IndexState::Indexing {
        source: current,
        percent: now,
        ..
    } = state
    else {
        return IndexEffects::NONE;
    };
    if current != source || percent <= *now {
        return IndexEffects::NONE;
    }
    *now = percent.min(100);
    IndexEffects::redraw()
}

/// The file the worker held is done, however it ended: the pass moves on, or is over.
fn finish(state: &mut IndexState, source: &str, outcome: Outcome) -> IndexEffects {
    let (at, total, queue, mut failed) = match state {
        IndexState::Indexing {
            source: current,
            at,
            total,
            queue,
            failed,
            ..
        } if current == source => (*at, *total, std::mem::take(queue), std::mem::take(failed)),
        _ => return IndexEffects::NONE,
    };
    let reread = matches!(outcome, Outcome::Landed);
    if let Outcome::Stopped(message) = outcome {
        failed.push(Failure {
            path: source.to_owned(),
            message,
        });
    }
    let mut queue = queue;
    if queue.is_empty() {
        *state = if failed.is_empty() {
            IndexState::Idle
        } else {
            IndexState::Failed { failed }
        };
        IndexEffects {
            start: None,
            reread,
            redraw: true,
        }
    } else {
        let next = queue.remove(0);
        *state = IndexState::Indexing {
            source: next.clone(),
            at: at + 1,
            total,
            percent: 0,
            queue,
            failed,
        };
        IndexEffects {
            start: Some(next),
            reread,
            redraw: true,
        }
    }
}

/// How far each of `Kb::ingest_with`'s phases is through a file, as a percentage of the pipeline.
///
/// The lines are the indexer's own words (`crates/larry-kb/src/kb.rs`: `reading the file`,
/// `extracting text from a 44 MiB PDF`, `875 pages, ... ms of layout`, `reading formula regions as
/// LaTeX`, `N formulas in the Markdown of M found`, `building the section tree, figures and
/// exercises`, `chunking N figures`, `embedding N chunks`, `writing the index`). Two of them open
/// with a count, so those are matched on the words around it. One this table does not know answers
/// `None`, and the row keeps the last figure it was given, so a row only ever moves forward. The
/// weights follow the work: extracting a textbook's text is minutes of the total, embedding its
/// chunks seconds.
pub fn phase(line: &str) -> Option<u8> {
    let at = if line.starts_with("reading the file") {
        5
    } else if line.starts_with("extracting text") {
        15
    } else if line.contains(" pages, ") {
        45
    } else if line.starts_with("reading formula regions") {
        55
    } else if line.contains(" formulas in the Markdown of ") {
        62
    } else if line.starts_with("building the section tree") {
        68
    } else if line.starts_with("chunking") {
        76
    } else if line.starts_with("embedding") {
        88
    } else if line.starts_with("writing the index") {
        95
    } else {
        return None;
    };
    Some(at)
}
