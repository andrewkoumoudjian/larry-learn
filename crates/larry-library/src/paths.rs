//! Paths, slugs, and the small file primitives every writer goes through.
//!
//! Every write in this crate is atomic: the bytes land in a temporary file in the *same* directory
//! and are then renamed over the target, so a reader (the UI polling the library) never sees a
//! half-written file. Reads tolerate missing files and directories: a fresh library has almost
//! nothing in it yet.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// Turn a human title into a directory name: lowercase ASCII, digits, and single `-` between words.
///
/// Runs of anything else collapse to one dash, so `"Rust: ownership & borrowing"` becomes
/// `rust-ownership-borrowing`. An empty or all-punctuation title yields `"untitled"`.
pub fn slugify(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut pending_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(ch.to_ascii_lowercase());
        } else if ch.is_alphabetic() {
            // Non-ASCII letters have no stable spelling in a path slug, so they are separators.
            pending_dash = true;
        } else {
            pending_dash = true;
        }
    }
    if out.is_empty() {
        "untitled".to_owned()
    } else {
        out
    }
}

/// A filesystem-safe form of an id (`ses_01H…` keeps its underscores and case).
///
/// Anything that is not ASCII alphanumeric, `-`, `_` or `.` becomes `_`, so an id can never escape the
/// directory it names, and a leading dot cannot hide the file.
pub fn safe_id(id: &str) -> String {
    let mut out: String = id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    while out.starts_with('.') {
        out.remove(0);
    }
    if out.is_empty() {
        "untitled".to_owned()
    } else {
        out
    }
}

/// Make `base` unique in `dir` by appending `-2`, `-3`, … until the name is free.
pub fn unique_path(dir: &Path, base: &str) -> PathBuf {
    let first = dir.join(base);
    if !first.exists() {
        return first;
    }
    for n in 2..10_000u32 {
        let candidate = dir.join(format!("{base}-{n}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{base}-{}", std::process::id()))
}

/// The default library root: `$HOME/LarryLearn`.
///
/// Reading `HOME` here is the crate's single process-environment boundary; everything else takes
/// the root from the caller (the setting `larry.libraryRoot`, or a test sandbox).
pub fn default_root() -> PathBuf {
    #[allow(clippy::disallowed_methods)]
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home {
        Some(home) => home.join("LarryLearn"),
        None => PathBuf::from("LarryLearn"),
    }
}

/// Create `dir` (and its parents) if it does not exist.
pub fn ensure_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))
}

/// Read a file as UTF-8, or `None` when it does not exist.
pub fn read_to_string_opt(path: &Path) -> Result<Option<String>> {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|e| Error::Invalid(format!("{}: not UTF-8: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(path, e)),
    }
}

/// Read a file as UTF-8, or `""` when it does not exist.
pub fn read_or_empty(path: &Path) -> Result<String> {
    Ok(read_to_string_opt(path)?.unwrap_or_default())
}

/// Read and parse a JSON file, or `None` when it does not exist.
pub fn read_json_opt<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match read_to_string_opt(path)? {
        Some(text) if text.trim().is_empty() => Ok(None),
        Some(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| Error::json(path, e)),
        None => Ok(None),
    }
}

/// Write bytes atomically: a temporary file beside the target, then a rename over it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    ensure_dir(dir)?;
    let temp = temp_path(path);
    {
        let mut file = std::fs::File::create(&temp).map_err(|e| Error::io(&temp, e))?;
        file.write_all(bytes).map_err(|e| Error::io(&temp, e))?;
        file.flush().map_err(|e| Error::io(&temp, e))?;
        file.sync_all().map_err(|e| Error::io(&temp, e))?;
    }
    std::fs::rename(&temp, path)
        .inspect_err(|_| {
            // The rename failed, so the bytes are still in the temporary file: drop it rather than
            // leaving a stray dotfile beside the target.
            drop(std::fs::remove_file(&temp));
        })
        .map_err(|e| Error::io(path, e))
}

/// Write a string atomically.
pub fn write_atomic_str(path: &Path, text: &str) -> Result<()> {
    write_atomic(path, text.as_bytes())
}

/// One JSON value with every object's keys in canonical (sorted) order, recursively.
///
/// `serde_json`'s `Map` is a sorted map unless some crate in the same build turns on
/// `serde_json/preserve_order`, in which case it keeps insertion order instead. The same `write_json`
/// call would then emit a different key order depending on which crates one `cargo` command happened
/// to unify — the library's fixture changed when a build pulled in a crate that enables the feature.
/// Every writer in this crate serialises through [`to_json_line`] and [`to_json_pretty`], which sort
/// here first, so a file's bytes are the same either way and a fixture or a diff stays stable.
///
/// Only object keys are ordered; arrays keep the order they were written in.
fn canonical(value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map
                .into_iter()
                .map(|(key, value)| (key, canonical(value)))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(entries.into_iter().collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(canonical).collect()),
        other => other,
    }
}

/// [`canonical`] as one compact line: what every `.jsonl` writer in this crate emits.
pub fn to_json_line<T: serde::Serialize>(value: &T) -> std::result::Result<String, serde_json::Error> {
    serde_json::to_value(value).and_then(|value| serde_json::to_string(&canonical(value)))
}

/// [`canonical`], pretty-printed: the shape of every whole-file JSON the library owns.
pub fn to_json_pretty<T: serde::Serialize>(
    value: &T,
) -> std::result::Result<String, serde_json::Error> {
    serde_json::to_value(value).and_then(|value| serde_json::to_string_pretty(&canonical(value)))
}

/// Write JSON atomically, pretty-printed with a trailing newline so it diffs and edits well.
pub fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<()> {
    let mut text = to_json_pretty(value).map_err(|e| Error::json(path, e))?;
    text.push('\n');
    write_atomic_str(path, &text)
}

/// Append one JSON line, creating the file (and its directory) when missing.
pub fn append_json_line<T: serde::Serialize>(path: &Path, value: &T) -> Result<()> {
    use std::io::Write as _;
    if let Some(dir) = path.parent() {
        ensure_dir(dir)?;
    }
    let mut line = to_json_line(value).map_err(|e| Error::json(path, e))?;
    line.push('\n');
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| Error::io(path, e))?;
    file.write_all(line.as_bytes())
        .map_err(|e| Error::io(path, e))
}

/// The entries of a directory, sorted by name; a missing directory is an empty list.
pub fn read_dir_sorted(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::io(dir, e)),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(dir, e))?;
        paths.push(entry.path());
    }
    paths.sort();
    Ok(paths)
}

/// Subdirectories of `dir` whose name is not hidden, sorted by name.
pub fn subdirs(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for path in read_dir_sorted(dir)? {
        if !path.is_dir() {
            continue;
        }
        let hidden = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with('.'));
        if !hidden {
            out.push(path);
        }
    }
    Ok(out)
}

/// A sibling temporary path that will not collide with another writer in this process.
fn temp_path(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let dir = path.parent().unwrap_or(Path::new("."));
    dir.join(format!(".{name}.{}.{n}.tmp", std::process::id()))
}
