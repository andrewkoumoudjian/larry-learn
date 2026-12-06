//! Spawning the agent process and owning its pipes.
//!
//! The child is started with `std::process` — command, arguments, environment and working
//! directory all come from the [`ProviderSpec`] — with stdin/stdout/stderr piped. Two threads turn
//! the pipes into channels ([`crate::pipes`]), a third keeps the tail of stderr, and an exit
//! watcher polls `try_wait` so the connection learns about a dead agent even when nothing is
//! being written to it.

use std::io::{BufRead, Read};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::error::AcpError;
use crate::pipes::{ChannelReader, ChannelWriter};
use crate::providers::ProviderSpec;

/// How much of the agent's stderr is kept, counting back from its end.
const TAIL_BYTES: usize = 8 * 1024;
/// How often the exit watcher asks whether the child is gone.
const EXIT_POLL: Duration = Duration::from_millis(50);
/// How long the exit watcher waits for stderr to reach EOF before reporting the exit.
const STDERR_GRACE: Duration = Duration::from_millis(400);

/// A spawned agent: its pipes for the SDK, and the handles that end it.
pub(crate) struct Spawned {
    /// Agent stdout, as an async reader.
    pub reader: ChannelReader,
    /// Agent stdin, as an async writer.
    pub writer: ChannelWriter,
    /// The live child, for killing it.
    pub child: Arc<Mutex<Child>>,
    /// The stderr tail captured so far.
    pub stderr_tail: Arc<Mutex<String>>,
}

/// Start the provider's command and wire its pipes.
///
/// `on_exit` runs on the watcher thread once the process is gone, with the exit code and the tail
/// of stderr; it is where the connection is closed.
///
/// # Errors
///
/// Returns [`AcpError::Spawn`] when the process cannot start or one of its pipes is missing.
pub(crate) fn spawn(
    spec: &ProviderSpec,
    on_exit: impl FnOnce(Option<i32>, String) + Send + 'static,
) -> Result<Spawned, AcpError> {
    let mut command = Command::new(&spec.command);
    command.args(&spec.args);
    command.envs(spec.env.iter().map(|(name, value)| (name, value)));
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = command.spawn().map_err(|error| AcpError::Spawn {
        command: command_line(spec),
        detail: error.to_string(),
    })?;
    let stdin = pipe(child.stdin.take(), spec, "stdin")?;
    let stdout = pipe(child.stdout.take(), spec, "stdout")?;
    let stderr = pipe(child.stderr.take(), spec, "stderr")?;

    let reader = ChannelReader::spawn(stdout);
    let writer = ChannelWriter::spawn(stdin);
    let stderr_tail = Arc::new(Mutex::new(String::new()));
    let stderr_thread = spawn_stderr(stderr, Arc::clone(&stderr_tail));
    let child = Arc::new(Mutex::new(child));
    spawn_watcher(
        Arc::clone(&child),
        Arc::clone(&stderr_tail),
        stderr_thread,
        on_exit,
    );

    Ok(Spawned {
        reader,
        writer,
        child,
        stderr_tail,
    })
}

/// Kill the child, ignoring a process that is already gone.
pub(crate) fn kill(child: &Arc<Mutex<Child>>) {
    let mut guard = lock(child);
    drop(guard.kill());
}

/// Whether the child has been reaped already.
pub(crate) fn has_exited(child: &Arc<Mutex<Child>>) -> bool {
    let mut guard = lock(child);
    matches!(guard.try_wait(), Ok(Some(_)))
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn command_line(spec: &ProviderSpec) -> String {
    let mut line = spec.command.display().to_string();
    for arg in &spec.args {
        line.push(' ');
        line.push_str(arg);
    }
    line
}

fn pipe<T>(
    taken: Option<T>,
    spec: &ProviderSpec,
    which: &str,
) -> Result<T, AcpError> {
    taken.ok_or_else(|| AcpError::Spawn {
        command: command_line(spec),
        detail: format!("the child has no {which} pipe"),
    })
}

fn spawn_stderr<R: Read + Send + 'static>(
    stderr: R,
    tail: Arc<Mutex<String>>,
) -> Option<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("larry-acp-stderr".into())
        .spawn(move || {
            let mut reader = std::io::BufReader::new(stderr);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        let mut guard = lock(&tail);
                        guard.push_str(line.trim_end());
                        guard.push('\n');
                        trim_to_tail(&mut guard);
                    }
                    Err(_) => break,
                }
            }
        })
        .ok()
}

fn spawn_watcher(
    child: Arc<Mutex<Child>>,
    tail: Arc<Mutex<String>>,
    stderr_thread: Option<JoinHandle<()>>,
    on_exit: impl FnOnce(Option<i32>, String) + Send + 'static,
) {
    drop(
        std::thread::Builder::new()
            .name("larry-acp-exit".into())
            .spawn(move || {
                let code = loop {
                    let status = {
                        let mut guard = lock(&child);
                        guard.try_wait()
                    };
                    match status {
                        Ok(Some(status)) => break status.code(),
                        Ok(None) => std::thread::sleep(EXIT_POLL),
                        Err(_) => break None,
                    }
                };
                wait_for_stderr(stderr_thread);
                let text = lock(&tail).clone();
                on_exit(code, text);
            }),
    );
}

/// Let stderr reach EOF, but never hang on it: a grandchild can hold the pipe open after the
/// agent exits, and the exit report matters more than the last lines.
fn wait_for_stderr(handle: Option<JoinHandle<()>>) {
    let Some(handle) = handle else {
        return;
    };
    let deadline = Instant::now() + STDERR_GRACE;
    while !handle.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    if handle.is_finished() {
        drop(handle.join());
    }
}

fn trim_to_tail(tail: &mut String) {
    if tail.len() <= TAIL_BYTES {
        return;
    }
    let mut cut = tail.len() - TAIL_BYTES;
    while cut < tail.len() && !tail.is_char_boundary(cut) {
        cut += 1;
    }
    tail.drain(..cut);
}
