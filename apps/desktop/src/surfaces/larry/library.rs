//! Larry's Library: the library home and a subject's dashboard, in place of Home
//! (`docs/larry/PRUNE.md` §4 for the surface, `features/larry-library` for the views).
//!
//! Home under `larry` *is* the library, and the page the machine is on — the library home or a
//! subject's dashboard — is the navigation: a subject row posts `OpenSubject`, the dashboard's
//! back control posts `BackToLibrary`, and the machine answers both itself. No route, tab or
//! history entry is added for a page inside Home, which is why the sidebar's Home row, ⌘[ and the
//! titlebar keep working unchanged. What only the shell can do comes back as [`Intent`]s — start a
//! session in the subject's own ACP server, open a transcript, create or archive a subject — and
//! [`intent`] carries them out.
//!
//! State is one `opencode_kernel::Slot` (`App` gains no field, `AGENTS.md` "Using tool functions"):
//! the opened [`Library`], the machine, the new-subject dialog's text buffer, and the untracked
//! pair the poll keeps (the fingerprint last read and the frame clock it was checked at). One
//! poll a second reads `Subject::fingerprint` and rereads the library only when it moved, so a
//! page nobody writes costs one read a second and a page nobody looks at costs nothing.

use std::cell::Cell;
use std::path::PathBuf;

use larry_core::Library;
use larry_library::{Clock, Effect, Event, Intent, LibraryHost, LibraryViewState, Snapshot};
use opencode_kernel::Slot;
use opencode_ui::palette::Pal;
use rune::{El, TextEdit};
use rune::machine::Effects;

use crate::{App, Route};

/// The library surface's state: what the page draws from, and where its intents go.
pub struct Surface {
    /// The run's library; `None` when its root could not be opened (the page stays empty).
    pub library: Option<Library>,
    /// The machine: the page showing, and the dialog over it.
    pub view: LibraryViewState,
    /// The new-subject dialog's title, as it is typed (`TextField::on_edit` needs `&mut`).
    pub title: TextEdit,
    /// The fingerprint the last read was at. Untracked: reading it must not redraw a page.
    stamp: Cell<u64>,
    /// The frame clock of the last check, so the poll runs once a second rather than per frame.
    checked: Cell<f64>,
}

impl Default for Surface {
    fn default() -> Self {
        Self { library: None, view: LibraryViewState::loading(), title: TextEdit::default(), stamp: Cell::new(0), checked: Cell::new(0.0) }
    }
}

/// The library surface's state.
pub(crate) static SURFACE: Slot<Surface> = Slot::new();

/// How often the library's fingerprint is recomputed, in seconds.
const POLL_SECS: f64 = 1.0;

impl LibraryHost for App {
    fn library(&self) -> &Library {
        // Reached from `refresh` alone, which returns before it while the slot is empty.
        self.kernel.slots.get(&SURFACE).library.as_ref().unwrap_or_else(|| panic!("the Larry library opens at setup"))
    }

    fn fingerprint(&self) -> u64 {
        self.kernel.slots.untracked(&SURFACE).stamp.get()
    }

    fn clock(&self) -> Clock {
        Clock { today: larry_core::date::today(), now_secs: *self.now_ms / 1000 }
    }

    fn state(&self) -> &LibraryViewState {
        &self.kernel.slots.get(&SURFACE).view
    }

    fn state_mut(&mut self) -> &mut LibraryViewState {
        &mut self.kernel.slots.get_mut(&SURFACE).view
    }

    fn title_edit(&self) -> &TextEdit {
        &self.kernel.slots.get(&SURFACE).title
    }

    fn title_edit_mut(&mut self) -> &mut TextEdit {
        &mut self.kernel.slots.get_mut(&SURFACE).title
    }

    fn intent(&mut self, action: Intent) {
        intent(self, action);
    }

    /// The library changed on disk: the poll's step. The intents it returns are run here.
    fn refresh(&mut self) -> Effects<Effect> {
        poll(self);
        Effects::none()
    }
}

/// Opens the run's library once, as the window starts: the state's one read that creates the
/// root, `learner-profile.md` and `library.json` (`Library::open`), then the first read.
pub(crate) fn setup(s: &mut App) {
    if s.kernel.slots.untracked(&SURFACE).library.is_some() {
        return;
    }
    let Some(root) = super::seam::library_root() else { return };
    match Library::open(&root) {
        Ok(library) => {
            s.kernel.slots.get_mut(&SURFACE).library = Some(library);
            poll(s);
            // `--larry-subject <slug>`: the dashboard, for a shot.
            if let Some(slug) = super::shown_subject() {
                show_subject(s, &slug);
            }
        }
        Err(error) => eprintln!("larry: the library at {} did not open: {error}", root.display()),
    }
}

/// Whether Home draws the library: a `larry` run whose library opened. A run whose root could not
/// be opened keeps the opencode Home, so nothing that predates Larry draws an empty page.
pub(crate) fn shows(s: &App) -> bool {
    s.kernel.slots.try_untracked(&SURFACE).is_some_and(|surface| surface.library.is_some())
}

/// Home, under `larry`: the page the machine is on, at the content area's size.
pub(crate) fn view(s: &App, p: &Pal, size: [f32; 2]) -> El {
    larry_library::page(s, p, size)
}

/// The once-a-second read: the fingerprint, the reread when it moved, and the machine's step.
pub(crate) fn poll(s: &mut App) {
    let clock = *s.clock;
    let stamp = {
        let surface = s.kernel.slots.get(&SURFACE);
        let Some(library) = &surface.library else { return };
        let checked = surface.checked.get();
        if checked > 0.0 && clock - checked < POLL_SECS {
            return;
        }
        fingerprint(library)
    };
    s.kernel.slots.get_mut(&SURFACE).checked.set(clock);
    s.kernel.slots.get_mut(&SURFACE).stamp.set(stamp);
    let surface = s.kernel.slots.get(&SURFACE);
    if surface.view.fingerprint() == Some(stamp) {
        return;
    }
    let Some(library) = &surface.library else { return };
    let snapshot = Snapshot::load(library, &s.clock()).at(stamp);
    let effects = larry_library::poll(&mut s.kernel.slots.get_mut(&SURFACE).view, snapshot);
    for effect in effects {
        if let Effect::Intent(action) = effect {
            intent(s, action);
        }
    }
}

/// Every subject's fingerprint, folded: any state file under the root moves it.
fn fingerprint(library: &Library) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for subject in library.subjects().unwrap_or_default() {
        hash = (hash ^ subject.fingerprint()).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// One learner choice only the shell can carry out.
fn intent(s: &mut App, action: Intent) {
    match action {
        // The machine moved the page itself: `post` wrote the state, so the frame follows.
        Intent::OpenSubject { .. } | Intent::BackToLibrary => {}
        Intent::CreateSubject { title } => match create(s, &title) {
            Ok(()) => LibraryHost::post(s, Event::SubjectCreated),
            Err(message) => LibraryHost::post(s, Event::CreateFailed { message }),
        },
        Intent::StartSession { subject, .. } | Intent::ReviewDue { subject, .. } | Intent::Practice { subject, .. } | Intent::NewObjective { subject } => {
            start_session(s, &subject);
        }
        Intent::OpenSession { subject, session } => open_session(s, &subject, &session),
        Intent::ArchiveSubject { slug } => archive(s, &slug),
        // `learner-profile.md` is a file in the library root, not a surface: the dashboard's own
        // entry point stays unwired until a shell-level editor route exists (`REPORT`).
        Intent::OpenLearnerProfile => {}
    }
}

/// `Library::create_subject`: the directory, its `subject.json`, its state folders.
fn create(s: &mut App, title: &str) -> Result<(), String> {
    let Some(library) = s.kernel.slots.get_mut(&SURFACE).library.as_mut() else {
        return Err("The library is not open.".to_owned());
    };
    library.create_subject(title).map(|_| ()).map_err(|error| error.to_string())
}

/// A subject moved to `<library>/.archive/`: out of the library's list, still on disk.
fn archive(s: &mut App, slug: &str) {
    let Some(dir) = directory(s, slug) else { return };
    let Some(root) = s.kernel.slots.untracked(&SURFACE).library.as_ref().map(|library| library.root().to_path_buf()) else {
        return;
    };
    let to = root.join(".archive").join(slug);
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    match std::fs::rename(&dir, &to) {
        Ok(()) => LibraryHost::post(s, Event::BackToLibrary),
        Err(error) => crate::status_toast::fail(s, "Archive failed".to_owned(), error.to_string()),
    }
}

/// A lesson in a subject's ACP server (`servers/acp/mod.rs`): the window works against that
/// subject's agent, and its new-session page is pinned to the subject's directory, so the first
/// prompt starts the session where the subject lives and `servers::acp::framed` puts the mode's
/// preamble in front of it.
pub(crate) fn start_session(s: &mut App, subject: &str) {
    let Some(dir) = directory(s, subject) else { return };
    if let Some(key) = server(subject) {
        crate::servers::runtime::switch(s, &key);
    }
    s.set_draft_dir(dir.display().to_string());
    s.open_draft_tab();
}

/// A session replayed in the session view: the subject's server, then the session's route.
fn open_session(s: &mut App, subject: &str, session: &str) {
    if let Some(key) = server(subject) {
        crate::servers::runtime::switch(s, &key);
    }
    let server = crate::servers::runtime::active(s).clone();
    *s.route = Route::session(server, session.to_owned());
}

/// The subject's directory, from the library the page drew.
pub(crate) fn directory(s: &App, slug: &str) -> Option<PathBuf> {
    let surface = s.kernel.slots.untracked(&SURFACE);
    let subjects = surface.library.as_ref()?.subjects().ok()?;
    subjects.into_iter().find(|subject| subject.slug() == slug).map(|subject| subject.dir().to_path_buf())
}

/// The subject's own ACP server: subject 0 is the window's own (`acp::own`), every other one is
/// listed under a key whose base ends in the subject's slug (`acp::listed`).
pub(crate) fn server(subject: &str) -> Option<opencode_kit::servers::ServerKey> {
    use opencode_kit::servers::ServerKey;
    if let Some(own) = super::seam::own()
        && own.base.rsplit(':').next() == Some(subject)
    {
        return Some(ServerKey::new(&own.base));
    }
    let suffix = format!(":{subject}");
    super::seam::listed().into_iter().map(|(key, ..)| key).find(|key| key.as_str().ends_with(&suffix))
}

/// A subject's dashboard as the shell's own entry points draw it (a story's stage, a restore):
/// the machine opens the subject exactly as a press on its row does.
pub(crate) fn show_subject(s: &mut App, slug: &str) {
    LibraryHost::post(s, Event::OpenSubject { slug: slug.to_owned() });
}
