//! The library surface's state machine: one state per page, one transition, effects returned
//! rather than performed (`AGENTS.md`, "Explicit state machines").
//!
//! ```text
//!                Refresh               OpenSubject
//!   Loading ────────────► Home ◄──────────────────────► Subject
//!                           └─────── BackToLibrary ────────┘
//!                    BeginNewSubject ▲ CancelNewSubject / SubjectCreated
//!                                    │
//!                             Home + Dialog::NewSubject
//! ```
//!
//! The shape is Rune's (`rune::machine`): a press handler posts an [`Event`], [`step`] answers with
//! [`Effect`]s, and [`crate::LibraryHost::post`] carries them out. Nothing here reads the disk, a
//! clock or `Tx`: the shell reads the library and hands the read in on [`Event::Refresh`].

use rune::machine::Effects;

use crate::host::Intent;
use crate::model::Snapshot;

/// What the library surface is showing.
///
/// One variant per page, each carrying only what is valid there: the snapshot it was read from,
/// and the dialog open over it.
#[derive(Clone, Debug, PartialEq)]
pub enum LibraryViewState {
    /// Nothing read from disk yet: the first frame draws the page frame and nothing else.
    Loading,
    /// The library home: a card per subject.
    Home {
        /// The library as last read.
        snapshot: Snapshot,
        /// The new-subject dialog, when it is open.
        dialog: Dialog,
    },
    /// One subject's dashboard, on one of its objectives.
    Subject {
        /// The library as last read.
        snapshot: Snapshot,
        /// The subject's directory name (its slug).
        subject: String,
        /// The objective the dashboard shows, by directory name.
        objective: Option<String>,
        /// The dialog open over the dashboard.
        dialog: Dialog,
    },
}

impl LibraryViewState {
    /// The state a shell starts from.
    pub fn loading() -> LibraryViewState {
        LibraryViewState::Loading
    }

    /// The library as last read.
    pub fn snapshot(&self) -> Option<&Snapshot> {
        match self {
            LibraryViewState::Loading => None,
            LibraryViewState::Home { snapshot, .. }
            | LibraryViewState::Subject { snapshot, .. } => Some(snapshot),
        }
    }

    /// The fingerprint the snapshot was read at, if it was read.
    pub fn fingerprint(&self) -> Option<u64> {
        self.snapshot().map(|snapshot| snapshot.fingerprint)
    }

    /// The subject whose dashboard is showing.
    pub fn open_subject(&self) -> Option<&str> {
        match self {
            LibraryViewState::Subject { subject, .. } => Some(subject),
            LibraryViewState::Loading | LibraryViewState::Home { .. } => None,
        }
    }

    /// The subject the dashboard shows, when it is showing one.
    pub fn subject_view(&self) -> Option<&crate::model::SubjectView> {
        let LibraryViewState::Subject {
            snapshot, subject, ..
        } = self
        else {
            return None;
        };
        snapshot.subject(subject)
    }

    /// The objective the dashboard shows, when it has one.
    pub fn objective_view(&self) -> Option<&crate::model::ObjectiveView> {
        let LibraryViewState::Subject { objective, .. } = self else {
            return None;
        };
        let subject = self.subject_view()?;
        let objective = objective.as_deref()?;
        subject
            .objectives
            .iter()
            .find(|found| found.slug == objective)
    }

    /// Whether a dialog is open, for the shell's Escape routing.
    pub fn dialog_open(&self) -> bool {
        self.dialog().is_new_subject()
    }

    /// The dialog open over the page.
    pub fn dialog(&self) -> &Dialog {
        match self {
            LibraryViewState::Loading => &Dialog::Closed,
            LibraryViewState::Home { dialog, .. } | LibraryViewState::Subject { dialog, .. } => {
                dialog
            }
        }
    }

    /// The dialog open over the page, for its text buffer.
    pub fn dialog_mut(&mut self) -> Option<&mut Dialog> {
        match self {
            LibraryViewState::Loading => None,
            LibraryViewState::Home { dialog, .. } | LibraryViewState::Subject { dialog, .. } => {
                Some(dialog)
            }
        }
    }
}

/// The dialog open over the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Dialog {
    /// None.
    #[default]
    Closed,
    /// The new-subject dialog: a title, and why the last attempt was refused.
    NewSubject(NewSubject),
}

impl Dialog {
    /// Whether the new-subject dialog is open.
    pub fn is_new_subject(&self) -> bool {
        matches!(self, Dialog::NewSubject(_))
    }
}

/// The new-subject dialog's own data: why the last attempt was refused, if it was.
///
/// The typed title is not here: it is `rune::TextEdit`, a document `TextField::on_edit` needs
/// `&mut` of, so it lives in the host beside the state ([`crate::LibraryHost::title_edit`]) and
/// arrives on [`Event::CreateSubject`] as words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewSubject {
    /// Why the last Create was refused, in the writer's words.
    pub error: Option<String>,
    /// The tutor agent picked in the dialog; `None` takes the app's default.
    pub agent: Option<String>,
}

/// One thing that happened to the surface.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The library was read: the shell's per-frame poll posts this when the fingerprint moved.
    Refresh {
        /// The library, read at its current fingerprint.
        snapshot: Snapshot,
    },
    /// A subject card was pressed.
    OpenSubject {
        /// The subject's directory name.
        slug: String,
    },
    /// The dashboard's back control, or `Escape`.
    BackToLibrary,
    /// An objective pill was pressed.
    SelectObjective {
        /// The objective's directory name.
        slug: String,
    },
    /// New subject, from the header or the empty state.
    BeginNewSubject,
    /// The dialog's Create, with the title its field holds.
    CreateSubject {
        /// What the learner typed, trimmed.
        title: String,
        /// The course folder field, trimmed; empty when they named none.
        folder: String,
    },
    /// A tutor agent was picked in the new-subject dialog.
    PickAgent {
        /// The agent's id (`claude`, `codex`, `opencode`, …).
        agent: String,
    },
    /// A tutor agent was picked on the dashboard, for the subject shown.
    SetAgent {
        /// The agent's id.
        agent: String,
    },
    /// The library created the subject: the dialog closes.
    SubjectCreated,
    /// The library refused: the dialog stays open with the reason.
    CreateFailed {
        /// The writer's message.
        message: String,
    },
    /// The dialog's Cancel, `Escape`, or a press outside it.
    CancelNewSubject,
    /// Start session on the objective being shown.
    StartSession,
    /// Review the subskills that are due.
    ReviewDue,
    /// Practice: a problem, solved before the answer is revealed.
    Practice,
    /// New objective in the subject being shown.
    NewObjective,
    /// Import progress from another learning tool into the subject being shown.
    ImportProgress,
    /// A session row was pressed.
    OpenSession {
        /// The session id.
        session: String,
    },
    /// Archive the subject being shown: out of the library's list, still on disk.
    ArchiveSubject,
    /// The learner profile entry point.
    OpenLearnerProfile,
}

/// What a transition asks the shell to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Something visible changed: the page, a pill, a dialog.
    Redraw,
    /// An intent the host carries out, in order.
    Intent(Intent),
}

/// The one transition.
pub fn step(state: &mut LibraryViewState, event: Event) -> Effects<Effect> {
    match event {
        Event::Refresh { snapshot } => {
            let previous = std::mem::replace(state, LibraryViewState::Loading);
            *state = match previous {
                LibraryViewState::Loading => LibraryViewState::Home {
                    snapshot,
                    dialog: Dialog::Closed,
                },
                LibraryViewState::Home { dialog, .. } => {
                    LibraryViewState::Home { snapshot, dialog }
                }
                LibraryViewState::Subject {
                    subject,
                    objective,
                    dialog,
                    ..
                } => {
                    let objective = keep_objective(&snapshot, &subject, objective);
                    LibraryViewState::Subject {
                        snapshot,
                        subject,
                        objective,
                        dialog,
                    }
                }
            };
            Effects::one(Effect::Redraw)
        }
        Event::OpenSubject { slug } => {
            let previous = std::mem::replace(state, LibraryViewState::Loading);
            let (snapshot, dialog) = match previous {
                LibraryViewState::Home { snapshot, dialog } => (snapshot, dialog),
                other => {
                    *state = other;
                    return Effects::none();
                }
            };
            let Some(subject) = snapshot.subject(&slug) else {
                *state = LibraryViewState::Home { snapshot, dialog };
                return Effects::none();
            };
            let objective = subject
                .active_objective()
                .map(|objective| objective.slug.clone());
            *state = LibraryViewState::Subject {
                snapshot,
                subject: slug.clone(),
                objective,
                dialog,
            };
            let mut effects = Effects::one(Effect::Redraw);
            effects.push(Effect::Intent(Intent::OpenSubject { slug }));
            effects
        }
        Event::BackToLibrary => {
            let previous = std::mem::replace(state, LibraryViewState::Loading);
            let (snapshot, dialog) = match previous {
                LibraryViewState::Subject {
                    snapshot, dialog, ..
                } => (snapshot, dialog),
                other => {
                    *state = other;
                    return Effects::none();
                }
            };
            *state = LibraryViewState::Home { snapshot, dialog };
            let mut effects = Effects::one(Effect::Redraw);
            effects.push(Effect::Intent(Intent::BackToLibrary));
            effects
        }
        Event::SelectObjective { slug } => {
            let LibraryViewState::Subject { objective, .. } = state else {
                return Effects::none();
            };
            *objective = Some(slug);
            Effects::one(Effect::Redraw)
        }
        Event::BeginNewSubject => {
            let Some(dialog) = state.dialog_mut() else {
                return Effects::none();
            };
            *dialog = Dialog::NewSubject(NewSubject::default());
            Effects::one(Effect::Redraw)
        }
        Event::CreateSubject { title, folder } => {
            let title = title.trim().to_owned();
            let Some(Dialog::NewSubject(fields)) = state.dialog_mut() else {
                return Effects::none();
            };
            if title.is_empty() {
                fields.error = Some("A subject needs a title.".to_owned());
                return Effects::one(Effect::Redraw);
            }
            fields.error = None;
            let agent = fields.agent.clone();
            let folder = Some(folder.trim().to_owned()).filter(|folder| !folder.is_empty());
            Effects::one(Effect::Intent(Intent::CreateSubject { title, agent, folder }))
        }
        Event::PickAgent { agent } => {
            let Some(Dialog::NewSubject(fields)) = state.dialog_mut() else {
                return Effects::none();
            };
            fields.agent = Some(agent);
            Effects::one(Effect::Redraw)
        }
        Event::SetAgent { agent } => {
            let LibraryViewState::Subject { subject, .. } = state else {
                return Effects::none();
            };
            Effects::one(Effect::Intent(Intent::SetAgent { subject: subject.clone(), agent }))
        }
        Event::SubjectCreated => {
            let Some(dialog) = state.dialog_mut() else {
                return Effects::none();
            };
            *dialog = Dialog::Closed;
            Effects::one(Effect::Redraw)
        }
        Event::CreateFailed { message } => {
            let Some(Dialog::NewSubject(fields)) = state.dialog_mut() else {
                return Effects::none();
            };
            fields.error = Some(message);
            Effects::one(Effect::Redraw)
        }
        Event::CancelNewSubject => {
            let Some(dialog) = state.dialog_mut() else {
                return Effects::none();
            };
            *dialog = Dialog::Closed;
            Effects::one(Effect::Redraw)
        }
        Event::StartSession => subject_action(state, |subject, objective| Intent::StartSession {
            subject,
            objective,
        }),
        Event::ReviewDue => subject_action(state, |subject, objective| Intent::ReviewDue {
            subject,
            objective,
        }),
        Event::Practice => subject_action(state, |subject, objective| Intent::Practice {
            subject,
            objective,
        }),
        Event::NewObjective => {
            let LibraryViewState::Subject { subject, .. } = state else {
                return Effects::none();
            };
            let intent = Intent::NewObjective {
                subject: subject.clone(),
            };
            Effects::one(Effect::Intent(intent))
        }
        Event::ImportProgress => {
            let LibraryViewState::Subject { subject, .. } = state else {
                return Effects::none();
            };
            let intent = Intent::ImportProgress {
                subject: subject.clone(),
            };
            Effects::one(Effect::Intent(intent))
        }
        Event::OpenSession { session } => {
            let LibraryViewState::Subject { subject, .. } = state else {
                return Effects::none();
            };
            let intent = Intent::OpenSession {
                subject: subject.clone(),
                session,
            };
            Effects::one(Effect::Intent(intent))
        }
        Event::ArchiveSubject => {
            let LibraryViewState::Subject { subject, .. } = state else {
                return Effects::none();
            };
            let intent = Intent::ArchiveSubject {
                slug: subject.clone(),
            };
            Effects::one(Effect::Intent(intent))
        }
        Event::OpenLearnerProfile => Effects::one(Effect::Intent(Intent::OpenLearnerProfile)),
    }
}

/// The shell's per-frame poll: step with a fresh read when the library on disk moved, and do
/// nothing otherwise, so a page that nobody is editing costs one integer compare a frame.
pub fn poll(state: &mut LibraryViewState, snapshot: Snapshot) -> Effects<Effect> {
    if state.fingerprint() == Some(snapshot.fingerprint) {
        return Effects::none();
    }
    step(state, Event::Refresh { snapshot })
}

/// The objective the refreshed subject still has, or its active one.
fn keep_objective(snapshot: &Snapshot, subject: &str, objective: Option<String>) -> Option<String> {
    let subject = snapshot.subject(subject)?;
    objective
        .filter(|slug| subject.objectives.iter().any(|found| &found.slug == slug))
        .or_else(|| {
            subject
                .active_objective()
                .map(|objective| objective.slug.clone())
        })
}

/// `Intent` for an objective-scoped action, or nothing when the dashboard shows no objective.
fn subject_action(
    state: &LibraryViewState,
    intent: impl Fn(String, String) -> Intent,
) -> Effects<Effect> {
    // A subject with no objective yet still starts: its first session is where one is named.
    let LibraryViewState::Subject {
        subject, objective, ..
    } = state
    else {
        return Effects::none();
    };
    Effects::one(Effect::Intent(intent(subject.clone(), objective.clone().unwrap_or_default())))
}
