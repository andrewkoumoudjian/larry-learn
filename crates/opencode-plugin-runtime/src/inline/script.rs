//! One compiled inline script: a sandboxed module, the frame clock it draws on, and the budget it
//! draws inside.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rune::{El, Tx};
use rune_psychoscript::{LogLevel, Script};

use super::budget::{BUDGET, Counts};
use super::error::{self, InlineError};
use super::sandbox;

/// The surface an inline script's module exports.
const RENDER: &str = "render";

/// A reply's fenced module, compiled and running in its own sandbox.
///
/// The transcript owns the source — so the widget survives reload and session/load replay — and
/// this owns the one script instance it becomes. `render` draws a frame, `poll` runs the work that
/// frame is due (a timer, a promise, a slider's handler), and both read the same frame clock.
pub struct InlineScript {
    script: Script,
    source: String,
    counts: Rc<Cell<Counts>>,
    errors: Rc<RefCell<Option<String>>>,
    /// The frame clock the script last saw, so a `render` after its frame's `poll` never runs the
    /// frame twice.
    clock: Cell<Option<f64>>,
    /// `Script::render_uncached` is the one call that needs the host's state type, so it is
    /// monomorphised once, here, at compile.
    draw: fn(&Script, bool) -> El,
}

impl InlineScript {
    /// Compiles `source` as a headless script: the host state its contract nodes attach their
    /// handlers to is `()`, so nothing dispatches into a window (that is [`Self::compile_for`]).
    pub fn compile(source: &str) -> Result<InlineScript, Vec<InlineError>> {
        InlineScript::compile_for::<()>(source)
    }

    /// Compiles `source` for a host whose window state is `S`: the contract nodes attach their
    /// handlers to `S`, so a slider's `onChange` runs on the app that draws it.
    pub fn compile_for<S: 'static>(source: &str) -> Result<InlineScript, Vec<InlineError>> {
        if let Some(line) = BUDGET.source_over(source.len()) {
            return Err(vec![InlineError::bare(format!("over budget: {line}"))]);
        }
        if let Some(message) = sandbox::stray_require(source) {
            return Err(vec![InlineError::bare(message)]);
        }
        let counts = Rc::new(Cell::new(Counts::default()));
        let errors = Rc::new(RefCell::new(None));
        let logged = errors.clone();
        let options = sandbox::options::<S>(counts.clone()).on_log(move |level, line| {
            if level == LogLevel::Error {
                *logged.borrow_mut() = Some(line.to_owned());
            }
        });
        let script = Script::with_options("inline", sandbox::sources(source), options);
        let inline = InlineScript {
            script,
            source: source.to_owned(),
            counts,
            errors,
            clock: Cell::new(None),
            draw: |script, dark| script.render_uncached::<S>(RENDER, dark),
        };
        match inline.error() {
            Some(errors) => Err(errors),
            None => Ok(inline),
        }
    }

    /// The script's nodes for `dark`, `now` seconds into the frame clock (`ui.now()`).
    pub fn render(&self, dark: bool, now: f64) -> El {
        self.tick(now);
        crate::viz::tick(now);
        (self.draw)(&self.script, dark)
    }

    /// Runs the work the frame at `now` is due; true when the script did something.
    pub fn poll(&self, now: f64, tx: &mut Tx) -> bool {
        self.clock.set(Some(now));
        crate::viz::tick(now);
        self.script.poll(now, tx)
    }

    /// Why the script can't draw, once that is known: a compile error, or the first error its
    /// renders logged (a budget it went over, a prop the contract doesn't know).
    pub fn error(&self) -> Option<Vec<InlineError>> {
        if let Some(err) = self.script.error() {
            return Some(error::read(&err.message));
        }
        let logged = self.errors.borrow().clone()?;
        Some(error::read(&logged))
    }

    /// What its last render built.
    pub fn counts(&self) -> Counts {
        self.counts.get()
    }

    /// The fenced source, as the transcript stores it.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Advances the clock without running anything, so a `render` on a frame whose `poll` ran
    /// already never runs it twice.
    fn tick(&self, now: f64) {
        if self.clock.get() != Some(now) {
            self.poll(now, &mut Tx::default());
        }
    }
}
