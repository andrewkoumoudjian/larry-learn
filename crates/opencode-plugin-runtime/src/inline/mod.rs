//! A PsychoScript module that arrives in a reply instead of from a plugin folder: one small widget
//! a model writes inline, hosted on the same VM, contract nodes, palette and watchdog as every
//! plugin surface (`docs/larry/VIZ.md`).
//!
//! - [`compile`] turns a reply's fenced source into an [`InlineScript`], or into line-numbered
//!   [`InlineError`]s.
//! - [`InlineScript::render`] and [`InlineScript::poll`] are the frame: `render(dark, now)` draws it,
//!   `poll(now, tx)` runs the work that frame is due, and `view.now()` is the clock both read.
//! - [`check`] is the headless gate a model's tool runs before the reply is sent: compile, render
//!   once in each theme with no window or GPU, and report the budget it used.
//!
//! The budget ([`BUDGET`], `docs/larry/VIZ.md` §4) is enforced as the script draws: it stops at the
//! node that went over and says which limit it broke, never truncating what it built. The sandbox
//! ([`sandbox`]) gives the module `@rune/ui` and `view` and nothing else.
//!
//! Nothing here is specific to one app or one product: any host that renders replies can carry a
//! live widget this way, and Larry Learn is simply its first user.

#![forbid(unsafe_code)]

pub mod budget;
pub mod check;
pub mod error;
pub mod sandbox;
mod script;

pub use budget::{BUDGET, Budget, Counts};
pub use check::{CheckOpts, CheckReport, check};
pub use error::InlineError;
pub use script::InlineScript;

/// Compiles a reply's fenced module into a live script, or the errors its source has.
///
/// The script runs headless (its nodes' handlers attach to no window); a host that draws it in a
/// window compiles with [`InlineScript::compile_for`] and its own state type, so a slider's
/// `onChange` runs on that app.
pub fn compile(source: &str) -> Result<InlineScript, Vec<InlineError>> {
    InlineScript::compile(source)
}
