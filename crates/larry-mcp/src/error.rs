//! One error type, carrying a message the model can act on. `larry-library`'s errors (a cycle, a
//! refused raise, a missing objective) already say what is wrong; this type adds the tool's name so
//! a model reading several results knows which call complained.

use std::fmt;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Clone)]
pub struct Error {
    message: String,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }

    /// A library or knowledge-base error prefixed with the tool that hit it.
    pub fn tool(tool: &str, error: impl fmt::Display) -> Self {
        Self::new(format!("{tool}: {error}"))
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<larry_library::Error> for Error {
    fn from(error: larry_library::Error) -> Self {
        Self::new(error.to_string())
    }
}
