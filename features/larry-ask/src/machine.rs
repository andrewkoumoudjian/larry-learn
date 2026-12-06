//! The dock's state machine: one question, one draft, one answer.
//!
//! `DockState` carries only what is valid in each phase, so "submitted but editable" or "revealed
//! with two drafts" cannot be written down. [`step`] is the only transition function: it takes the
//! event and returns what the host must do, and does nothing itself. The 2 s undo window is a timer
//! the host runs, and it arrives back as [`DockEvent::UndoExpired`] like any other completion.

use std::collections::HashMap;

use larry_library::ask::{Answer, AskKind, QuestionView};
use rune::TextEdit;

/// How long *Just tell me* stays undoable.
pub const UNDO_SECS: f32 = 2.0;

/// The one field a learner can type in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    /// A free answer.
    Answer,
    /// *Think out loud*.
    Thinking,
}

/// The per-question editors. Rune's text field binds to a `TextEdit` in the host's state and edits
/// it in place, so the live buffer lives here, keyed by question; [`Draft`] keeps the plain strings
/// that are persisted.
#[derive(Debug, Default)]
pub struct Fields(HashMap<(String, Field), TextEdit>);

impl Fields {
    /// The editor for `question`'s `field`, empty the first time it is asked for.
    pub fn edit_mut(&mut self, question: &str, field: Field) -> &mut TextEdit {
        self.0.entry((question.to_owned(), field)).or_default()
    }

    /// The editor for `question`'s `field`, if the learner has typed in it.
    pub fn get(&self, question: &str, field: Field) -> Option<&TextEdit> {
        self.0.get(&(question.to_owned(), field))
    }

    /// Its text, or nothing typed yet.
    pub fn text(&self, question: &str, field: Field) -> String {
        self.get(question, field).map_or_else(String::new, |edit| edit.text.clone())
    }

    /// Drops `question`'s editors: its answer is in.
    pub fn forget(&mut self, question: &str) {
        self.0.retain(|(q, _), _| q != question);
    }

    /// Puts a draft back in the fields it was typed in.
    ///
    /// The state's [`Draft`] is plain data the host persists; the words the field shows live in
    /// `TextEdit`. A draft restored from the stash therefore has to be seeded here as well, or the
    /// dock draws an empty box above an answer that is still there. A field the learner has already
    /// typed in keeps what it holds: the live buffer is newer than the draft.
    pub fn seed(&mut self, question: &str, draft: &Draft) {
        for (field, text) in [(Field::Answer, &draft.text), (Field::Thinking, &draft.thinking)] {
            if text.is_empty() {
                continue;
            }
            let key = (question.to_owned(), field);
            if self.0.get(&key).is_some_and(|edit| !edit.text.is_empty()) {
                continue;
            }
            self.0.insert(key, TextEdit::new(text.clone()));
        }
    }
}

/// A question's answer as it is being written. Plain data: the host persists it, which is how a
/// draft survives switching from Learn to Review and back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    /// The free answer, as typed.
    pub text: String,
    /// *Think out loud*.
    pub thinking: String,
    /// The optional extras are open: *Think out loud*, and under it the confidence row when the
    /// question's kind doesn't ask for one. Collapsed at rest; they never open themselves.
    pub extras_open: bool,
    /// The chosen options' ids, in the order they were picked (`Answer::selected`).
    pub selected: Vec<String>,
    /// 1–5, as `Answer::with_confidence` takes it.
    pub confidence: Option<u8>,
}

impl Draft {
    /// The draft an already-sent answer came from, to hand back on undo.
    pub fn of(answer: &Answer) -> Draft {
        Draft {
            text: answer.text.clone(),
            thinking: answer.thinking.clone().unwrap_or_default(),
            extras_open: answer.thinking.is_some() || answer.confidence.is_some(),
            selected: answer.selected.clone(),
            confidence: answer.confidence,
        }
    }

    /// Whether there is enough here to answer with. Nothing vague: a free answer needs words in it,
    /// a choice needs a pick, a confidence needs a number.
    pub fn ready(&self, view: &QuestionView) -> bool {
        match view.kind {
            AskKind::Choice => !self.selected.is_empty(),
            AskKind::Free => !self.text.trim().is_empty(),
            AskKind::Confidence => self.confidence.is_some(),
        }
    }

    /// The answer `view` asked for, from this draft. `revealed` is *Just tell me*.
    pub fn answer(&self, view: &QuestionView, revealed: bool) -> Answer {
        let mut answer = Answer::new(view.question_id.clone());
        let text = self.text.trim();
        if !text.is_empty() {
            answer = answer.with_text(text);
        }
        if !self.selected.is_empty() {
            answer = answer.with_selected(self.selected.clone());
        }
        let thinking = self.thinking.trim();
        if !thinking.is_empty() {
            answer = answer.with_thinking(thinking);
        }
        if let Some(confidence) = self.confidence {
            answer = answer.with_confidence(confidence);
        }
        if revealed {
            answer = answer.revealed();
        }
        answer
    }
}

/// The undo window after *Just tell me*, as a state rather than a flag: `Open` takes it back,
/// `Expired` does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undo {
    Open,
    Expired,
}

/// The dock. One question at a time, as `SOCRATIC.md` §3.4 requires: the tutor asks ONE question
/// and waits, so the dock never queues them.
#[derive(Debug, Default)]
pub enum DockState {
    #[default]
    Idle,
    /// Waiting on the learner.
    Asking { view: Box<QuestionView>, draft: Draft },
    /// The answer is with the host (`learn_ask` has not returned yet).
    Submitting { view: Box<QuestionView>, answer: Answer },
    /// *Just tell me*: sent, and undoable while its window is open.
    Revealed { view: Box<QuestionView>, answer: Answer, undo: Undo },
    /// The learner dismissed it; nothing else happens until the host takes the dock down.
    Cancelled { view: Box<QuestionView> },
}

impl DockState {
    /// The question on the dock, in any phase.
    pub fn view(&self) -> Option<&QuestionView> {
        match self {
            DockState::Idle => None,
            DockState::Asking { view, .. } | DockState::Submitting { view, .. } | DockState::Revealed { view, .. } | DockState::Cancelled { view } => Some(view),
        }
    }

    /// The draft, while the learner can still write in it.
    pub fn draft(&self) -> Option<&Draft> {
        match self {
            DockState::Asking { draft, .. } => Some(draft),
            _ => None,
        }
    }

    /// The draft, while the learner can still write in it.
    pub fn draft_mut(&mut self) -> Option<&mut Draft> {
        match self {
            DockState::Asking { draft, .. } => Some(draft),
            _ => None,
        }
    }

    /// Whether an answer can be given right now.
    pub fn live(&self) -> bool {
        matches!(self, DockState::Asking { .. })
    }
}

/// A learner action, or a host fact, that moves the dock.
#[derive(Clone, Debug, PartialEq)]
pub enum DockEvent {
    /// `learn_ask` was called: the question, and the draft for it if the host still has one.
    QuestionArrived(Box<Arrival>),
    Edit(Edit),
    ToggleThinking,
    Select(Select),
    /// The submit key, or the dock's Answer button.
    Submit,
    /// A command bar button.
    Command(Command),
    /// *Just tell me*: send the answer marked `revealed`, and offer to take it back for 2 s.
    JustTellMe,
    UndoReveal,
    /// Escape, or the host's own dismissal.
    Cancelled,
    /// `learn_ask` returned: the dock is done with this question.
    HostAck,
    /// The undo window closed.
    UndoExpired,
}

/// What arrives with a question: the projection to draw, and the draft its host kept for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Arrival {
    pub view: QuestionView,
    pub draft: Option<Draft>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Answer(String),
    Thinking(String),
    /// A confidence step, 1–5.
    Confidence(u8),
}

/// A pick, by option id as [`QuestionView::options`] names it.
#[derive(Clone, Debug, PartialEq)]
pub enum Select {
    /// A radio: this option and no other.
    One(String),
    /// A checkbox: add or remove this option.
    Toggle(String),
}

/// The command bar's buttons. Only [`Command::SaveState`] is offered in an assessment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Harder,
    Easier,
    ShowProgress,
    SaveState,
}

impl Command {
    /// Its label on the dock.
    pub fn label(self) -> &'static str {
        match self {
            Command::Harder => "Harder",
            Command::Easier => "Easier",
            Command::ShowProgress => "Show progress",
            Command::SaveState => "Save state",
        }
    }
}

/// What the host does for a transition. Returned, never done here.
#[derive(Clone, Debug, PartialEq)]
pub enum DockEffect {
    /// Send this answer to the blocked `learn_ask`.
    Submit(Answer),
    /// A command bar intent: the host turns it into a steer message or opens a surface.
    Intent(DockIntent),
    /// The learner dismissed the question: `learn_ask` is cancelled.
    Cancel { question: String },
    /// The learner took back a reveal: withdraw the answer, and re-ask from a new angle.
    Retract { question: String },
    /// Start the 2 s undo timer; [`DockEvent::UndoExpired`] follows.
    UndoWindow { question: String, secs: f32 },
}

/// The command bar's commands (`SOCRATIC.md` §3.4), and what *Just tell me* means for the tutor.
#[derive(Clone, Debug, PartialEq)]
pub enum DockIntent {
    /// Heat up the next question.
    Harder { question: String },
    /// Cool it down.
    Easier { question: String },
    /// Show the skill map's levels: a surface, and a steer the tutor need not see.
    ShowProgress,
    /// Copy the save-state block (§3.3 `learn_state_export`).
    SaveState,
}

/// How far an assessment sitting has got: `Question n of m` on the quiet surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssessProgress {
    pub index: usize,
    pub total: usize,
    badge: &'static str,
}

impl AssessProgress {
    /// Progress for the sitting's `index`-th question of `total` (zero-based).
    pub fn new(index: usize, total: usize) -> AssessProgress {
        AssessProgress { index, total, badge: assessing_badge() }
    }

    /// "Question 2 of 7".
    pub fn label(&self) -> String {
        format!("Question {} of {}", self.index + 1, self.total)
    }

    /// The phase badge the quiet surface wears: `larry_library::phase::Phase::badge()`.
    pub fn badge(&self) -> &'static str {
        self.badge
    }
}

/// `Phase::Assessing`'s badge text, from the one place that spells it.
fn assessing_badge() -> &'static str {
    use larry_library::phase::Phase;
    Phase::Assessing { run_id: String::new(), started_at: String::new() }.badge()
}

/// The dock's data: the state, the editors, the stashed drafts and how the sitting is going.
#[derive(Debug, Default)]
pub struct Dock {
    pub state: DockState,
    pub fields: Fields,
    /// Drafts of questions not on the dock, by question id: what makes a draft outlive a session.
    pub stashed: HashMap<String, Draft>,
    /// `Some` while the learner is in the final assessment (§3.4: a quiet surface).
    pub assess: Option<AssessProgress>,
    /// Several answers may be right. The host sets it from the question it holds
    /// (`correct.len() > 1`); the projection the dock gets carries no correct answer, so this is
    /// the one thing about the control's shape the view cannot work out and must be told. It names
    /// the control, not the answer: a find-the-flaw question with three flaws has to say so, and
    /// no option is identified either way.
    pub multi: bool,
}

impl Dock {
    /// A fresh dock.
    pub fn new() -> Dock {
        Dock::default()
    }

    /// Whether several answers may be right, as the host knows from the question's `correct` list.
    pub fn several(mut self, multi: bool) -> Dock {
        self.multi = multi;
        self
    }

    /// The assessment surface, with its progress.
    pub fn assessing(mut self, progress: AssessProgress) -> Dock {
        self.assess = Some(progress);
        self
    }

    /// `learn_ask` arrived: hand the dock the question and, if the host kept one, its draft.
    pub fn arrive(&mut self, view: QuestionView, draft: Option<Draft>) {
        self.dispatch(DockEvent::QuestionArrived(Box::new(Arrival { view, draft })));
    }

    /// The same, taking the draft from the stash by question id.
    pub fn arrive_again(&mut self, view: QuestionView) {
        let draft = self.stashed.remove(&view.question_id);
        self.arrive(view, draft);
    }

    /// The sitting moved on: the draft goes to the stash, so coming back to this question finds
    /// what was written. Call it before replacing `state`.
    pub fn leave(&mut self) {
        if let DockState::Asking { view, draft } = &self.state {
            self.stashed.insert(view.question_id.clone(), draft.clone());
        }
    }

    /// Switching sessions (Learn ⇄ Review): the draft is stashed and the dock empties.
    pub fn switch_away(&mut self) {
        self.leave();
        self.state = DockState::Idle;
    }

    /// Runs an event and returns what the host must do. In an assessment sitting the command bar's
    /// commands are refused here too, so a stray shortcut cannot reveal an answer mid-assessment.
    pub fn dispatch(&mut self, event: DockEvent) -> Vec<DockEffect> {
        if self.assess.is_some() && !assessment_allows(&event) {
            return Vec::new();
        }
        // A question that arrives with a draft has to find that draft in the field it was typed
        // in: the words live in `TextEdit`, not in the state (`Fields::seed`).
        if let DockEvent::QuestionArrived(arrival) = &event {
            let question = arrival.view.question_id.clone();
            match arrival.draft.as_ref() {
                Some(draft) => self.fields.seed(&question, draft),
                None => self.fields.forget(&question),
            }
        }
        let effects = step(&mut self.state, event);
        if matches!(self.state, DockState::Idle) {
            self.fields = Fields::default();
        }
        effects
    }

    /// Whether the question on the dock takes several picks.
    pub fn picks(&self) -> Picks {
        if self.multi { Picks::Many } else { Picks::One }
    }
}

/// How many of a question's options an answer may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picks {
    One,
    Many,
}

/// The events an assessment sitting takes: answering, writing and closing. Nothing that reveals,
/// eases, heats up or reports.
fn assessment_allows(event: &DockEvent) -> bool {
    !matches!(event, DockEvent::JustTellMe | DockEvent::UndoReveal | DockEvent::UndoExpired | DockEvent::Command(Command::Harder | Command::Easier | Command::ShowProgress))
}

/// The one transition function.
pub fn step(state: &mut DockState, event: DockEvent) -> Vec<DockEffect> {
    let current = std::mem::replace(state, DockState::Idle);
    let (next, effects) = transition(current, event);
    *state = next;
    effects
}

fn transition(state: DockState, event: DockEvent) -> (DockState, Vec<DockEffect>) {
    use DockEvent as E;
    match (state, event) {
        // A question replaces whatever was on the dock: exactly one at a time.
        (_, E::QuestionArrived(arrival)) => {
            let Arrival { view, draft } = *arrival;
            (DockState::Asking { view: Box::new(view), draft: draft.unwrap_or_default() }, Vec::new())
        }
        (DockState::Asking { view, mut draft }, E::Edit(edit)) => {
            match edit {
                Edit::Answer(text) => draft.text = text,
                Edit::Thinking(text) => {
                    draft.extras_open = true;
                    draft.thinking = text;
                }
                Edit::Confidence(step) => draft.confidence = Some(step.clamp(1, 5)),
            }
            (DockState::Asking { view, draft }, Vec::new())
        }
        (DockState::Asking { view, mut draft }, E::ToggleThinking) => {
            draft.extras_open = !draft.extras_open;
            (DockState::Asking { view, draft }, Vec::new())
        }
        (DockState::Asking { view, mut draft }, E::Select(select)) => {
            if view.kind == AskKind::Choice {
                match select {
                    Select::One(id) if view.options.iter().any(|option| option.id == id) => draft.selected = vec![id],
                    Select::Toggle(id) if view.options.iter().any(|option| option.id == id) => {
                        if let Some(at) = draft.selected.iter().position(|chosen| *chosen == id) {
                            draft.selected.remove(at);
                        } else {
                            draft.selected.push(id);
                        }
                    }
                    _ => {}
                }
            }
            (DockState::Asking { view, draft }, Vec::new())
        }
        (DockState::Asking { view, draft }, E::Command(command)) => {
            let question = view.question_id.clone();
            let intent = match command {
                Command::Harder => DockIntent::Harder { question },
                Command::Easier => DockIntent::Easier { question },
                Command::ShowProgress => DockIntent::ShowProgress,
                Command::SaveState => DockIntent::SaveState,
            };
            (DockState::Asking { view, draft }, vec![DockEffect::Intent(intent)])
        }
        // A draft that cannot answer sends nothing: the dock's Answer button is off for it too.
        (DockState::Asking { view, draft }, E::Submit) => {
            if draft.ready(&view) {
                let answer = draft.answer(&view, false);
                (DockState::Submitting { view, answer: answer.clone() }, vec![DockEffect::Submit(answer)])
            } else {
                (DockState::Asking { view, draft }, Vec::new())
            }
        }
        (DockState::Asking { view, draft }, E::JustTellMe) => {
            let answer = draft.answer(&view, true);
            let question = view.question_id.clone();
            (DockState::Revealed { view, answer: answer.clone(), undo: Undo::Open }, vec![DockEffect::Submit(answer), DockEffect::UndoWindow { question, secs: UNDO_SECS }])
        }
        (DockState::Asking { view, .. }, E::Cancelled) => {
            let question = view.question_id.clone();
            (DockState::Cancelled { view }, vec![DockEffect::Cancel { question }])
        }
        // Inside its window the reveal goes back to a question, with the answer as the draft.
        (DockState::Revealed { view, answer, undo: Undo::Open }, E::UndoReveal) => {
            let question = view.question_id.clone();
            let draft = Draft::of(&answer);
            (DockState::Asking { view, draft }, vec![DockEffect::Retract { question }])
        }
        (DockState::Revealed { view, answer, undo: Undo::Open }, E::UndoExpired) => (DockState::Revealed { view, answer, undo: Undo::Expired }, Vec::new()),
        (DockState::Idle, E::Cancelled) => (DockState::Idle, Vec::new()),
        // `learn_ask` returned, or the host took the dock down.
        (_, E::HostAck) => (DockState::Idle, Vec::new()),
        (state, _) => (state, Vec::new()),
    }
}
