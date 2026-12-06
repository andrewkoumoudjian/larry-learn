//! Larry's question dock: the one question a tutor turn waits on (`SOCRATIC.md` §3.4), drawn with
//! opencode-rune's own question dock.
//!
//! When the tutor calls `learn_ask`, its turn blocks until the learner answers here. The dock takes
//! the composer's place, as opencode-rune's question and permission docks do, and it *is* the
//! official dock: the raised body, the answer rows with their mark and number key, the field and
//! the footer tray all come from `session_view::dock::question` (`classic`), so Larry's dock and
//! OpenCode's read as one component (`docs/larry/DESIGN.md` §1). What this crate adds sits inside
//! that idiom and nowhere else: a weak task label, *Think out loud*, confidence, and the command
//! bar's two ends.
//!
//! **The dock never cues the answer.** Before the learner answers it draws the prompt, the control
//! that fits the question's kind, *Think out loud* and confidence. It draws no subskill, no
//! "review" tag, no difficulty, no correctness hint, and never the tutor's reference answer or
//! rubric, which `learn_ask` commits before the question shows and the UI hides. A task label
//! appears only where the *task* has to be named to be done at all (Predict · Find the flaw ·
//! Explain it back · Apply it), and it comes from [`QuestionView::label`], which the library fills
//! from the move and only for those four: one weak line above the question, in sentence case, not
//! a badge. This is §1.4's rule in the view: the enemy is the illusion of understanding, and a
//! hint trades the learner's reasoning for recognition. What they recognise they need not derive;
//! what they need not derive they do not own (§1.1). The projection the dock is handed carries
//! nothing that could cue an answer, so the view has nothing to leak.
//!
//! # Shape
//!
//! - [`DockState`], [`DockEvent`], [`step`]: one explicit state machine, one question at a time,
//!   carrying only what is valid in each phase. Its events include every learner action and the
//!   host's own facts (`HostAck`, `UndoExpired`); its effects are returned for the host to run.
//! - [`Dock`]: the state, the per-question text editors, the stashed drafts, the assessment
//!   progress and whether several picks are allowed. Drafts live here so a session switch
//!   (Learn ⇄ Review) keeps what was written.
//! - [`AskHost`]: the object-safe boundary the host implements. [`dispatch`] moves the machine and
//!   runs its effects through it; the host sends the answer, opens the menu, steers the tutor.
//! - [`dock`]: the view. A thin generic wrapper at the `rune::El` edge, as Tier 2 allows, because
//!   Rune's callbacks are generic over the host type; everything it draws is the official dock's.
//!
//! # Wiring
//!
//! ```ignore
//! // In the host's view, where the composer would be while a request waits:
//! larry_ask::dock(self).unwrap_or_else(|| composer::view(self))
//! ```
//!
//! The host sets [`Dock::several`] from the question it holds (`correct.len() > 1`) — the
//! projection the dock gets has no correct answer, so this is the one thing about the control it
//! cannot work out for itself — and [`Dock::assessing`] for a sitting of the final assessment
//! (§3.4: a quiet surface, no per-question feedback, no command bar but *Save state*). It calls
//! [`Dock::switch_away`] when the session changes, keeps [`Dock::stashed`] across sessions, draws
//! the [`menu::menu`] its `…` hands it in [`AskHost::open_menu`] — then `dispatch`es the picked
//! [`Command`] — and runs the undo timer: `dispatch(.., DockEvent::UndoExpired)` after
//! [`UNDO_SECS`].

#![forbid(unsafe_code)]

pub mod keys;
pub mod machine;
pub mod menu;
mod view;

pub use larry_library::ask::{Answer, AskKind, AskOutcome, ChoiceOption, MAY_EXPLAIN_AFTER, Move, Question, QuestionView, Reference};
pub use machine::{Arrival, AssessProgress, Command, Dock, DockEffect, DockEvent, DockIntent, DockState, Draft, Edit, Field, Fields, Picks, Select, UNDO_SECS, Undo, step};
pub use view::{DOCK_W, dock};

use opencode_ui::palette::Pal;

/// What the dock needs from the app it lives in, object-safe so a host can be handed as
/// `&mut dyn AskHost` (Tier 2's boundary): the dock's data and theme, and the things it does with
/// the world.
pub trait AskHost: 'static {
    /// The dock's data.
    fn ask(&self) -> &Dock;
    /// The dock's data.
    fn ask_mut(&mut self) -> &mut Dock;
    /// The design tokens to draw with.
    fn palette(&self) -> Pal;

    /// Send the learner's answer to the `learn_ask` call waiting on it.
    fn submit(&mut self, answer: Answer);
    /// Turn a command into a steer message, a surface, or the save-state copy.
    fn intent(&mut self, intent: DockIntent);
    /// The learner dismissed the question: cancel the blocked `learn_ask`.
    fn cancel(&mut self, question: &str);
    /// The learner took back a reveal: withdraw the sent answer, and re-ask from a new angle.
    fn retract(&mut self, question: &str);
    /// Start the undo timer for `question`; `DockEvent::UndoExpired` follows after `secs`.
    fn undo_window(&mut self, question: &str, secs: f32);
    /// Open `menu` from the `…`, over the dock: the host's popup layer draws it and hands the
    /// picked item's id back through [`DockEvent::Command`] ([`menu::command`] reads it).
    fn open_menu(&mut self, menu: opencode_ui::popup::Menu, anchor: &str, tx: &mut rune::Tx);

    /// Follows a `larry-src:` link the learner clicked in a question's reference chips or in its
    /// prompt: a place in the subject's textbook, opened in the source viewer. Pointing is not
    /// telling (SOCRATIC.md §1), so a chip is a way into the book, never a hint. The default does
    /// nothing, so a dock with no source panel behind it leaves the chip inert.
    fn open_source_link(&mut self, link: &str, tx: &mut rune::Tx) {
        let _ = (link, tx);
    }

    /// Whether the free-answer and thinking fields spellcheck. On by default, as the composer's is.
    fn spellcheck(&self) -> bool {
        true
    }
}

/// Moves the machine by one event and runs its effects through `host`.
pub fn dispatch(host: &mut dyn AskHost, event: DockEvent) {
    let effects = {
        let dock = host.ask_mut();
        dock.dispatch(event)
    };
    run(host, effects);
}

/// Runs effects the host got from [`step`] itself.
pub fn run(host: &mut dyn AskHost, effects: Vec<DockEffect>) {
    for effect in effects {
        match effect {
            DockEffect::Submit(answer) => host.submit(answer),
            DockEffect::Intent(intent) => host.intent(intent),
            DockEffect::Cancel { question } => host.cancel(&question),
            DockEffect::Retract { question } => host.retract(&question),
            DockEffect::UndoWindow { question, secs } => host.undo_window(&question, secs),
        }
    }
}
