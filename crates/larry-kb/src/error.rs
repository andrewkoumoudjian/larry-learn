//! One error type, one result alias.

use std::path::PathBuf;

/// Everything that can go wrong while ingesting or querying a subject's knowledge base.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A filesystem operation failed.
    #[error("{path}: {source}")]
    Io {
        /// The path the operation was about.
        path: PathBuf,
        /// The operating system's complaint.
        #[source]
        source: std::io::Error,
    },
    /// A JSON file failed to parse (catalog state, anchors, curriculum map).
    #[error("{path}: {source}")]
    Json {
        /// The file that failed to parse.
        path: PathBuf,
        /// The parser's complaint.
        #[source]
        source: serde_json::Error,
    },
    /// SQLite refused an operation.
    #[error("sqlite: {0}")]
    Sqlite(String),
    /// The PDF extractor refused the file.
    #[error("pdf: {0}")]
    Pdf(String),
    /// A model or PDFium download, or loading one, failed.
    #[error("model: {0}")]
    Model(String),
    /// The request does not make sense as given.
    #[error("invalid: {0}")]
    Invalid(String),
    /// A requested source, chunk, figure or anchor does not exist.
    #[error("not found: {0}")]
    NotFound(String),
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

impl From<rusqlite::Error> for Error {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sqlite(value.to_string())
    }
}

impl From<pdf_inspector::PdfError> for Error {
    fn from(value: pdf_inspector::PdfError) -> Self {
        Self::Pdf(value.to_string())
    }
}

impl From<lopdf::Error> for Error {
    fn from(value: lopdf::Error) -> Self {
        Self::Pdf(value.to_string())
    }
}
