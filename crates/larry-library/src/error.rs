//! The crate's single error type, and the result alias everything returns.

use std::path::PathBuf;

/// Everything that can go wrong while reading or writing the library.
///
/// Reads of state files that simply do not exist are not errors: they return defaults, so a
/// fresh subject with no `skill-map.json` still opens.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A file or directory operation failed.
    #[error("{path}: {source}")]
    Io {
        /// The path the operation was about.
        path: PathBuf,
        /// The underlying operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// A file held malformed JSON.
    #[error("{path}: {source}")]
    Json {
        /// The file that failed to parse.
        path: PathBuf,
        /// The parser's complaint.
        #[source]
        source: serde_json::Error,
    },
    /// A requested thing (a subject, an objective, a plan node, a problem) does not exist.
    #[error("not found: {0}")]
    NotFound(String),
    /// A name or value cannot be used as given.
    #[error("invalid: {0}")]
    Invalid(String),
}

/// The crate's result type.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// An IO error tagged with the path it happened at.
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// A JSON error tagged with the file it happened at.
    pub fn json(path: impl Into<PathBuf>, source: serde_json::Error) -> Self {
        Self::Json {
            path: path.into(),
            source,
        }
    }
}
