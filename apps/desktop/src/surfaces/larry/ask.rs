//! The question dock: `learn_ask`'s one question, answered in the composer's place
//! (`docs/larry/PRUNE.md` §4, `features/larry-ask`).
//!
//! The tutor's `learn_ask` call blocks in `crates/larry-mcp` on a question the app answers. This
//! module is the app's half of that: the poll below reads the MCP server's pending questions
//! (`LarryMcp::pending_questions`, reached through `servers::acp::mcp`), hands a new one to the
//! dock's machine, and answers it there — `answer_question` for an answer, `cancel_question` for a
//! dismissal. When the call returns, the question leaves the registry and the dock closes itself
//! with `DockEvent::HostAck`.
//!
//! The dock takes the composer's place, as opencode-rune's own question and permission docks do
//! (`session-view/src/dock`), so it is drawn from `composer_face` in `shell/view/composer.rs` —
//! one gated line there, the fallback left as it was. The dock's keys are the crate's own
//! (`larry_ask::keys`) and it draws nothing that could cue the answer (`SOCRATIC.md` §3.4).
//!
//! State is one slot: the [`Dock`] (its machine, its per-question editors, its stashed drafts),
//! the palette the composer's face last passed, and the undo window's deadline.

use std::cell::{Cell, RefCell};

use larry_ask::{AskHost, Dock, DockEvent, DockIntent, QuestionView};
use opencode_kernel::Slot;
use opencode_ui::palette::Pal;
use rune::Tx;

use crate::App;

/// The dock: its machine and the app's side of it.
pub struct Surface {
    /// The dock (`features/larry-ask`): one question, one draft, one answer.
    pub dock: Dock,
    /// The palette the composer's face last drew it with: [`AskHost::palette`] has no context to
    /// read the theme from.
    palette: Cell<Option<Pal>>,
    /// The question on the dock, as the MCP registry last named it: a new one arrives only when
    /// this differs.
    shown: RefCell<Option<String>>,
    /// *Just tell me*'s undo window: the question, and the frame clock it closes at.
    undo: RefCell<Option<(String, f64)>>,
}

impl Default for Surface {
    fn default() -> Self {
        Self { dock: Dock::default(), palette: Cell::new(None), shown: RefCell::new(None), undo: RefCell::new(None) }
    }
}

/// The dock's state.
pub(crate) static SURFACE: Slot<Surface> = Slot::new();

impl AskHost for App {
    /// A question's reference chip, or a link in its prompt: the source, in the side pane.
    fn open_source_link(&mut self, link: &str, _tx: &mut rune::Tx) {
        super::sources::open_source_link(self, link);
    }

    fn ask(&self) -> &Dock {
        &self.kernel.slots.get(&SURFACE).dock
    }

    fn ask_mut(&mut self) -> &mut Dock {
        &mut self.kernel.slots.get_mut(&SURFACE).dock
    }

    fn palette(&self) -> Pal {
        self.kernel.slots.untracked(&SURFACE).palette.get().unwrap_or_else(|| *crate::palette::pal(false))
    }

    /// The learner's answer to the blocked `learn_ask`.
    fn submit(&mut self, answer: larry_ask::Answer) {
        answer_learn_ask(&answer);
        self.kernel.slots.touch(&SURFACE);
    }

    fn intent(&mut self, intent: DockIntent) {
        match intent {
            // A steer, not a mode: the learner's next prompt says what to change about the
            // sitting (`SOCRATIC.md` §3.4).
            DockIntent::Harder { .. } => self.steer("Ask me something harder."),
            DockIntent::Easier { .. } => self.steer("Ask me something easier."),
            DockIntent::ShowProgress => crate::surfaces::larry::lesson::show(self),
            // The save-state block is `learn_state_export`'s, a tool call the tutor makes; the dock
            // cannot copy it without one (`REPORT`).
            DockIntent::SaveState => {}
        }
    }

    fn cancel(&mut self, question: &str) {
        cancel_learn_ask(question);
        self.kernel.slots.untracked(&SURFACE).shown.replace(None);
        self.kernel.slots.untracked(&SURFACE).undo.replace(None);
        self.kernel.slots.touch(&SURFACE);
    }

    /// Taking back a reveal would need the `learn_ask` call to un-return, which the MCP registry
    /// does not offer: the dock keeps the learner's draft so the next angle starts from it.
    fn retract(&mut self, _question: &str) {}

    fn undo_window(&mut self, question: &str, secs: f32) {
        let deadline = *self.clock + f64::from(secs);
        self.kernel.slots.untracked(&SURFACE).undo.replace(Some((question.to_owned(), deadline)));
    }

    fn open_menu(&mut self, menu: opencode_ui::popup::Menu, anchor: &str, tx: &mut Tx) {
        let anchor = anchor.to_owned();
        crate::popup::open_drawn(self, menu, anchor, tx, |s: &mut App, picked, tx| {
            let Some(command) = picked.and_then(larry_ask::menu::command) else { return };
            tx.instant();
            larry_ask::dispatch(s, DockEvent::Command(command));
        });
    }

    fn spellcheck(&self) -> bool {
        self.settings.spellcheck
    }
}

/// The composer's face while a `learn_ask` waits: the dock, or nothing for the fallback.
pub(crate) fn face(s: &App, p: &Pal) -> Option<Vec<rune::El>> {
    s.kernel.slots.untracked(&SURFACE).palette.set(Some(*p));
    larry_ask::dock(s).map(|dock| vec![dock])
}

/// Whether the dock is the composer's face right now, so the card steps back for it.
pub(crate) fn bare(s: &App) -> bool {
    larry_ask::dock(s).is_some()
}

/// The dock's poll: a new question from the MCP server, the closed one's `HostAck`, and the undo
/// window's deadline.
pub(crate) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    undo(s);
    // `--larry-dock`: the dock's face with no agent behind it, for a shot.
    if super::docks_anyway() && s.kernel.slots.untracked(&SURFACE).shown.borrow().clone().is_none() {
        stage(s, sample());
        tx.animated();
        return true;
    }
    pending(s, tx)
}

/// The questions the app's `learn_ask` calls are blocked on: a new one goes to the dock, and the
/// dock closes when the call returns.
#[cfg(not(target_arch = "wasm32"))]
fn pending(s: &mut App, tx: &mut Tx) -> bool {
    let Some(mcp) = super::seam::mcp() else { return false };
    let waiting = mcp.pending_questions();
    let arrived = waiting.last().map(|question| question.view.clone());
    let shown = s.kernel.slots.untracked(&SURFACE).shown.borrow().clone();
    match arrived {
        Some(view) if shown.as_deref() != Some(view.question_id.as_str()) => {
            s.kernel.slots.untracked(&SURFACE).shown.replace(Some(view.question_id.clone()));
            s.kernel.slots.get_mut(&SURFACE).dock.arrive_again(view);
            tx.animated();
            true
        }
        // `learn_ask` returned: the dock is done with the question that was on it.
        None if shown.is_some() => {
            s.kernel.slots.untracked(&SURFACE).shown.replace(None);
            s.kernel.slots.get_mut(&SURFACE).dock.dispatch(DockEvent::HostAck);
            tx.animated();
            true
        }
        _ => false,
    }
}

/// A browser build runs no agent: no `learn_ask` is ever waiting, so the dock only ever shows what
/// `--larry-dock` staged.
#[cfg(target_arch = "wasm32")]
fn pending(_s: &mut App, _tx: &mut Tx) -> bool {
    false
}

/// Answers the blocked `learn_ask` through the app's server (`LarryMcp::answer_question`).
#[cfg(not(target_arch = "wasm32"))]
fn answer_learn_ask(answer: &larry_ask::Answer) {
    let Some(mcp) = super::seam::mcp() else { return };
    if let Err(error) = mcp.answer_question(&answer.question_id, answer.clone()) {
        // The registry refused it (already settled, or the answer does not fit the question): the
        // dock has already sent it, so the next poll closes it.
        eprintln!("larry: the answer to {} was refused: {error:?}", answer.question_id);
    }
}

#[cfg(target_arch = "wasm32")]
fn answer_learn_ask(_answer: &larry_ask::Answer) {}

/// Dismisses the blocked `learn_ask` (`LarryMcp::cancel_question`).
#[cfg(not(target_arch = "wasm32"))]
fn cancel_learn_ask(question: &str) {
    if let Some(mcp) = super::seam::mcp() {
        mcp.cancel_question(question);
    }
}

#[cfg(target_arch = "wasm32")]
fn cancel_learn_ask(_question: &str) {}

/// `DockEvent::UndoExpired` once *Just tell me*'s window has closed.
fn undo(s: &mut App) {
    let Some((_, deadline)) = s.kernel.slots.untracked(&SURFACE).undo.borrow().clone() else { return };
    if *s.clock < deadline {
        return;
    }
    s.kernel.slots.untracked(&SURFACE).undo.replace(None);
    larry_ask::dispatch(s, DockEvent::UndoExpired);
}

/// The question `--larry-dock` asks: a predict, in the dock's own words, with nothing committed
/// behind it (no subskill, no correct answer, no rubric reaches the view).
fn sample() -> QuestionView {
    use larry_ask::{AskKind, ChoiceOption};
    QuestionView {
        question_id: "q_demo_1".to_owned(),
        seq: 1,
        label: Some("Predict".to_owned()),
        kind: AskKind::Choice,
        prompt: "A matrix has a null space bigger than {0}. What does that tell you about its eigenvectors?".to_owned(),
        options: vec![
            ChoiceOption::new("a", "There are more eigenvectors than columns"),
            ChoiceOption::new("b", "It has an eigenvalue of zero"),
            ChoiceOption::new("c", "Nothing yet — write down what null space means first"),
        ],
        widget: None,
        refs: Vec::new(),
    }
}

/// A story's stage, or a fixture: the question `view` posed, on the dock, with no MCP server
/// behind it. The live path is [`poll`]; this is how a shot or a demo shows the face.
pub(crate) fn stage(s: &mut App, view: QuestionView) {
    s.kernel.slots.untracked(&SURFACE).shown.replace(Some(view.question_id.clone()));
    s.kernel.slots.get_mut(&SURFACE).dock.arrive_again(view);
}

impl App {
    /// The steer a command-bar button sends: the completion of the learner's own sentence, left
    /// in the composer unsent.
    fn steer(&mut self, text: &str) {
        let edit = session_view::composer::ComposerHost::composer_edit_mut(self);
        if !edit.text.trim().is_empty() && !edit.text.ends_with('\n') {
            edit.text.push('\n');
        }
        edit.text.push_str(text);
        self.kernel.slots.touch(&SURFACE);
    }
}
