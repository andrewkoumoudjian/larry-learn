//! A cheap change token for a subject, so the UI can poll instead of watching the filesystem.
//!
//! The hash covers each state file's modified time and size. It is deliberately not a content hash:
//! polling happens per frame budget, and a file that changed at all is enough to reread it.

use std::path::PathBuf;

use crate::subject::Subject;

/// FNV-1a over every state file's `(mtime, size)`, in path order.
pub fn of_paths(paths: &[PathBuf]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for path in paths {
        let (mtime, size) = match std::fs::metadata(path) {
            Ok(metadata) => {
                let mtime = metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos() as u64);
                (mtime, metadata.len())
            }
            // A missing file is a state of its own: creating it must change the token.
            Err(_) => (0, 0),
        };
        for byte in path.to_string_lossy().bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        for byte in mtime.to_le_bytes().into_iter().chain(size.to_le_bytes()) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// The change token for a subject's state files.
pub fn fingerprint(subject: &Subject) -> u64 {
    of_paths(&subject.state_paths())
}
