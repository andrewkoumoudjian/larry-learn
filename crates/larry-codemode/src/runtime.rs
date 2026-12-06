//! Code mode itself: one tool, one sandbox, one script. `CodeMode` owns the engine, the binding
//! registry and the limits; `run` turns a model-written script into a JSON result plus logs.

use std::sync::Arc;
use std::time::Instant;

use psychoscript::{Clock, Diagnostic, Limits, Runtime};
use serde_json::{Value, json};

use crate::binding::Registry;
use crate::host::LarryHost;
use crate::strip;

/// The name the sandbox gives the API: `larry.kb.search("...")`.
pub const API_GLOBAL: &str = "larry";

/// The one MCP tool code mode exposes.
pub const TOOL_NAME: &str = "learn_code";

/// What the sandbox allows a script, per run.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    /// Active wall time a run may take, host calls included. Fires as `TimeoutExceeded`.
    pub time_ms: u64,
    /// The longest a script may compute between host calls (or from its start) before it is
    /// stopped as `SliceExceeded`: what stops `while (true) {}` even when it never calls the host.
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
        // A tutor's script filters a few hundred search hits and records a handful of evidence
        // entries; a second is generous for that, and short enough that a stuck run is a hiccup.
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
            // Wall time, not CPU: a host call that blocks the learner's UI must still run out.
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

    /// The tool result as the model receives it: the value, the logs, and nothing else.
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
    /// `ExecutionFailure`) or the kind a host failure named (`LarryRule`).
    pub kind: String,
    /// What Node would print for it: `name: message` and the stack, so the model sees the line it
    /// wrote.
    pub message: String,
    /// The innermost frame, when the engine knows it.
    pub line: Option<u32>,
    pub column: Option<u32>,
    /// What to do instead, when a host function offered it.
    pub suggestions: Vec<String>,
}

impl RunError {
    fn to_json(&self) -> Value {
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

/// Code mode: the registry the model is shown, the sandbox that runs what it writes.
pub struct CodeMode {
    runtime: Runtime,
    registry: Arc<Registry>,
    budget: Budget,
    /// Scripts run so far, and total time spent in them: what the app shows in a status line.
    runs: std::cell::Cell<u64>,
    spent_ms: std::cell::Cell<f64>,
}

impl CodeMode {
    /// A code mode over the sample Larry host.
    pub fn new() -> Self {
        Self::with_budget(Budget::default())
    }

    pub fn with_budget(budget: Budget) -> Self {
        let host = LarryHost::new();
        Self::with_host(host, budget)
    }

    /// A code mode over `host`, with `budget` enforced per run.
    pub fn with_host(host: LarryHost, budget: Budget) -> Self {
        let registry = Arc::new(host.registry());
        let per_run = Arc::clone(&registry);
        let runtime = Runtime::make()
            .limits(budget.engine())
            // Rebuilt per run, so a run can keep state in the run's metadata; the functions
            // themselves are the same ones.
            .globals(move |_run| [(API_GLOBAL, per_run.host_object())]);
        CodeMode {
            runtime,
            registry,
            budget,
            runs: std::cell::Cell::new(0),
            spent_ms: std::cell::Cell::new(0.0),
        }
    }

    pub fn budget(&self) -> Budget {
        self.budget
    }

    /// The contract the model reads: the generated `.d.ts`.
    pub fn dts(&self) -> String {
        self.registry.dts()
    }

    /// The single MCP tool, as `rmcp` would register it: name, description, JSON schema.
    ///
    /// The description carries the whole API, which is the cost code mode trades against ~15
    /// separate tool definitions; `crates/larry-mcp` can split it into a short description plus a
    /// `learn_code_help("larry.d.ts")` binding if the model prefers progressive disclosure.
    pub fn tool(&self) -> Value {
        json!({
            "name": TOOL_NAME,
            "description": format!(
                "Runs one script against the Larry API in a sandbox and returns what the script \
                 returns. Write TypeScript against the API below; the script's final value is the \
                 result, and `console.log(...)` lines come back as logs. Nothing else reaches you, \
                 so filter in the script: `const hits = larry.kb.search(q); return hits.slice(0,3)` \
                 costs three hits, not fifty.\n\n{}",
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

    /// Runs `script` (TypeScript or JavaScript) and returns what it produced.
    pub fn run(&self, script: &str) -> RunReport {
        let started = Instant::now();
        if script.len() > self.budget.source_bytes {
            return self.finish(
                started,
                script.len(),
                script.len(),
                Err(RunError::plain(
                    "ScriptTooLarge",
                    format!(
                        "the script is {} bytes; the limit is {} bytes",
                        script.len(),
                        self.budget.source_bytes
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
        let outcome = self.runtime.execute(javascript.as_str());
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
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        self.runs.set(self.runs.get() + 1);
        self.spent_ms.set(self.spent_ms.get() + elapsed_ms);
        RunReport {
            value,
            logs,
            truncated,
            elapsed_ms: (elapsed_ms * 10.0).round() / 10.0,
            source_bytes,
            script_bytes,
        }
    }

    /// Runs so far and the total time they took.
    pub fn stats(&self) -> (u64, f64) {
        (self.runs.get(), self.spent_ms.get())
    }
}

impl Default for CodeMode {
    fn default() -> Self {
        Self::new()
    }
}
