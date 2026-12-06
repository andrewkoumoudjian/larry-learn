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

/// Run `f` for its result, turning a panic into [`Error::Pdf`].
///
/// `lopdf` and PDFium's wrappers panic on real-world malformed files — an index out of bounds, a
/// slice past the end, an `unwrap` in a library's inner loop. A panic that unwinds into the app's
/// frame thread takes the app down with it, so every entry point that parses a PDF from outside
/// this crate runs here instead: a broken document becomes an error the caller shows, not a
/// crash.
pub(crate) fn catching<T>(what: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(result) => result,
        Err(payload) => Err(Error::Pdf(panicked(what, payload.as_ref()))),
    }
}

/// A panic payload as one line of text, so a caller's error string stays readable.
fn panicked(what: &str, payload: &(dyn std::any::Any + Send)) -> String {
    let text = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    let text: String = text.chars().take(200).collect();
    let text = text.trim();
    if text.is_empty() {
        format!("{what} panicked")
    } else {
        format!("{what} panicked: {text}")
    }
}
