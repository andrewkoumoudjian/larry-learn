//! Known ACP agents, and how to start each one.
//!
//! Every provider is an ordinary subprocess that speaks ACP on stdio, so the registry is just a
//! table of commands plus the detection that decides whether a given one is installed here.
//!
//! # What was verified on this machine
//!
//! | provider | command | status |
//! | --- | --- | --- |
//! | `opencode` | `opencode acp` | verified: 1.19.6 answers `initialize`, `session/new` and `session/prompt` |
//! | `gemini` | `gemini --acp` | verified: 0.72.0 answers `initialize` |
//! | `vibe` | `vibe-acp` | verified: Mistral Vibe 3.1.5 answers `initialize` |
//! | `claude` | `claude-code-acp` (npm `@zed-industries/claude-code-acp`) | assumed: adapter not installed; `claude` 2.1.335 itself has no ACP mode |
//! | `codex` | `codex-acp` (npm `@zed-industries/codex-acp`) | assumed: adapter not installed; the installed `codex` has no `acp` subcommand |
//! | `goose` | `goose acp` | assumed: goose is not installed here |
//!
//! [`KnownProvider::verification`] carries the same fact per row, so a UI can gate on it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::client::DEFAULT_REQUEST_TIMEOUT;
use crate::error::AcpError;

/// Which agent a [`ProviderSpec`] starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// `opencode acp` — OpenCode's own ACP server.
    OpenCode,
    /// Claude Code through the Zed adapter.
    ClaudeCode,
    /// Codex through the Zed adapter.
    Codex,
    /// Gemini CLI's `--acp` mode.
    Gemini,
    /// Mistral Vibe's `vibe-acp` entrypoint.
    MistralVibe,
    /// Goose's `acp` subcommand.
    Goose,
    /// Anything else the caller wires up itself.
    Custom,
}

/// How an agent is launched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    /// Run this binary with these arguments.
    Direct {
        /// The binary to look for on `PATH`.
        command: &'static str,
        /// The arguments that put it in ACP mode.
        args: &'static [&'static str],
    },
    /// Run a JavaScript adapter through `npx` (or `bunx`).
    Npx {
        /// The npm package that provides the adapter.
        package: &'static str,
        /// The arguments the package's bin takes.
        args: &'static [&'static str],
    },
}

/// Whether this crate has actually talked to the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    /// The writer of this table ran it and it answered ACP.
    Verified {
        /// The version that was tested.
        version: &'static str,
    },
    /// The command comes from the provider's documentation and was not exercised here.
    Assumed {
        /// Why it could not be verified.
        reason: &'static str,
    },
}

/// One row of the registry.
#[derive(Debug, Clone, Copy)]
pub struct KnownProvider {
    /// A short id: `opencode`, `claude`, `codex`, `gemini`, `vibe`, `goose`.
    pub id: &'static str,
    /// The name to show a person.
    pub name: &'static str,
    /// Which agent this is.
    pub kind: ProviderKind,
    /// How to launch it.
    pub launch: Launch,
    /// Environment the agent needs set to behave as an ACP server, if any.
    pub env: &'static [(&'static str, &'static str)],
    /// Whether it was verified here.
    pub verification: Verification,
}

/// Everything Larry knows how to start. Order is the order a picker shows.
pub const KNOWN: &[KnownProvider] = &[
    KnownProvider {
        id: "opencode",
        name: "OpenCode",
        kind: ProviderKind::OpenCode,
        launch: Launch::Direct {
            command: "opencode",
            args: &["acp"],
        },
        env: &[],
        verification: Verification::Verified { version: "1.19.6" },
    },
    KnownProvider {
        id: "claude",
        name: "Claude Code",
        kind: ProviderKind::ClaudeCode,
        launch: Launch::Npx {
            package: "@zed-industries/claude-code-acp",
            args: &[],
        },
        env: &[],
        verification: Verification::Assumed {
            reason: "claude-code-acp is not installed here; Claude Code 2.1.335 has no ACP mode of its own",
        },
    },
    KnownProvider {
        id: "codex",
        name: "Codex",
        kind: ProviderKind::Codex,
        launch: Launch::Npx {
            package: "@zed-industries/codex-acp",
            args: &[],
        },
        env: &[],
        verification: Verification::Assumed {
            reason: "codex-acp is not installed here; the installed codex has no `acp` subcommand",
        },
    },
    KnownProvider {
        id: "gemini",
        name: "Gemini CLI",
        kind: ProviderKind::Gemini,
        launch: Launch::Direct {
            command: "gemini",
            args: &["--acp"],
        },
        env: &[],
        verification: Verification::Verified { version: "0.72.0" },
    },
    KnownProvider {
        id: "vibe",
        name: "Mistral Vibe",
        kind: ProviderKind::MistralVibe,
        launch: Launch::Direct {
            command: "vibe-acp",
            args: &[],
        },
        env: &[],
        verification: Verification::Verified { version: "3.1.5" },
    },
    KnownProvider {
        id: "goose",
        name: "Goose",
        kind: ProviderKind::Goose,
        launch: Launch::Direct {
            command: "goose",
            args: &["acp"],
        },
        env: &[],
        verification: Verification::Assumed {
            reason: "goose is not installed here, so `goose acp` was not exercised",
        },
    },
];

/// The provider with this id, if the registry has it.
#[must_use]
pub fn known(id: &str) -> Option<&'static KnownProvider> {
    KNOWN.iter().find(|provider| provider.id == id)
}

/// Every provider whose binary (or adapter) is reachable on this machine.
#[must_use]
pub fn installed(search_path: Option<&OsStr>) -> Vec<&'static KnownProvider> {
    KNOWN
        .iter()
        .filter(|provider| resolve_launch(provider.launch, search_path).is_some())
        .collect()
}

/// Build the spec for a provider id, using whatever launch works here.
///
/// # Errors
///
/// [`AcpError::NotInstalled`] when the registry has no such id, or when the binary and the npx
/// fallback are both missing.
pub fn detect(id: &str, search_path: Option<&OsStr>) -> Result<ProviderSpec, AcpError> {
    let provider = known(id).ok_or_else(|| AcpError::NotInstalled(id.to_string()))?;
    let resolved = resolve_launch(provider.launch, search_path)
        .ok_or_else(|| AcpError::NotInstalled(id.to_string()))?;
    Ok(ProviderSpec {
        kind: provider.kind,
        command: resolved.command,
        args: resolved.args,
        env: provider
            .env
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect(),
        cwd: None,
        request_timeout: DEFAULT_REQUEST_TIMEOUT,
    })
}

/// The command line to show a person for a provider id, whether or not it is installed.
#[must_use]
pub fn command_line(id: &str) -> Option<String> {
    let provider = known(id)?;
    Some(match provider.launch {
        Launch::Direct { command, args } => {
            let mut line = command.to_string();
            for arg in args {
                line.push(' ');
                line.push_str(arg);
            }
            line
        }
        Launch::Npx { package, args } => {
            let mut line = format!("npx -y {package}");
            for arg in args {
                line.push(' ');
                line.push_str(arg);
            }
            line
        }
    })
}

/// The command Larry will run for one provider, once resolved.
#[derive(Debug, Clone)]
pub struct ProviderSpec {
    /// Which agent this starts; carried into logs and the picker.
    pub kind: ProviderKind,
    /// The binary to exec.
    pub command: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// Environment variables to set on the child.
    pub env: Vec<(String, String)>,
    /// The directory to run in; `None` inherits Larry's.
    pub cwd: Option<PathBuf>,
    /// How long each call waits for its reply.
    pub request_timeout: Duration,
}

impl ProviderSpec {
    /// A hand-written spec, for an agent the registry does not list.
    #[must_use]
    pub fn custom(command: impl Into<PathBuf>) -> Self {
        Self {
            kind: ProviderKind::Custom,
            command: command.into(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: None,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
        }
    }

    /// Append one argument.
    #[must_use]
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// Set one environment variable.
    #[must_use]
    pub fn env(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((name.into(), value.into()));
        self
    }

    /// Run the agent in this directory (a subject directory, in Larry).
    #[must_use]
    pub fn cwd(mut self, cwd: impl Into<PathBuf>) -> Self {
        self.cwd = Some(cwd.into());
        self
    }

    /// Override how long each call waits for its reply.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    /// The command line, for logs and errors.
    #[must_use]
    pub fn command_line(&self) -> String {
        let mut line = self.command.display().to_string();
        for arg in &self.args {
            line.push(' ');
            line.push_str(arg);
        }
        line
    }
}

struct Resolved {
    command: PathBuf,
    args: Vec<String>,
}

fn resolve_launch(launch: Launch, search_path: Option<&OsStr>) -> Option<Resolved> {
    match launch {
        Launch::Direct { command, args } => {
            let resolved = find_on_path(command, search_path)?;
            Some(Resolved {
                command: resolved,
                args: args.iter().map(|arg| (*arg).to_string()).collect(),
            })
        }
        Launch::Npx { package, args } => {
            let runner = find_on_path("npx", search_path).or_else(|| find_on_path("bunx", search_path))?;
            let mut resolved = vec!["-y".to_string(), package.to_string()];
            resolved.extend(args.iter().map(|arg| (*arg).to_string()));
            Some(Resolved {
                command: runner,
                args: resolved,
            })
        }
    }
}

/// Look a binary up the way a shell would: each `PATH` entry in turn, then the platform's
/// executable suffixes.
///
/// `search_path` is a `PATH`-shaped value; `None` uses the process's own. It is a parameter rather
/// than always the process environment so a caller can point detection somewhere else, and so the
/// crate reads the environment in exactly one visible place.
#[must_use]
pub fn find_on_path(command: &str, search_path: Option<&OsStr>) -> Option<PathBuf> {
    let path = match search_path {
        Some(path) => path.to_os_string(),
        None => std::env::var_os("PATH")?,
    };
    let suffixes = executable_suffixes();
    for directory in std::env::split_paths(&path) {
        for suffix in suffixes {
            let candidate = directory.join(format!("{command}{suffix}"));
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn executable_suffixes() -> &'static [&'static str] {
    if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    }
}

fn is_executable(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(metadata) => {
            if !metadata.is_file() {
                return false;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                metadata.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                true
            }
        }
        Err(_) => false,
    }
}
