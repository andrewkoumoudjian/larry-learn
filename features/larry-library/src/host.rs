//! The host boundary: what the library views read, and what they ask the app shell to do.
//!
//! [`LibraryHost`] is object-safe, so `apps/desktop`'s adapter can hand `&dyn LibraryHost` to any
//! view helper and keep its own state in an `opencode_kernel::Slot`. Views take the host generically
//! only where `rune::El` handlers need `S: 'static` (`on_press_tx`), never in a leaf.
//!
//! The learner's choices come back as [`Intent`]s, carried out of the machine in
//! [`crate::Effects`](rune::machine::Effects) and forwarded to [`LibraryHost::intent`]. Creating a
//! subject, starting a session and opening a transcript are the shell's work, not the view's.

use larry_library::Library;

use rune::machine::Effects;

use crate::machine::{Effect, Event, LibraryViewState};
use crate::model::{Clock, Snapshot};

/// One thing the learner asked for that only the app shell can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Show the subject's dashboard (a route push in `apps/desktop`).
    OpenSubject {
        /// The subject's directory name.
        slug: String,
    },
    /// Leave the dashboard for the library home.
    BackToLibrary,
    /// Create `<library>/<slug>` with `larry_library::Library::create_subject`.
    CreateSubject {
        /// The title the dialog collected.
        title: String,
        /// The tutor agent picked, when one was.
        agent: Option<String>,
        /// The learner's course folder, when they named one: what the tutor surveys for sources.
        folder: Option<String>,
    },
    /// Make `agent` the tutor `subject` runs.
    SetAgent {
        /// The subject's directory name.
        subject: String,
        /// The agent's id.
        agent: String,
    },
    /// Start an ACP session in the subject's directory on the chosen objective (`larry-acp`),
    /// then show its mode picker.
    StartSession {
        /// The subject's directory name.
        subject: String,
        /// The objective's directory name.
        objective: String,
    },
    /// Replay a session's `sessions/<id>.jsonl` in the session view.
    OpenSession {
        /// The subject's directory name.
        subject: String,
        /// The session id.
        session: String,
    },
    /// Run a spaced review of the objective's due subskills.
    ReviewDue {
        /// The subject's directory name.
        subject: String,
        /// The objective's directory name.
        objective: String,
    },
    /// Start a practice session: a problem the learner solves before the answer is revealed.
    Practice {
        /// The subject's directory name.
        subject: String,
        /// The objective's directory name.
        objective: String,
    },
    /// Ask for a new objective in the subject (the designer flow, approval-gated).
    NewObjective {
        /// The subject's directory name.
        subject: String,
    },
    /// Import a learner's existing record — a LearnHarness data folder or a codex-learn workspace —
    /// into the subject. The shell picks the folder and runs the import off the UI thread.
    ImportProgress {
        /// The subject's directory name.
        subject: String,
    },
    /// Open `learner-profile.md` for editing.
    OpenLearnerProfile,
    /// Move a subject to `<library>/.archive/`.
    ArchiveSubject {
        /// The subject's directory name.
        slug: String,
    },
}

impl Intent {
    /// The subject it is about, when it is about one.
    pub fn subject(&self) -> Option<&str> {
        match self {
            Intent::OpenSubject { slug } | Intent::ArchiveSubject { slug } => Some(slug),
            Intent::StartSession { subject, .. }
            | Intent::OpenSession { subject, .. }
            | Intent::ReviewDue { subject, .. }
            | Intent::Practice { subject, .. }
            | Intent::NewObjective { subject }
            | Intent::ImportProgress { subject }
            | Intent::SetAgent { subject, .. } => Some(subject),
            Intent::BackToLibrary | Intent::CreateSubject { .. } | Intent::OpenLearnerProfile => {
                None
            }
        }
    }
}

/// One tutor agent a subject can run, as the dialog and the dashboard offer it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRow {
    /// Its id (`claude`, `codex`, `opencode`, …).
    pub id: String,
    /// Its name (`Claude Code`).
    pub name: String,
    /// On this machine.
    pub installed: bool,
    /// What to run to install it.
    pub install: String,
}

/// What the library surface renders from, and where its intents go.
///
/// `apps/desktop` implements it on `&mut App`: the library is opened once at startup (or when the
/// `larry.libraryRoot` setting moves), the state lives in a `Slot<LibraryViewState>`, and
/// [`Self::intent`] maps each [`Intent`] onto the shell (routes, `larry-acp`, the ACP session view).
pub trait LibraryHost {
    /// The library root and its `library.json`.
    fn library(&self) -> &Library;

    /// A value that changes when any state file under the library root does
    /// (`Subject::fingerprint`): the shell polls it, and the machine rereads on a move.
    fn fingerprint(&self) -> u64;

    /// Now: today's date for review due-dates and the wall clock for "2h ago".
    fn clock(&self) -> Clock;

    /// The machine's state, for the views to read.
    fn state(&self) -> &LibraryViewState;

    /// The machine's state, for a transition to advance.
    fn state_mut(&mut self) -> &mut LibraryViewState;

    /// The new-subject dialog's title, as it is typed. A document, not a flag:
    /// `rune_kit::TextField::on_edit` hands out `&mut`, so it lives here rather than in the state,
    /// which stays plain data.
    fn title_edit(&self) -> &rune::TextEdit;

    /// The same buffer, for `TextField::on_edit`.
    fn title_edit_mut(&mut self) -> &mut rune::TextEdit;

    /// The new-subject dialog's course folder, as it is typed or chosen.
    fn folder_edit(&self) -> &rune::TextEdit;

    /// The same buffer, for `TextField::on_edit`.
    fn folder_edit_mut(&mut self) -> &mut rune::TextEdit;

    /// Show the system's folder picker for the course folder; its answer fills [`Self::folder_edit`].
    fn choose_folder(&mut self, tx: &mut rune::Tx) {
        let _ = tx;
    }

    /// The tutor agents this machine can run, installed ones first.
    fn agents(&self) -> Vec<AgentRow> {
        Vec::new()
    }

    /// The agent `slug` runs, and the one a new subject gets when the dialog picks none.
    fn subject_agent(&self, slug: Option<&str>) -> Option<String> {
        let _ = slug;
        None
    }

    /// Carry out one intent. Called between frames, from a press handler or the shell's tick.
    fn intent(&mut self, intent: Intent);

    /// Step the machine with one view event and forward the intents it asks for: what every press
    /// handler in the views calls.
    fn post(&mut self, event: Event) {
        let opening = matches!(event, Event::BeginNewSubject);
        for effect in crate::machine::step(self.state_mut(), event) {
            match effect {
                Effect::Redraw => {}
                Effect::Intent(intent) => self.intent(intent),
            }
        }
        if opening {
            *self.title_edit_mut() = rune::TextEdit::new("");
            *self.folder_edit_mut() = rune::TextEdit::new("");
        }
    }

    /// Read the library and step the machine when it changed on disk: the shell calls this once a
    /// frame (or on its own timer) before the view runs, and draws the intents it returns.
    fn refresh(&mut self) -> Effects<Effect> {
        let fingerprint = self.fingerprint();
        if self.state().fingerprint() == Some(fingerprint) {
            return Effects::none();
        }
        let snapshot = Snapshot::load(self.library(), &self.clock()).at(fingerprint);
        crate::machine::poll(self.state_mut(), snapshot)
    }
}
