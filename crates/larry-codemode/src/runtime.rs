//! Code mode itself: one tool, one sandbox, one script. `CodeMode` owns the engine's budgets and the
//! knowledge-base seam; `run` binds a subject, runs the script, and turns it into a JSON result.
//!
//! Every run builds its own [`Runtime`], because the globals it installs close over one subject: the
//! alternative is a shared runtime whose globals consult mutable state, which is a race waiting to be
//! found. A fresh VM costs a fraction of a millisecond (CODEMODE.md §3), and the model's own latency
//! dominates by four orders of magnitude.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use psychoscript::{Clock, Diagnostic, Limits, Runtime};
use serde_json::{Value, json};

use crate::decls;
use crate::host::LarryHost;
use crate::kb::{KbProvider, NoKb};
use crate::strip;

/// The name the sandbox gives the API: `larry.skillmap.get()`.
pub const API_GLOBAL: &str = "larry";

/// The one MCP tool code mode exposes. `larry-mcp` registers exactly this.
pub const TOOL_NAME: &str = "learn_code";

/// What the sandbox allows a script, per run.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    /// Active wall time a run may take, host calls included. Fires as `TimeoutExceeded`.
    pub time_ms: u64,
    /// The longest a script may compute between host calls (or from its start) before it is stopped
    /// as `SliceExceeded`: what stops `while (true) {}` even when it never calls the host.
    pub slice_ms: u64,
    /// Reachable heap of the run, in bytes. Fires as `MemoryLimitExceeded`.
    pub memory_bytes: u64,
    /// Script bytes accepted, before type erasure.
    pub source_bytes: usize,
    /// Result and log bytes returned to the model.
    pub output_bytes: usize,
}

impl Default for Budget {
    fn default() -> Self {
        // A tutor's script filters a few dozen rows and drafts one record; a second is generous for
        // that, and short enough that a stuck run is a hiccup rather than a hang.
        Budget {
            time_ms: 1_000,
            slice_ms: 1_000,
            memory_bytes: 32 << 20,
            source_bytes: 128 << 10,
            output_bytes: 256 << 10,
        }
    }
}

impl Budget {
    /// The engine's limits, as `psychoscript::Limits`.
    fn engine(&self) -> Limits {
        Limits {
            timeout_ms: Some(self.time_ms.max(1)),
            slice_ms: Some(self.slice_ms.max(1)),
            max_heap_bytes: Some(self.memory_bytes.max(1)),
            max_source_bytes: Some(self.source_bytes.max(1)),
            max_output_bytes: Some(self.output_bytes.max(1)),
            // Wall time, not CPU: a binding that blocks must still run out.
            clock: Clock::Wall,
            ..Default::default()
        }
    }
}

/// How a script ended.
pub struct RunReport {
    /// The script's value, or why it has none.
    pub value: Result<Value, RunError>,
    /// `console.log` lines, in order. The only channel to the model.
    pub logs: Vec<String>,
    /// The engine cut the result or logs at `output_bytes`.
    pub truncated: bool,
    pub elapsed_ms: f64,
    pub source_bytes: usize,
    /// The script after type erasure: what the VM actually ran.
    pub script_bytes: usize,
}

impl RunReport {
    pub fn ok(&self) -> bool {
        self.value.is_ok()
    }

    /// The tool result as the model receives it: the value or the refusal, the logs, and nothing else.
    pub fn to_json(&self) -> Value {
        match &self.value {
            Ok(value) => json!({
                "ok": true,
                "result": value,
                "logs": self.logs,
                "truncated": self.truncated,
                "elapsedMs": self.elapsed_ms,
            }),
            Err(error) => json!({
                "ok": false,
                "error": error.to_json(),
                "logs": self.logs,
                "truncated": self.truncated,
                "elapsedMs": self.elapsed_ms,
            }),
        }
    }
}

/// Why a run produced no value.
#[derive(Clone, Debug)]
pub struct RunError {
    /// The engine's diagnostic kind (`ParseError`, `TimeoutExceeded`, `MemoryLimitExceeded`,
    /// `ExecutionFailure`) or the kind a binding named (`LarryRule`, `LarryHost`).
    pub kind: String,
    /// What Node would print for it: `name: message` and the stack, so the model sees the line it
    /// wrote.
    pub message: String,
    /// The innermost frame, when the engine knows it.
    pub line: Option<u32>,
    /// The innermost frame's column.
    pub column: Option<u32>,
    /// What to do instead, when a binding offered it.
    pub suggestions: Vec<String>,
}

impl RunError {
    /// The tool result's `error` object.
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.kind,
            "message": self.message,
            "line": self.line,
            "column": self.column,
            "suggestions": self.suggestions,
        })
    }

    fn from_diagnostic(diagnostic: &Diagnostic) -> Self {
        let (line, column) = match diagnostic.location {
            Some((line, column)) => (Some(line), Some(column)),
            None => (None, None),
        };
        RunError {
            kind: diagnostic.kind.name().to_owned(),
            message: diagnostic.message_lossy(),
            line,
            column,
            suggestions: diagnostic.suggestions_lossy(),
        }
    }

    fn plain(kind: &str, message: impl Into<String>) -> Self {
        RunError {
            kind: kind.to_owned(),
            message: message.into(),
            line: None,
            column: None,
            suggestions: Vec::new(),
        }
    }
}

/// Code mode: the API the model is shown, the sandbox that runs what it writes.
///
/// `Send + Sync`, so `larry-mcp` can hold one in its shared server state and run scripts from any
/// request: the only mutable state is two counters.
pub struct CodeMode {
    kb: Arc<dyn KbProvider>,
    budget: Budget,
    /// Scripts run so far, and the total time they took in microseconds: what a status line shows.
    runs: AtomicU64,
    spent_us: AtomicU64,
}

impl CodeMode {
    /// A code mode with no knowledge base and the default budget.
    pub fn new() -> Self {
        CodeMode {
            kb: Arc::new(NoKb),
            budget: Budget::default(),
            runs: AtomicU64::new(0),
            spent_us: AtomicU64::new(0),
        }
    }

    /// A code mode that searches `kb`.
    pub fn with_kb(kb: Arc<dyn KbProvider>) -> Self {
        CodeMode {
            kb,
            ..CodeMode::new()
        }
    }

    /// The budget a run gets when the caller does not choose one.
    pub fn budget(&self) -> Budget {
        self.budget
    }

    /// The contract the model reads: the generated `.d.ts`, independent of any subject.
    pub fn dts(&self) -> String {
        decls::registry().dts()
    }

    /// The single MCP tool, as `rmcp` registers it: name, description, JSON schema.
    ///
    /// The description is a short contract paragraph first — so a client that truncates a long
    /// description still shows the point — then the whole `larry.d.ts`, which is the cost code mode
    /// trades against a dozen separate tool definitions.
    pub fn tool(&self) -> Value {
        json!({
            "name": TOOL_NAME,
            "description": format!(
                "Runs one TypeScript script against Larry's library and returns what the script \
                 returns. One call reads the map, the due reviews and the plan, filters them, and \
                 logs two lines: the result and the logs are the only things that come back, so \
                 filter here instead of returning rows. Top-level `await` and `return` work. Bindings \
                 are read-only or validated writes: nothing here grades, records evidence, tells the \
                 learner something, raises a level or changes a phase — those are the direct tools. \
                 A refused call throws a `LarryRule` error whose message says what to write instead.\n\n{}",
                self.dts()
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "script": {
                        "type": "string",
                        "description": "The TypeScript to run, as a program body: top-level `await` and `return` are allowed."
                    },
                    "intent": {
                        "type": "string",
                        "description": "One line on what the script is for, kept in the session transcript."
                    }
                },
                "required": ["script"],
                "additionalProperties": false
            }
        })
    }

    /// Runs `script` (TypeScript or JavaScript) against `subject_dir` and returns what it produced.
    pub fn run(&self, subject_dir: &Path, script: &str, budget: Budget) -> RunReport {
        self.run_in(subject_dir, None, script, budget)
    }

    /// Runs `script` against `subject_dir`, defaulting unqualified objective lookups to
    /// `objective` when the session is pinned to one.
    pub fn run_in(
        &self,
        subject_dir: &Path,
        objective: Option<&str>,
        script: &str,
        budget: Budget,
    ) -> RunReport {
        let started = Instant::now();
        if let Err(refusal) = LarryHost::open(subject_dir) {
            return self.finish(
                started,
                script.len(),
                script.len(),
                Err(RunError {
                    kind: refusal.kind.to_owned(),
                    message: refusal.message,
                    line: None,
                    column: None,
                    suggestions: refusal.suggestions,
                }),
                Vec::new(),
                false,
            );
        }
        let host = LarryHost::with_kb(subject_dir, Arc::clone(&self.kb))
            .with_objective(objective.map(str::to_owned));
        if script.len() > budget.source_bytes {
            return self.finish(
                started,
                script.len(),
                script.len(),
                Err(RunError::plain(
                    "ScriptTooLarge",
                    format!(
                        "the script is {} bytes; the limit is {} bytes",
                        script.len(),
                        budget.source_bytes
                    ),
                )),
                Vec::new(),
                false,
            );
        }
        let javascript = match strip::erase_types(script) {
            Ok(javascript) => javascript,
            Err(error) => {
                return self.finish(
                    started,
                    script.len(),
                    script.len(),
                    Err(RunError {
                        kind: "TypeScript".to_owned(),
                        message: format!("{}:{}: {}", error.line, error.column, error.message),
                        line: Some(error.line),
                        column: Some(error.column),
                        suggestions: vec![
                            "the script is parsed as TypeScript; check the syntax around this line"
                                .to_owned(),
                        ],
                    }),
                    Vec::new(),
                    false,
                );
            }
        };
        // Bound once per run: the globals close over this subject and this registry, and the
        // registry is what makes the API the same text the model was shown.
        let registry = decls::registry();
        let runtime = Runtime::make()
            .limits(budget.engine())
            .globals(move |_run| [(API_GLOBAL, host.global(&registry))]);
        let outcome = runtime.execute(javascript.as_str());
        let value = match outcome.result {
            Ok(ref data) => Ok(data.to_json()),
            Err(ref diagnostic) => Err(RunError::from_diagnostic(diagnostic)),
        };
        self.finish(
            started,
            script.len(),
            javascript.len(),
            value,
            outcome.log_lines(),
            outcome.truncated,
        )
    }

    fn finish(
        &self,
        started: Instant,
        source_bytes: usize,
        script_bytes: usize,
        value: Result<Value, RunError>,
        logs: Vec<String>,
        truncated: bool,
    ) -> RunReport {
        let elapsed = started.elapsed();
        let elapsed_ms = elapsed.as_secs_f64() * 1000.0;
        self.runs.fetch_add(1, Ordering::Relaxed);
        self.spent_us
            .fetch_add(elapsed.as_micros() as u64, Ordering::Relaxed);
        RunReport {
            value,
            logs,
            truncated,
            elapsed_ms: (elapsed_ms * 10.0).round() / 10.0,
            source_bytes,
            script_bytes,
        }
    }

    /// Runs so far and the total time they took, in milliseconds.
    pub fn stats(&self) -> (u64, f64) {
        (
            self.runs.load(Ordering::Relaxed),
            self.spent_us.load(Ordering::Relaxed) as f64 / 1000.0,
        )
    }
}

impl Default for CodeMode {
    fn default() -> Self {
        Self::new()
    }
}
