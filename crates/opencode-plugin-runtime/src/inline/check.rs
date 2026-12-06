//! The headless gate: compile an inline script and render it once in each theme with no window, so
//! a widget a model is about to paste into a reply is known to run (`docs/larry/VIZ.md` §1).

use std::fmt;

use super::budget::Counts;
use super::error::InlineError;
use super::script::InlineScript;

/// What a check should do beyond the defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckOpts {
    /// Render in this theme only; both themes when `None`, which is what an agent's
    /// `learn_viz_check` tool does.
    pub dark: Option<bool>,
}

/// What a check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckReport {
    /// Whether the script compiled and rendered in every theme asked for.
    pub ok: bool,
    /// The errors it has, line-numbered, in the order they were found.
    pub errors: Vec<InlineError>,
    /// What the last render built (all zero when it never rendered).
    pub counts: Counts,
    /// The source's size in bytes, to compare against the budget.
    pub bytes: usize,
}

impl CheckReport {
    /// The lines its author reads: `ok: …` or one error per line.
    pub fn message(&self) -> String {
        if self.ok {
            return format!(
                "ok: {} bytes, {} nodes, {} sliders, {} canvases and plots",
                self.bytes, self.counts.nodes, self.counts.sliders, self.counts.figures
            );
        }
        self.errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
    }
}

impl fmt::Display for CheckReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

/// Compiles `source` and renders it once in each theme `opts` asks for, with no window, no GPU and
/// nothing to clean up.
///
/// This is the gate a model's own tool runs before it sends a fenced widget in a reply, and the same
/// gate a timeline's first frame runs: **stable signature**, `check(source, CheckOpts)` in,
/// [`CheckReport`] out. Errors carry the fence body's line numbers, so its author can fix the line it
/// wrote.
pub fn check(source: &str, opts: CheckOpts) -> CheckReport {
    let bytes = source.len();
    let failed = |errors: Vec<InlineError>| CheckReport { ok: false, errors, counts: Counts::default(), bytes };
    if source.trim().is_empty() {
        return failed(vec![InlineError::bare("an inline script needs a module that exports { render(view) }")]);
    }
    let script = match InlineScript::compile(source) {
        Ok(script) => script,
        Err(errors) => return failed(errors),
    };
    let themes = match opts.dark {
        Some(dark) => vec![dark],
        None => vec![false, true],
    };
    for dark in themes {
        script.render(dark, 0.0);
        if let Some(errors) = script.error() {
            return failed(errors);
        }
    }
    CheckReport { ok: true, errors: Vec::new(), counts: script.counts(), bytes }
}
