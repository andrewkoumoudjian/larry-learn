//! The `PATH` a person's own terminal has.
//!
//! An app started from the Finder, the Dock or a desktop launcher inherits the session's bare
//! `PATH` (`/usr/bin:/bin:/usr/sbin:/sbin` on macOS), not the one the person's shell profile builds:
//! `opencode`, `npx`, `claude`, `agy` and every other agent live in folders only the profile adds
//! (`/opt/homebrew/bin`, `~/.local/bin`, `~/.opencode/bin`, a Node version manager's `bin`). T3 Code
//! reads the login shell's environment for the same reason before it starts a provider; Larry does
//! too, once, and hands the result to every agent it starts (so `npx` finds `node`, and an agent
//! finds the tools it runs).
//!
//! The order: the process's own `PATH`, then the login shell's, then the folders installers are
//! known to use, each folder once.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// How long the login shell may take to print its environment: a profile that waits on the
/// network or a prompt must not hold an agent's start for longer.
const SHELL_TIMEOUT: Duration = Duration::from_secs(4);

/// The search path, resolved on first use and kept for the run.
#[must_use]
pub fn user_path() -> &'static OsStr {
    static PATH: OnceLock<OsString> = OnceLock::new();
    PATH.get_or_init(resolve).as_os_str()
}

/// Start resolving [`user_path`] on a background thread so the first UI-thread lookup does not
/// block waiting on the login shell.
pub fn warm_user_path() {
    drop(std::thread::Builder::new().name("larry-shell-path".into()).spawn(|| {
        let _path = user_path();
    }));
}

fn resolve() -> OsString {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut add = |path: &OsStr| {
        for dir in std::env::split_paths(path) {
            if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    };
    if let Some(own) = std::env::var_os("PATH") {
        add(&own);
    }
    if let Some(shell) = login_shell_path() {
        add(&shell);
    }
    for dir in known_dirs() {
        add(dir.as_os_str());
    }
    std::env::join_paths(dirs).unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
}

/// `PATH` as the person's login shell sets it, or `None` on Windows, without a shell, or when the
/// shell did not answer in time.
#[cfg(unix)]
fn login_shell_path() -> Option<OsString> {
    use std::io::Read;
    use std::os::unix::ffi::OsStringExt;
    use std::process::{Command, Stdio};

    let shell = std::env::var_os("SHELL").filter(|shell| !shell.is_empty()).unwrap_or_else(|| {
        if cfg!(target_os = "macos") { OsString::from("/bin/zsh") } else { OsString::from("/bin/sh") }
    });
    // `-i -l`: a login, interactive shell reads every profile file a terminal does (`.zprofile`
    // for Homebrew, `.zshrc` for nvm). `env` prints `PATH` colon-joined whatever the shell (fish
    // keeps a list), and the marker skips whatever the profile itself prints. Use `env` on PATH
    // (fallback `/usr/bin/env`) so NixOS and non-FHS systems work too.
    let mut child = Command::new(&shell)
        .args(["-i", "-l", "-c", "printf '\\n__LARRY_ENV__\\n'; command env 2>/dev/null || /usr/bin/env"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Drain stdout concurrently on a reader thread BEFORE waiting on exit: if the user's shell
    // init plus `env` exceeds the OS pipe buffer (~16–64 KiB), waiting first would deadlock until
    // `SHELL_TIMEOUT` kills the child.
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::Builder::new()
        .name("larry-shell-env".into())
        .spawn(move || {
            let mut out = Vec::new();
            drop(stdout.read_to_end(&mut out));
            out
        })
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < SHELL_TIMEOUT => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                drop(child.kill());
                drop(child.wait());
                return None;
            }
        }
    }
    let out = reader.join().ok()?;
    let text = String::from_utf8_lossy(&out);
    let after = text.rsplit_once("__LARRY_ENV__").map_or(text.as_ref(), |(_, env)| env);
    let path = after.lines().rev().find_map(|line| line.strip_prefix("PATH="))?;
    (!path.is_empty()).then(|| OsString::from_vec(path.as_bytes().to_vec()))
}

#[cfg(not(unix))]
fn login_shell_path() -> Option<OsString> {
    None
}

/// Where agent installers put their binaries, for a person whose profile does not add them.
fn known_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    if let Some(home) = &home {
        for rel in [".local/bin", ".opencode/bin", ".bun/bin", ".cargo/bin", ".npm-global/bin", ".volta/bin", ".deno/bin", "Library/pnpm"] {
            dirs.push(home.join(rel));
        }
        // nvm keeps one folder per Node version: the newest semver's `bin`.
        if let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) {
            let mut versions: Vec<((u64, u64, u64), PathBuf)> = entries
                .flatten()
                .map(|entry| {
                    let name = entry.file_name();
                    let s = name.to_string_lossy();
                    let trimmed = s.strip_prefix('v').unwrap_or(&s);
                    let mut parts = trimmed.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
                    let key = (
                        parts.next().unwrap_or(0),
                        parts.next().unwrap_or(0),
                        parts.next().unwrap_or(0),
                    );
                    (key, entry.path().join("bin"))
                })
                .collect();
            versions.sort_by_key(|(k, _)| *k);
            if let Some((_, newest)) = versions.pop() {
                dirs.push(newest);
            }
        }
    }
    if cfg!(target_os = "macos") {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
    }
    if cfg!(unix) {
        dirs.push(PathBuf::from("/usr/local/bin"));
    }
    if cfg!(windows)
        && let Some(appdata) = std::env::var_os("APPDATA")
    {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    dirs
}
