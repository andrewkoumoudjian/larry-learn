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
//!
//! **Importing progress** (`Intent::ImportProgress`) is the one shell errand a page starts: the
//! dashboard asks for a folder, [`pick_folder`] shows the app's own folder dialog on the next poll
//! (`materials.rs`'s rule: never mid-frame), and the import itself runs on a thread of its own with
//! the library's state read fresh afterwards, so a slow folder never stalls a frame. Its machine is
//! [`ImportState`] and [`step_import`]: idle, the picker due, the picker on screen, the import
//! running. Each request carries a tag through every phase, so an answer that arrives after the
//! learner asked for another import is dropped instead of ending the newer request.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use larry_core::{ImportReport, Library};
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
    /// The new-subject dialog's course folder, as it is typed or chosen.
    pub folder: TextEdit,
    /// The fingerprint the last read was at. Untracked: reading it must not redraw a page.
    stamp: Cell<u64>,
    /// The frame clock of the last check, so the poll runs once a second rather than per frame.
    checked: Cell<f64>,
    /// The import the dashboard asked for, when a folder pick or a thread is in flight.
    import: ImportState,
}

impl Default for Surface {
    fn default() -> Self {
        Self { library: None, view: LibraryViewState::loading(), title: TextEdit::default(), folder: TextEdit::default(), stamp: Cell::new(0), checked: Cell::new(0.0), import: ImportState::default() }
    }
}

/// The import the dashboard asked for: one state per phase, each carrying only what is valid in it.
///
/// Every request takes a tag when it is asked for, and the tag travels with it through the picker
/// and the thread. An answer belongs to a request only when the tag matches, so a report landing
/// after the learner asked for another import ends nothing: the newer request keeps the machine.
#[derive(Default)]
struct ImportState {
    /// The phase the import is in.
    phase: ImportPhase,
    /// The tag handed to the next request.
    next: u64,
}

/// One phase of [`ImportState`].
#[derive(Default)]
enum ImportPhase {
    /// Nothing asked for.
    #[default]
    Idle,
    /// The folder picker has to be shown, on the next poll rather than inside a frame.
    Picking {
        /// Which request this is.
        tag: u64,
        /// The subject the import will write into.
        subject: String,
    },
    /// The folder picker is on screen; its answer is [`ImportEvent::Picked`].
    Choosing {
        /// Which request this is.
        tag: u64,
        /// The subject the import will write into.
        subject: String,
    },
    /// The import runs on a thread of its own; its answer is [`ImportEvent::Landed`].
    Running {
        /// Which request this is.
        tag: u64,
        /// The subject the import writes into.
        subject: String,
        /// The folder that was picked.
        path: PathBuf,
    },
}

impl ImportState {
    /// The tag the next request gets. `0` is never handed out.
    fn tag(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Whether the folder picker on screen is this request.
    fn choosing(&self, tag: u64, subject: &str) -> bool {
        matches!(
            &self.phase,
            ImportPhase::Choosing { tag: at, subject: at_subject } if *at == tag && at_subject == subject
        )
    }

    /// The folder the import in flight is reading, when that import is this request.
    fn running(&self, tag: u64, subject: &str) -> Option<PathBuf> {
        match &self.phase {
            ImportPhase::Running { tag: at, subject: at_subject, path } if *at == tag && at_subject == subject => {
                Some(path.clone())
            }
            _ => None,
        }
    }
}

/// One thing that happens to [`ImportState`].
enum ImportEvent {
    /// The dashboard's Import progress was pressed.
    Wanted {
        /// The subject shown.
        subject: String,
    },
    /// The folder dialog answered; `None` is a cancel.
    Picked {
        /// Which request this answers.
        tag: u64,
        /// The subject asked for.
        subject: String,
        /// The folder picked.
        path: Option<PathBuf>,
    },
    /// The import finished, or failed with a message to show.
    Landed {
        /// Which request this answers.
        tag: u64,
        /// The subject asked for.
        subject: String,
        /// What it wrote, or why it could not.
        report: Result<ImportReport, String>,
    },
    /// No thread could be started for the import.
    SpawnFailed {
        /// Which request this answers.
        tag: u64,
        /// The subject asked for.
        subject: String,
        /// Why.
        message: String,
    },
}

/// The toast an import ends with: what landed, or that there was nothing new.
enum ImportToast {
    /// It wrote something.
    Imported(String),
    /// It ran and wrote nothing new.
    Nothing(String),
    /// It could not run, or refused the folder.
    Failed(String),
}

/// What [`step_import`] asks the shell to do.
#[derive(Default)]
struct ImportEffects {
    /// Run `import::import` for this request, into this folder, on a thread of its own.
    spawn: Option<(u64, String, PathBuf)>,
    /// End the import with this toast.
    toast: Option<ImportToast>,
    /// The library on disk moved: read it again before the next frame.
    reread: bool,
}

/// The one transition of [`ImportState`].
///
/// Only the request it names moves the machine: an answer carrying any other tag (a report landing
/// after a newer import was asked for, a dialog for a request already replaced) is dropped, so no
/// late event can end a newer request. Such a report still moved the files, so it asks for the
/// reread.
fn step_import(state: &mut ImportState, event: ImportEvent) -> ImportEffects {
    match event {
        ImportEvent::Wanted { subject } => {
            let tag = state.tag();
            state.phase = ImportPhase::Picking { tag, subject };
            ImportEffects::default()
        }
        ImportEvent::Picked { tag, subject, path } => {
            if !state.choosing(tag, &subject) {
                return ImportEffects::default();
            }
            match path {
                Some(path) => {
                    state.phase = ImportPhase::Running { tag, subject: subject.clone(), path: path.clone() };
                    ImportEffects { spawn: Some((tag, subject, path)), ..ImportEffects::default() }
                }
                // A cancelled picker is not a failure: the request ends and nothing is said.
                None => {
                    state.phase = ImportPhase::Idle;
                    ImportEffects::default()
                }
            }
        }
        ImportEvent::Landed { tag, subject, report } => {
            let toast = match report {
                Ok(report) if report.refused().is_some() => ImportToast::Failed(report.summary()),
                Ok(report) if report.is_empty() => ImportToast::Nothing(report.summary()),
                Ok(report) => ImportToast::Imported(report.summary()),
                Err(error) => ImportToast::Failed(error),
            };
            if state.running(tag, &subject).is_none() {
                return ImportEffects { reread: true, ..ImportEffects::default() };
            }
            state.phase = ImportPhase::Idle;
            ImportEffects { toast: Some(toast), reread: true, ..ImportEffects::default() }
        }
        ImportEvent::SpawnFailed { tag, subject, message } => {
            let Some(path) = state.running(tag, &subject) else {
                return ImportEffects::default();
            };
            state.phase = ImportPhase::Idle;
            let toast = ImportToast::Failed(format!("{message}: {}", path.display()));
            ImportEffects { toast: Some(toast), ..ImportEffects::default() }
        }
    }
}

/// The imports that finished on their own threads, waiting to be landed: (tag, subject, report).
type Landed = (u64, String, Result<ImportReport, String>);

/// The queue a finished import lands in. One process-wide queue; an entry carries the request it
/// answers, so two subjects — or two imports of one subject — cannot mix their reports.
fn landed() -> &'static Mutex<Vec<Landed>> {
    static LANDED: OnceLock<Mutex<Vec<Landed>>> = OnceLock::new();
    LANDED.get_or_init(|| Mutex::new(Vec::new()))
}

/// The oldest finished import, taken off the queue.
fn take_landed() -> Option<Landed> {
    let mut queue = landed().lock().ok()?;
    (!queue.is_empty()).then(|| queue.remove(0))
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

    fn folder_edit(&self) -> &TextEdit {
        &self.kernel.slots.get(&SURFACE).folder
    }

    fn folder_edit_mut(&mut self) -> &mut TextEdit {
        &mut self.kernel.slots.get_mut(&SURFACE).folder
    }

    fn choose_folder(&mut self, tx: &mut rune::Tx) {
        let options = rune::FileDialogOptions { title: "Choose the course folder".to_owned(), directory: home_dir(), ..Default::default() };
        tx.open_folder(options, |s: &mut App, result, _tx| match result {
            Ok(Some(path)) => s.kernel.slots.get_mut(&SURFACE).folder = TextEdit::new(path.display().to_string()),
            Ok(None) => {}
            Err(error) => crate::status_toast::fail(s, "Couldn't open the folder picker".to_owned(), error.to_string()),
        });
    }

    fn intent(&mut self, action: Intent) {
        intent(self, action);
    }

    fn agents(&self) -> Vec<larry_library::AgentRow> {
        super::seam::agents()
            .into_iter()
            .map(|agent| larry_library::AgentRow { id: agent.id, name: agent.name, installed: agent.installed, install: agent.install })
            .collect()
    }

    fn subject_agent(&self, slug: Option<&str>) -> Option<String> {
        super::seam::agent_of(slug.unwrap_or_default()).map(|agent| agent.id)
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
    #[cfg(not(target_arch = "wasm32"))]
    crate::dirs::adopt_legacy_library(&root);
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

/// The import poll: land what finished on its own thread, then show the folder picker the dashboard
/// asked for. Runs inside `larry.poll`, so a dialog is never opened in the middle of a frame.
pub(crate) fn poll_imports(s: &mut App, tx: &mut rune::Tx) {
    while let Some((tag, subject, report)) = take_landed() {
        handle_import(s, ImportEvent::Landed { tag, subject, report });
    }
    pick_folder(s, tx);
}

/// Step the import machine and carry out what it asks for. The picker's turn comes from
/// [`pick_folder`] on the next poll, never from here.
fn handle_import(s: &mut App, event: ImportEvent) {
    let effects = step_import(&mut s.kernel.slots.get_mut(&SURFACE).import, event);
    if let Some((tag, subject, path)) = effects.spawn {
        spawn(s, tag, subject, path);
    }
    if let Some(toast) = effects.toast {
        match toast {
            ImportToast::Imported(message) => {
                crate::status_toast::succeed(s, "Progress imported".to_owned(), message);
            }
            ImportToast::Nothing(message) => {
                crate::status_toast::say(s, "Nothing new to import".to_owned(), message);
            }
            ImportToast::Failed(message) => {
                crate::status_toast::fail(s, "Import failed".to_owned(), message);
            }
        }
    }
    if effects.reread {
        // The files moved under the page: read them now rather than at the next second's poll.
        s.kernel.slots.get_mut(&SURFACE).checked.set(0.0);
        poll(s);
    }
}

/// Show the app's folder dialog for an import the dashboard asked for, once per request.
fn pick_folder(s: &mut App, tx: &mut rune::Tx) {
    let asked = {
        let state = &mut s.kernel.slots.get_mut(&SURFACE).import;
        match std::mem::take(&mut state.phase) {
            ImportPhase::Picking { tag, subject } => {
                state.phase = ImportPhase::Choosing { tag, subject: subject.clone() };
                Some((tag, subject))
            }
            other => {
                state.phase = other;
                None
            }
        }
    };
    let Some((tag, subject)) = asked else {
        return;
    };
    let options = rune::FileDialogOptions {
        title: "Import progress from LearnHarness or codex-learn".to_owned(),
        directory: super::seam::library_root(),
        ..Default::default()
    };
    tx.open_folder(options, move |s: &mut App, result, _tx| picked(s, result, tag, subject));
}

/// The folder picker's answer: the import runs, or the request ends here.
fn picked(s: &mut App, result: rune::FileDialogResult, tag: u64, subject: String) {
    match result {
        Ok(path) => handle_import(s, ImportEvent::Picked { tag, subject, path }),
        Err(error) => {
            handle_import(s, ImportEvent::Picked { tag, subject, path: None });
            crate::status_toast::fail(
                s,
                "Couldn't open the folder picker".to_owned(),
                error.to_string(),
            );
        }
    }
}

/// Run the import on a thread of its own; the report lands in [`landed`] for the next poll.
fn spawn(s: &mut App, tag: u64, subject: String, path: PathBuf) {
    let library = s.kernel.slots.untracked(&SURFACE).library.clone();
    let Some(library) = library else {
        handle_import(
            s,
            ImportEvent::SpawnFailed {
                tag,
                subject,
                message: "the library is not open, so there is nowhere to import into".to_owned(),
            },
        );
        return;
    };
    let worker = subject.clone();
    let started = std::thread::Builder::new()
        .name("larry-import".to_owned())
        .spawn(move || {
            let report = larry_core::import::import(&library, &worker, &path)
                .map_err(|error| error.to_string());
            if let Ok(mut queue) = landed().lock() {
                queue.push((tag, worker, report));
            }
            // A frame to land it on: with nothing else moving, the toast would wait for the pointer.
            super::viewer::wake();
        });
    if started.is_err() {
        handle_import(
            s,
            ImportEvent::SpawnFailed {
                tag,
                subject,
                message: "no thread could be started for the import".to_owned(),
            },
        );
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
        Intent::CreateSubject { title, agent, folder } => match materials(folder.as_deref()).and_then(|folder| create(s, &title).map(|made| (made, folder))) {
            Ok(((slug, dir), folder)) => {
                if let Some(folder) = &folder
                    && let Err(error) = super::seam::set_materials(&dir, folder)
                {
                    eprintln!("larry: could not save {slug}'s course folder: {error}");
                }
                write_agents_md(&dir, &title, &slug, folder.as_deref());
                // The new subject's tutor, then its connection (`servers/acp/registry.rs`), then
                // the library reread now rather than at the next poll, so its dashboard opens at once.
                if let Some(agent) = agent
                    && let Err(error) = super::seam::set_agent(&dir, &agent)
                {
                    eprintln!("larry: could not save {slug}'s tutor: {error}");
                }
                super::seam::refresh();
                LibraryHost::post(s, Event::SubjectCreated);
                s.kernel.slots.get_mut(&SURFACE).checked.set(0.0);
                poll(s);
                LibraryHost::post(s, Event::OpenSubject { slug });
            }
            Err(message) => LibraryHost::post(s, Event::CreateFailed { message }),
        },
        Intent::SetAgent { subject, agent } => {
            let Some(dir) = directory(s, &subject) else { return };
            if let Err(error) = super::seam::set_agent(&dir, &agent) {
                crate::status_toast::fail(s, "Couldn't change the tutor".to_owned(), error);
            }
        }
        Intent::StartSession { subject, .. } => start_session_in_mode(s, &subject, "learn"),
        Intent::ReviewDue { subject, .. } => start_session_in_mode(s, &subject, "review"),
        Intent::Practice { subject, .. } => start_session_in_mode(s, &subject, "practice"),
        Intent::NewObjective { subject } => start_session_in_mode(s, &subject, "design_curriculum"),
        Intent::ImportProgress { subject } => handle_import(s, ImportEvent::Wanted { subject }),
        Intent::OpenSession { subject, session } => open_session(s, &subject, &session),
        Intent::ArchiveSubject { slug } => archive(s, &slug),
        // `learner-profile.md` is a file in the library root: shown where it lives.
        Intent::OpenLearnerProfile => {
            let Some(root) = super::seam::library_root() else { return };
            crate::open_in::reveal_abs(s, root.join("learner-profile.md").display().to_string());
        }
    }
}

/// The course folder field as a folder on disk: none when it was left empty, an error the dialog
/// shows when it names no folder. A leading `~` is the home folder, as in a terminal.
fn materials(field: Option<&str>) -> Result<Option<PathBuf>, String> {
    let Some(field) = field else { return Ok(None) };
    let path = match field.strip_prefix("~/").zip(home_dir()) {
        Some((rest, home)) => home.join(rest),
        None => PathBuf::from(field),
    };
    if path.is_dir() { Ok(Some(path)) } else { Err(format!("No folder at {field}.")) }
}

/// The person's home folder, where the folder picker starts.
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

/// `Library::create_subject`: the directory, its `subject.json`, its state folders. Its slug and
/// directory.
fn create(s: &mut App, title: &str) -> Result<(String, PathBuf), String> {
    let Some(library) = s.kernel.slots.get_mut(&SURFACE).library.as_mut() else {
        return Err("The library is not open.".to_owned());
    };
    library.create_subject(title).map(|subject| (subject.slug().to_owned(), subject.dir().to_path_buf())).map_err(|error| error.to_string())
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
    start_session_in_mode(s, subject, "learn");
}

/// Starts a new draft session in `subject` with `mode` (`learn`, `review`, `practice`,
/// `design_curriculum`, …) preselected in the composer mode picker.
pub(crate) fn start_session_in_mode(s: &mut App, subject: &str, mode: &str) {
    let Some(dir) = directory(s, subject) else { return };
    if let Some(key) = server(subject) {
        crate::servers::runtime::switch(s, &key);
    }
    // The agent starts while the learner types the first prompt.
    super::seam::warm(subject);
    s.close_settings();
    s.close_picker(false);
    s.close_project_switcher(false);
    s.set_draft_dir(dir.display().to_string());
    s.open_draft_tab();
    use crate::pickers::PickerHost as _;
    s.apply_selection_for(crate::pickers::Kind::Agent, mode);
    if s.fixture_run.stage.is_none() {
        s.composer.focused = true;
    }
}

/// `+` / `⌘T` / `New session` under Larry: always opens a draft inside the active (or first)
/// subject's ACP server so the tutor gets `learn_*` MCP tools, never the bare library root.
pub(crate) fn new_session_in_subject(s: &mut App, tx: &mut rune::Tx) -> bool {
    if !shows(s) {
        return false;
    }
    let slug = active_subject_slug(s);
    match slug {
        Some(slug) => {
            start_session(s, &slug);
            tx.settle();
            true
        }
        None => {
            // No subjects exist yet: go to Home and open the New Subject dialog.
            *s.route = Route::Home;
            LibraryHost::post(s, Event::BeginNewSubject);
            tx.settle();
            true
        }
    }
}

/// The subject slug the learner is currently looking at (subject dashboard, active session's
/// subject, draft's subject, or the library's first subject).
fn active_subject_slug(s: &App) -> Option<String> {
    let surface = s.kernel.slots.untracked(&SURFACE);
    if let Some(slug) = surface.view.open_subject() {
        return Some(slug.to_owned());
    }
    let dir = match &*s.route {
        Route::Session { id, .. } => s.session(id).map(|info| info.directory.clone()),
        Route::Draft(_) => Some(s.draft_dir().to_owned()),
        Route::Home | Route::Automations => None,
    };
    let subjects = surface.library.as_ref()?.subjects().ok()?;
    if let Some(dir) = dir.filter(|d| !d.is_empty()) {
        let path = std::path::Path::new(&dir);
        if let Some(found) = subjects.iter().find(|sub| sub.dir() == path) {
            return Some(found.slug().to_owned());
        }
    }
    subjects.first().map(|sub| sub.slug().to_owned())
}

/// Whether Larry's New Subject dialog is open (for the `EscapeLayer`).
pub(crate) fn dialog_open(s: &App) -> bool {
    s.kernel.slots.try_untracked(&SURFACE).is_some_and(|surface| surface.view.dialog_open())
}

/// Closes Larry's New Subject dialog on Escape.
pub(crate) fn close_dialog(s: &mut App) {
    LibraryHost::post(s, Event::CancelNewSubject);
}

/// Writes the authoritative `AGENTS.md` from `larry-pedagogy` into a newly created subject folder.
#[cfg(feature = "larry")]
fn write_agents_md(subject_dir: &std::path::Path, title: &str, slug: &str, _course_folder: Option<&std::path::Path>) {
    let library_root = super::seam::library_root().unwrap_or_else(|| subject_dir.to_path_buf());
    let info = larry_pedagogy::SubjectInfo {
        title: title.to_owned(),
        slug: slug.to_owned(),
        dir: subject_dir.display().to_string(),
        library_root: library_root.display().to_string(),
        active_objective: larry_pedagogy::ActiveObjective::default(),
    };
    let md = larry_pedagogy::agents_md(&info);
    if let Err(err) = larry_core::paths::write_atomic_str(&subject_dir.join("AGENTS.md"), &md) {
        eprintln!("larry: write AGENTS.md failed: {err}");
    }
}

#[cfg(not(feature = "larry"))]
fn write_agents_md(_subject_dir: &std::path::Path, _title: &str, _slug: &str, _course_folder: Option<&std::path::Path>) {}

/// A session replayed in the session view: the subject's server, then the session's route.
fn open_session(s: &mut App, subject: &str, session: &str) {
    if let Some(key) = server(subject) {
        crate::servers::runtime::switch(s, &key);
    }
    let server = crate::servers::runtime::active(s).clone();
    *s.route = Route::session(server, session.to_owned());
}

/// The title of the subject whose folder is `dir`, as the draft's location row names it: a
/// learner knows "MATH 251 Linear Algebra", not its slug or where the library keeps it.
pub(crate) fn subject_title(s: &App, dir: &str) -> Option<String> {
    let surface = s.kernel.slots.untracked(&SURFACE);
    let subjects = surface.library.as_ref()?.subjects().ok()?;
    let dir = std::path::Path::new(dir);
    subjects.into_iter().find(|subject| subject.dir() == dir).map(|subject| subject.title().to_owned())
}

/// The subject's directory, from the library the page drew.
pub(crate) fn directory(s: &App, slug: &str) -> Option<PathBuf> {
    let surface = s.kernel.slots.untracked(&SURFACE);
    let subjects = surface.library.as_ref()?.subjects().ok()?;
    subjects.into_iter().find(|subject| subject.slug() == slug).map(|subject| subject.dir().to_path_buf())
}

/// The subject's own ACP server (`servers/acp/registry.rs`): every subject has one, listed beside
/// the app's home connection.
pub(crate) fn server(subject: &str) -> Option<opencode_kit::servers::ServerKey> {
    super::seam::server_of(subject)
}

/// A subject's dashboard as the shell's own entry points draw it (a story's stage, a restore):
/// the machine opens the subject exactly as a press on its row does.
pub(crate) fn show_subject(s: &mut App, slug: &str) {
    LibraryHost::post(s, Event::OpenSubject { slug: slug.to_owned() });
}
