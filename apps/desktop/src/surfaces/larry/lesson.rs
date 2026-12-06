//! The lesson panel: the session's skill map and plan, in the side panel where the Review panel
//! used to be (`docs/larry/PRUNE.md` §4, `features/larry-lesson`).
//!
//! It is registered as a panel provider of its own (`plugin_host::panels::providers`), keyed
//! `larry-lesson:lesson`, so it joins the strip, the panes, the resize and the keyboard exactly as
//! a plugin's panel does — a native provider beside the plugins rather than a second panel system.
//! The pane's own size reaches the view through [`SURFACE`], not a viewport read.
//!
//! **Data** is the subject directory the session runs in: `subject.json`'s `active_objective`,
//! then that objective's `skill-map.json`, `plan.json` and phase (`larry-core`, per
//! `docs/larry/LIBRARY_FORMAT.md`). The poll rereads them when the subject's fingerprint moves and
//! hands the change to the panel's machine as [`LessonEvent::DataChanged`], so a level that
//! changed on disk starts exactly one animation, in the panel's own transition.
//!
//! **Intents** (`FocusSubskill`, `AskForReview`, `StartFinalAssessment`) are the learner's steer
//! (`SOCRATIC.md` §3.4): they are queued here as plain data and written into the composer by the
//! next poll, which is the one place with a `Tx` to do it in.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use larry_lesson::{
    CurriculumEvent, CurriculumState, KnowledgeBase, LessonData, LessonEvent, LessonHost, LessonIntent, LessonPanelState, MaterialState,
    ObjectiveView, SourcesEvent, SourcesState, Tab,
};
use opencode_kernel::Slot;
use session_view::composer::ComposerHost as _;
use opencode_ui::palette::Pal;

use crate::App;

/// The lesson panel's state, its data's fingerprint, the pane it was drawn in, and the steer the
/// learner asked for that only the shell can make.
pub struct Surface {
    /// The panel's machine (`features/larry-lesson`).
    pub panel: LessonPanelState,
    /// The Curriculum tab's machine: the whole course, every objective's plan.
    pub curriculum: CurriculumState,
    /// The Sources tab's machine: the learner's materials and their outlines.
    pub sources: SourcesState,
    /// Adding a material: the picker, the copy, the index jobs and their stages.
    pub material: MaterialState,
    /// The subject directory the data was read from, and its fingerprint.
    source: RefCell<Option<(PathBuf, u64)>>,
    /// The frame clock of the last read, so the panel's files are read once a second.
    checked: Cell<f64>,
    /// The session the panel was opened for. A session that belongs to a subject shows the panel
    /// by default, and a learner who closes it is not overruled: one open per session.
    opened: RefCell<Option<String>>,
    /// The pane's size, as the last frame drew it: the panel's compact layouts read it.
    pane: Cell<(f32, f32)>,
    /// The steer a row's action asked for, until the poll has written it.
    steer: Cell<Option<String>>,
    /// Whether `learn_ask` had a question open when `panel` was last updated (SOCRATIC §3.4).
    question_open: Cell<bool>,
}

impl Default for Surface {
    fn default() -> Self {
        Self {
            panel: LessonPanelState::Empty,
            curriculum: CurriculumState::default(),
            sources: SourcesState::default(),
            material: MaterialState::default(),
            source: RefCell::new(None),
            checked: Cell::new(0.0),
            opened: RefCell::new(None),
            pane: Cell::new((392.0, 0.0)),
            steer: Cell::new(None),
            question_open: Cell::new(false),
        }
    }
}

/// The lesson panel's state.
pub(crate) static SURFACE: Slot<Surface> = Slot::new();

/// The provider's namespace, as the strip keys its tabs (`larry-lesson:lesson`).
pub(crate) const PLUGIN: &str = "larry-lesson";
/// The panel's one tab id.
pub(crate) const TAB: &str = "lesson";
/// The tab's title.
pub(crate) const TITLE: &str = "Lesson";

/// How often the panel's files are reread, in seconds.
const POLL_SECS: f64 = 1.0;

impl LessonHost for App {
    fn lesson(&self) -> &LessonPanelState {
        &self.kernel.slots.get(&SURFACE).panel
    }

    fn lesson_mut(&mut self) -> &mut LessonPanelState {
        &mut self.kernel.slots.get_mut(&SURFACE).panel
    }

    fn objective(&self) -> ObjectiveView {
        let Some(directory) = routed_directory(self) else { return ObjectiveView::default() };
        if let Some(objective) = objective(&directory) {
            let title = objective.title().trim();
            if !title.is_empty() {
                // The sitting's mode is the composer picker's, not the panel's: the header names the
                // objective it is about and leaves the mode to the picker.
                return ObjectiveView { title: title.to_owned(), mode: String::new() };
            }
        }
        let title = larry_core::Subject::open(&directory)
            .ok()
            .map(|subject| subject.title().trim().to_owned())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| TITLE.to_owned());
        ObjectiveView { title, mode: String::new() }
    }

    fn panel_width(&self) -> f32 {
        self.kernel.slots.get(&SURFACE).pane.get().0
    }

    fn panel_height(&self) -> f32 {
        self.kernel.slots.get(&SURFACE).pane.get().1
    }

    fn request(&mut self, intent: LessonIntent) {
        // A press runs inside the frame's view, where the composer's buffer is already borrowed:
        // the steer is queued as data and the poll below writes it, which is the one place that
        // has the `Tx` a composer change wants.
        let steer = match intent {
            LessonIntent::FocusSubskill { subskill } => format!("Focus on {subskill} for the rest of this sitting."),
            LessonIntent::AskForReview { subskill } => format!("Review {subskill} before we go on."),
            LessonIntent::StartFinalAssessment => "I'm ready for the final assessment.".to_owned(),
            LessonIntent::OpenEvidence { .. } => return,
        };
        self.kernel.slots.untracked(&SURFACE).steer.set(Some(steer));
        self.kernel.slots.touch(&SURFACE);
    }

    fn curriculum(&self) -> &CurriculumState {
        &self.kernel.slots.get(&SURFACE).curriculum
    }

    fn curriculum_mut(&mut self) -> &mut CurriculumState {
        &mut self.kernel.slots.get_mut(&SURFACE).curriculum
    }

    fn sources_tab(&self) -> &SourcesState {
        &self.kernel.slots.get(&SURFACE).sources
    }

    fn sources_tab_mut(&mut self) -> &mut SourcesState {
        &mut self.kernel.slots.get_mut(&SURFACE).sources
    }

    fn open_source(&mut self, target: larry_core::SourceTarget) {
        super::open_source(self, target);
    }

    fn knowledge(&self) -> Option<&KnowledgeBase> {
        super::materials::knowledge(self)
    }

    fn material(&self) -> &MaterialState {
        &self.kernel.slots.get(&SURFACE).material
    }

    fn material_mut(&mut self) -> &mut MaterialState {
        &mut self.kernel.slots.get_mut(&SURFACE).material
    }

    fn pick_materials(&mut self) {
        // Shown by the poll, never mid-frame: the dialog is a sheet on the window this frame draws.
        super::materials::pick(self);
    }

    fn add_material(&mut self) {
        larry_lesson::dispatch_material(self, larry_lesson::MaterialEvent::Add);
    }

    fn index(&self) -> &larry_lesson::IndexState {
        super::indexing::state(self)
    }

    fn index_row(&self, path: &str) -> Option<larry_lesson::RowStage> {
        super::indexing::row_stage(self, path)
    }
}

/// The panel's one tab, as the strip lists it: first in the side pane, and the one a session with
/// nothing else open shows.
pub(crate) fn tabs() -> Vec<crate::panels::PanelTabDesc> {
    // Lesson, then the whole course, then the materials it came from (`larry_lesson::Tab`).
    vec![
        crate::panels::PanelTabDesc::new(TAB, TITLE).first(),
        crate::panels::PanelTabDesc::new(Tab::Curriculum.id(), Tab::Curriculum.title()),
        crate::panels::PanelTabDesc::new(Tab::Sources.id(), Tab::Sources.title()),
    ]
}

/// The panel itself, drawn for the strip's active tab at the pane's size.
pub(crate) fn view(s: &App, p: &Pal, ctx: &crate::panels::PanelViewCtx<'_>) -> rune::El {
    s.kernel.slots.untracked(&SURFACE).pane.set((ctx.pane_size.0, ctx.pane_size.1));
    larry_lesson::panel_for(s, p, Tab::from_id(ctx.tab.id.as_str()))
}

/// The once-a-second read of the session's subject, and the steer the learner queued.
pub(crate) fn poll(s: &mut App, tx: &mut rune::Tx) {
    steer(s);
    let Some(directory) = routed_directory(s) else {
        crate::session::timeline::viz::set_subject(None);
        return;
    };
    crate::session::timeline::viz::set_subject(Some(directory.clone()));
    // A session that belongs to a subject opens the lesson panel where the Review panel used to
    // be, as the opencode build opened that one. The `--larry-subject` lever opens it too.
    open_once(s, &directory);
    let clock = *s.clock;
    let question_open = super::ask::bare(s);
    let question_flipped = s.kernel.slots.untracked(&SURFACE).question_open.get() != question_open;
    let (checked, primed) = {
        let surface = s.kernel.slots.untracked(&SURFACE);
        (surface.checked.get(), surface.source.borrow().is_some())
    };
    // `--larry-subject <slug>`: the panel of that subject beside whatever session is on screen,
    // for a shot. A live run reads the session's own directory below.
    if !primed && super::shown_subject().as_deref() == Some(subject_slug(&directory).as_str()) {
        prime(s, &directory);
        if let Some(id) = s.active_session_id().map(str::to_owned) {
            open_tabs(s, &id, &shown_tab());
        }
    }
    // A finished index read, and a finished indexing job, land on the frame they wake, not a
    // second later. The folder is compared with the index on its own gate (`SCAN_SECS`), so a file
    // *Add material* just copied starts indexing in the frame that copied it rather than after the
    // next second of `not indexed`.
    super::materials::land(s, tx, &directory);
    super::indexing::land(s);
    super::indexing::poll(s, &directory);
    if !question_flipped && checked > 0.0 && clock - checked < POLL_SECS {
        return;
    }
    s.kernel.slots.get_mut(&SURFACE).checked.set(clock);
    let Some(subject) = larry_core::Subject::open(&directory).ok() else { return };
    let fingerprint = subject.fingerprint();
    // The index is read off the frame thread, and its result is landed by a later poll: it runs
    // before the fingerprint short-circuit below, or a subject whose files have not moved would
    // never get one. A file that appears in `sources/` moves the fingerprint, so the row is there
    // when the indexer starts on it.
    super::materials::poll(s, tx, &directory, fingerprint);
    let source = s.kernel.slots.untracked(&SURFACE).source.borrow().clone();
    if !question_flipped
        && let Some((seen, seen_stamp)) = &source
        && seen == &directory
        && *seen_stamp == fingerprint
    {
        return;
    }
    {
        let surface = s.kernel.slots.get_mut(&SURFACE);
        surface.source.replace(Some((directory.clone(), fingerprint)));
        surface.question_open.set(question_open);
    }
    let data = load(&directory, question_open);
    let now = *s.clock;
    larry_lesson::dispatch(s, LessonEvent::DataChanged { data, now });
    reload_course(s, &directory);
    s.kernel.slots.touch(&SURFACE);
}

/// The Curriculum and Sources tabs' reads, on the same fingerprint as the lesson's: a few small
/// files, so they are read where the lesson's are. The index (`LessonHost::knowledge`) is handed
/// in when it has landed, so a unit's chips and a source's pages and outline come with it; a
/// source the index has not seen yet still reads its outline out of `sources/index.md`.
pub(crate) fn reload_course(s: &mut App, directory: &std::path::Path) {
    let today = larry_core::date::today();
    let curriculum = {
        let kb = s.knowledge();
        larry_lesson::curriculum::load(directory, kb, &today)
    };
    larry_lesson::dispatch_curriculum(s, CurriculumEvent::DataChanged { data: curriculum });
    let sources = {
        let kb = s.knowledge();
        larry_lesson::sources::load(directory, kb)
    };
    larry_lesson::dispatch_sources(s, SourcesEvent::DataChanged { data: Some(sources) });
    s.kernel.slots.touch(&SURFACE);
}

/// The subject and objective the routed session runs in, read once: `subject.json`'s
/// `active_objective`, which is the objective the agents' own preamble names
/// (`servers::acp::objective`).
fn load(directory: &std::path::Path, question_open: bool) -> Option<LessonData> {
    let objective = objective(directory)?;
    let map = objective.skill_map().ok()?;
    let plan = objective.plan().ok();
    Some(LessonData::new(map, plan, objective.phase(), larry_core::date::today()).with_question_open(question_open))
}

/// The subject's active objective, opened.
fn objective(directory: &std::path::Path) -> Option<larry_core::Objective> {
    larry_core::Subject::open(directory).ok()?.active_objective()
}

/// A directory's own folder name, for the `--larry-subject` lever.
fn subject_slug(directory: &std::path::Path) -> String {
    directory.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The routed session's subject directory, for the source links it opens.
pub(crate) fn subject_directory(s: &App) -> Option<PathBuf> {
    routed_directory(s)
}

/// The routed session's directory: where its subject lives.
fn routed_directory(s: &App) -> Option<PathBuf> {
    let id = s.active_session_id()?;
    // `--larry-subject <slug>`: that subject's folder in the library, whatever session the fixture
    // has on screen (its sessions live outside the library), so the shot shows the real panel.
    if let Some(slug) = super::shown_subject()
        && let Some(root) = super::seam::library_root()
    {
        return Some(root.join(slug));
    }
    s.session(id).map(|info| PathBuf::from(&info.directory))
}

/// Opens the panel once per session, for a session in a subject (or under the `--larry-subject`
/// lever), and remembers which one so a close is not undone a frame later.
fn open_once(s: &mut App, directory: &std::path::Path) {
    let Some(session) = s.active_session_id().map(str::to_owned) else { return };
    let belongs = super::shown_subject().is_some() || larry_core::Subject::open(directory).is_ok();
    if !belongs || s.kernel.slots.untracked(&SURFACE).opened.borrow().as_deref() == Some(session.as_str()) {
        return;
    }
    s.kernel.slots.get_mut(&SURFACE).opened.replace(Some(session.clone()));
    open_tabs(s, &session, &shown_tab());
}

/// Puts all three tabs in the side pane's strip, in their order, and shows `active`: the panel is
/// one provider, so the course and its materials sit beside the lesson rather than behind `+`.
fn open_tabs(s: &mut App, session: &str, active: &str) {
    let pane = Some(crate::panels::SessionPane::Side);
    for (i, tab) in [Tab::Lesson, Tab::Curriculum, Tab::Sources].into_iter().enumerate() {
        s.open_side_tab_for_session(session, &crate::panels::panel_key(PLUGIN, tab.id()), pane, false, i == 0);
    }
    if active != Tab::Sources.id() {
        s.open_side_tab_for_session(session, &crate::panels::panel_key(PLUGIN, active), pane, false, active == TAB);
    }
}

/// The tab the panel opens on: `--larry-tab curriculum|sources`, the lever that puts the other
/// tabs on screen for a shot; the lesson otherwise.
fn shown_tab() -> String {
    crate::arg("--larry-tab").map_or_else(|| TAB.to_owned(), |id| Tab::from_id(&id).id().to_owned())
}

/// The queued steer into the composer, so the learner can send it as their next prompt.
fn steer(s: &mut App) {
    let Some(steer) = s.kernel.slots.untracked(&SURFACE).steer.take() else { return };
    s.kernel.slots.get_mut(&SURFACE).steer.set(None);
    let edit = s.composer_edit_mut();
    if !edit.text.trim().is_empty() {
        // What was being written stays: the steer follows it on its own line.
        edit.text.push('\n');
    }
    edit.text.push_str(&steer);
    s.composer.focused = true;
    crate::status_toast::say(s, "Added to composer".to_owned(), "Press Enter to send to Larry.".to_owned());
    s.kernel.slots.touch(&SURFACE);
}

/// A story's stage, or a restore: the panel's data for `directory`, without waiting for the poll.
pub(crate) fn prime(s: &mut App, directory: &std::path::Path) {
    let data = load(directory, super::ask::bare(s));
    let now = *s.clock;
    larry_lesson::dispatch(s, LessonEvent::DataChanged { data, now });
    reload_course(s, directory);
}

/// Shows the panel in the routed session's side pane, as a press on its strip tab does: the dock's
/// *Show progress* opens the map this way, with no `Tx` of its own to settle a spring.
pub(crate) fn show(s: &mut App) {
    let Some(id) = s.active_session_id().map(str::to_owned) else { return };
    s.kernel.slots.get_mut(&SURFACE).opened.replace(Some(id.clone()));
    open_tabs(s, &id, TAB);
}
