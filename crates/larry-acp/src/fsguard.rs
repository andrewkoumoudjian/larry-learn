//! `fs/read_text_file` and `fs/write_text_file`, confined to the session's directory.
//!
//! ACP lets an agent ask the client to read and write files on its behalf. Larry advertises both,
//! which is what makes a subject directory usable without giving the agent a shell: every request
//! is resolved against the session's cwd and refused if it escapes it, so `../` and symlinks that
//! point outside are rejected instead of followed.

use std::path::{Path, PathBuf};

use agent_client_protocol::v1::schema::{
    ReadTextFileRequest, ReadTextFileResponse, WriteTextFileRequest, WriteTextFileResponse,
};

use crate::state::State;

/// Read a text file for an agent, honouring the protocol's 1-based `line` and `limit`.
///
/// # Errors
///
/// Returns the message to send back as the JSON-RPC error: the session is unknown, the path
/// escapes the session directory, the file is not valid UTF-8, or the read failed.
pub(crate) fn read_text_file(
    state: &State,
    request: &ReadTextFileRequest,
) -> Result<ReadTextFileResponse, String> {
    let path = confine_session_path(state, &request.session_id, &request.path)?;
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let content = match (request.line, request.limit) {
        (None, None) => text,
        (line, limit) => slice_lines(&text, line, limit),
    };
    Ok(ReadTextFileResponse::new(content))
}

/// Write a text file for an agent, creating parent directories inside the session only.
///
/// # Errors
///
/// Returns the message to send back as the JSON-RPC error: the session is unknown, the path
/// escapes the session directory, or the write failed.
pub(crate) fn write_text_file(
    state: &State,
    request: &WriteTextFileRequest,
) -> Result<WriteTextFileResponse, String> {
    let path = confine_session_path(state, &request.session_id, &request.path)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    std::fs::write(&path, &request.content)
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    Ok(WriteTextFileResponse::new())
}

/// Resolve `path` inside `cwd`, or say why it is not inside it.
///
/// # Errors
///
/// The session is unknown, or the resolved path leaves the session's directory.
pub(crate) fn confine(cwd: &Path, path: &Path) -> Result<PathBuf, String> {
    let root = cwd
        .canonicalize()
        .map_err(|error| format!("could not resolve {}: {error}", cwd.display()))?;
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let resolved = resolve(&candidate)?;
    if resolved.starts_with(&root) {
        Ok(resolved)
    } else {
        Err(format!(
            "{} is outside the session directory {}",
            path.display(),
            root.display()
        ))
    }
}

fn confine_session_path(
    state: &State,
    session_id: &agent_client_protocol::v1::schema::SessionId,
    path: &Path,
) -> Result<PathBuf, String> {
    let cwd = state
        .session_cwd(session_id)
        .ok_or_else(|| format!("unknown session: {session_id}"))?;
    confine(cwd, path)
}

/// Canonicalize as much of `path` as exists, then append the rest unchanged.
///
/// A file that does not exist yet still has an existing parent, so a symlinked parent cannot be
/// used to escape the session directory by writing a new file through it.
fn resolve(path: &Path) -> Result<PathBuf, String> {
    if path.exists() {
        return path
            .canonicalize()
            .map_err(|error| format!("could not resolve {}: {error}", path.display()));
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => Ok(resolve(parent)?.join(name)),
        _ => Err(format!("could not resolve {}", path.display())),
    }
}

fn slice_lines(text: &str, line: Option<u32>, limit: Option<u32>) -> String {
    let start = line.map_or(0, |line| line.saturating_sub(1) as usize);
    let take = limit.map_or(usize::MAX, |limit| limit as usize);
    text.lines()
        .skip(start)
        .take(take)
        .collect::<Vec<_>>()
        .join("\n")
}
