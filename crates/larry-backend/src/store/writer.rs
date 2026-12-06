//! The life of one session file's writer, as an explicit state machine (AGENTS.md, "Explicit state
//! machines"): a session is appended to, or finished, or unwritable, and a line is either fully
//! landed or the writer is done.
//!
//! ```text
//! Open --Append--> Writing --Wrote--> Open
//!                     |  \--Fault--> Failed
//!                     \--Close--> Closed
//! Open --Close--> Closed
//! ```
//!
//! [`step`] moves the writer and hands back what the caller must do — append these bytes to the
//! file, count the line that landed, report the failure — and performs no I/O itself. A session's
//! file is never reopened after `Closed` or `Failed` by this machine: `Store::append` drops late
//! events instead, which is the whole point of an append-only transcript.

use std::path::PathBuf;

use serde_json::Value;

/// One session file's writer. Every variant carries only what is true in it.
#[derive(Clone, Debug, PartialEq)]
pub enum Writer {
    /// Ready for the next line: `lines` are on disk, `bytes` of them.
    Open { path: PathBuf, lines: u64, bytes: u64 },
    /// A line is being written; it is not counted until it lands, so a failure never overcounts.
    Writing { path: PathBuf, lines: u64, bytes: u64 },
    /// Finished: the file is final and nothing more is appended to it.
    Closed { path: PathBuf, lines: u64, bytes: u64 },
    /// A write failed (a full disk, a removed directory). The lines that landed stay readable; the
    /// session reports the failure instead of pretending the line is stored.
    Failed { path: PathBuf, lines: u64, error: String },
}

/// What happened to the writer.
#[derive(Clone, Debug, PartialEq)]
pub enum WriterEvent {
    /// A line is ready to go to the file.
    Append(Value),
    /// The line landed: its byte count, newline included.
    Wrote { bytes: u64 },
    /// The line did not land.
    Fault(String),
    /// The session is done being written.
    Close,
}

/// What the caller must do after a [`step`].
#[derive(Clone, Debug, PartialEq)]
pub enum WriterEffect {
    /// Append this line, then report [`WriterEvent::Wrote`] or [`WriterEvent::Fault`].
    Write { path: PathBuf, line: Value },
    /// The line landed: `lines` and `bytes` now describe the file on disk.
    Wrote { lines: u64, bytes: u64 },
    /// The writer is done: report this and stop appending.
    Failed { error: String },
    /// The file is final.
    Closed,
}

impl Writer {
    /// A writer for a session file that holds nothing yet (a session about to be created).
    pub fn at(path: PathBuf) -> Writer {
        Writer::Open { path, lines: 0, bytes: 0 }
    }

    /// A writer for a file whose header line is already on disk.
    pub fn after_header(path: PathBuf, bytes: u64) -> Writer {
        Writer::Open { path, lines: 1, bytes }
    }

    /// The file it writes.
    pub fn path(&self) -> &PathBuf {
        match self {
            Writer::Open { path, .. }
            | Writer::Writing { path, .. }
            | Writer::Closed { path, .. }
            | Writer::Failed { path, .. } => path,
        }
    }

    /// How many lines are on disk.
    pub fn lines(&self) -> u64 {
        match self {
            Writer::Open { lines, .. } | Writer::Writing { lines, .. } | Writer::Closed { lines, .. } | Writer::Failed { lines, .. } => *lines,
        }
    }

    /// Whether it takes no more lines.
    pub fn done(&self) -> bool {
        matches!(self, Writer::Closed { .. } | Writer::Failed { .. })
    }
}

/// Moves the writer by one event and returns what the caller must do.
pub fn step(writer: &mut Writer, event: WriterEvent) -> Vec<WriterEffect> {
    let current = writer.clone();
    let (next, effects) = match (current, event) {
        (Writer::Open { path, lines, bytes }, WriterEvent::Append(line)) => (
            Writer::Writing { path: path.clone(), lines, bytes },
            vec![WriterEffect::Write { path, line }],
        ),
        (Writer::Writing { path, lines, bytes }, WriterEvent::Wrote { bytes: written }) => {
            let bytes = bytes.saturating_add(written);
            let lines = lines.saturating_add(1);
            (Writer::Open { path, lines, bytes }, vec![WriterEffect::Wrote { lines, bytes }])
        }
        (Writer::Writing { path, lines, .. }, WriterEvent::Fault(error)) => {
            let effects = vec![WriterEffect::Failed { error: error.clone() }];
            (Writer::Failed { path, lines, error }, effects)
        }
        (Writer::Open { path, lines, bytes }, WriterEvent::Close) | (Writer::Writing { path, lines, bytes }, WriterEvent::Close) => {
            (Writer::Closed { path, lines, bytes }, vec![WriterEffect::Closed])
        }
        (writer, _) => {
            // `Closed` and `Failed` ignore everything, and a `Wrote`/`Fault` with nothing being
            // written is a reporting mistake: the state it is in is the truth, so it stays.
            (writer, Vec::new())
        }
    };
    *writer = next;
    effects
}
