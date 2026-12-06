//! One error in an inline script's source, at the line of the reply's fence body it came from.

use std::fmt;

/// An error an inline script's source has, at the fence body's line (1-based, 0 when the VM gave no
/// location).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineError {
    /// The fence body's line, 1-based; 0 for an error with no location (a budget, a missing export).
    pub line: usize,
    /// What went wrong, as the VM said it.
    pub message: String,
}

impl InlineError {
    /// An error at `line` saying `message`.
    pub fn new(line: usize, message: impl Into<String>) -> Self {
        InlineError { line, message: message.into() }
    }

    /// An error with no location in the source.
    pub fn bare(message: impl Into<String>) -> Self {
        InlineError::new(0, message)
    }
}

impl fmt::Display for InlineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            0 => f.write_str(&self.message),
            line => write!(f, "line {line}: {}", self.message),
        }
    }
}

/// The file a fence's body is compiled as (`sandbox::BODY`): its line numbers are the fence body's.
const BODY: &str = "inline.js";

/// Reads a VM error into the fence's own lines: the innermost frame in the body, else no location.
///
/// The VM reports a run as Node prints it — `name: message` then `    at f (<file>:line:col)`
/// frames — so the innermost [`BODY`] frame is the line the model wrote. A frame in the runtime's
/// own entry file (`init.js`) is never the author's, so it gives no line.
pub(crate) fn read(message: &str) -> Vec<InlineError> {
    vec![InlineError::new(location(message), sentence(message))]
}

/// The innermost body line in a VM error's frames, or 0.
fn location(message: &str) -> usize {
    let mut line = 0;
    let mut rest = message;
    while let Some(at) = rest.find(BODY) {
        rest = &rest[at + BODY.len()..];
        let Some(tail) = rest.strip_prefix(':') else { continue };
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        if line == 0 && !digits.is_empty() {
            line = digits.parse().unwrap_or(0);
        }
    }
    line
}

/// `message` without its stack frames, so one line reads one sentence (at most three lines).
fn sentence(message: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for line in message.lines().map(str::trim_end) {
        if line.trim_start().starts_with("at ") || kept.len() == 3 {
            break;
        }
        kept.push(line);
    }
    kept.join("\n").trim().to_owned()
}
