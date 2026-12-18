//! The reader itself: Darkline's app state and view in a Rune runtime of its own, with Larry's
//! window standing in for the window it would have.
//!
//! The runtime is stepped when the window draws ([`Reader::frame`], from `gpu`), so its clock, its
//! scrolling and its springs run at the window's pace. Input is queued on it as it arrives. What it
//! asks of a window (a link, a file dialog, the clipboard) waits for the host's poll
//! ([`Reader::deliver`]), which has a `Tx`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use reader_desktop::app::{self, App};
use reader_desktop::{keymap, launch, nav, recovery};
use rune::clipboard::MemoryClipboard;
use rune::dirs::AppDirs;
use rune::{Cursor, Env, Ime, KeyEvent, Mods, PathAction, PhysicalInput, PointerButton, Runtime, Tx, Waker};

use crate::jump::{self, Book, Jump, Place};
use crate::pace::{self, Bell, Pace};
use crate::pick::{self, Offer, Picked};

/// The longest the reader's clock may fall behind before input is stamped with it: longer, and a
/// double click after a still minute would be two single ones.
const BEHIND: f64 = 0.05;

/// A file dialog the reader asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Dialog {
    /// None is wanted, or the one wanted has not been shown yet.
    #[default]
    Closed,
    /// The window is showing it; its answer comes back through [`Reader::answer`].
    Shown,
}

/// Whether the host has seen what the last frames changed of what it draws with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum News {
    #[default]
    Read,
    Unread,
}

/// What the host's view draws with, as of the reader's last frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Look {
    pub cursor: Cursor,
    /// Where the reader's text caret is, in its points, while a field of its has the keyboard.
    pub caret: Option<[f32; 4]>,
    /// The document on screen.
    pub path: Option<PathBuf>,
    pub title: String,
}

/// Where the host's state keeps its window's reader. It is stepped and read while the host's state
/// is only borrowed (its view, its compositor), so it sits in a cell of its own.
pub type Cell = RefCell<Option<Reader>>;

/// How the reader's handlers find it from the host's state.
pub type Access<S> = fn(&S) -> &Cell;

/// Runs `f` on the reader, when there is one.
pub(crate) fn with<S>(s: &S, access: Access<S>, f: impl FnOnce(&mut Reader)) {
    if let Ok(mut cell) = access(s).try_borrow_mut()
        && let Some(reader) = cell.as_mut()
    {
        f(reader);
    }
}

pub struct Reader {
    pub(crate) rt: Runtime<App>,
    pub(crate) bell: Arc<Bell>,
    pub(crate) pace: Pace,
    /// Whether the host draws dark.
    pub(crate) dark: bool,
    /// The host's own zoom, as of the last frame: how many of the reader's points one of the
    /// host's layout points is.
    pub(crate) zoom: f32,
    board: MemoryClipboard,
    /// The clipboard revision last handed to or taken from the window.
    copied: u64,
    jump: Jump,
    offer: Offer,
    dialog: Dialog,
    news: News,
    look: Look,
    /// The window's clock at the reader's last frame.
    at: f64,
    mods: Mods,
    /// The last place the pointer was let go, in the reader's points.
    released: [f32; 2],
}

/// Darkline's poll, with its offer to become the system's PDF reader kept from ever being due: the
/// copy inside Larry is no app the system could open a file with.
fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    s.default_app = Default::default();
    app::poll(s, now, tx)
}

impl Reader {
    /// A reader with nothing open. `dirs` are the folders it keeps its recovery copies and its
    /// session in: Larry's own, never those of a Darkline installed beside it.
    /// `window` wakes the window that draws it.
    pub fn new(dirs: Option<AppDirs>, window: Waker) -> Self {
        reader_desktop::init_headless_process();
        // Darkline's own state with nothing restored; discard any tabs opened from Larry's CLI
        // arguments (`rune::extra_args()`), then turn workers on as in a window unless scripted.
        let mut state = app::init_with(true);
        state.tabs.clear();
        state.active = 0;
        state.recent.clear();
        state.headless = rune::is_headless();
        state.dirs = dirs;
        app::setup(&mut state, pace::waker());
        let mut rt = Runtime::new(state, reader_desktop::view, (900.0, 1100.0), Env::new(true, 1.0));
        rt.poll = Some(poll);
        rt.on_key = Some(keymap::after);
        rt.set_tab_visits_controls(true);
        rt.set_live_waker(pace::waker());
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        Self {
            rt,
            bell: Bell::new(window),
            pace: Pace::default(),
            dark: true,
            zoom: 1.0,
            copied: board.revision(),
            board,
            jump: Jump::default(),
            offer: Offer::default(),
            dialog: Dialog::default(),
            news: News::default(),
            look: Look::default(),
            at: 0.0,
            mods: Mods::default(),
            released: [0.0, 0.0],
        }
    }

    pub(crate) fn look(&self) -> &Look {
        &self.look
    }

    /// Whether the document, its title, the cursor or the passage picked changed since the host last
    /// asked: its view of the reader is out of date.
    pub fn news(&mut self) -> bool {
        std::mem::take(&mut self.news) == News::Unread
    }

    /// The document on screen.
    pub fn path(&self) -> Option<&Path> {
        self.look.path.as_deref()
    }

    /// Its title, empty with none open.
    pub fn title(&self) -> &str {
        &self.look.title
    }

    /// The passage the learner selected, while a bar is offered over it.
    pub fn picked(&self) -> Option<&Picked> {
        self.offer.picked()
    }

    /// Opens the document at `path`, or turns to its tab, and goes to `place` in it.
    pub fn open(&mut self, path: &Path, place: Place) {
        // Darkline knows a document by its real path.
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let to = path.clone();
        self.rt.update(move |s, _| s.open_path(to));
        self.jump.step(jump::Event::Asked { path, place });
        self.land();
        self.bell.ask();
    }

    /// Lands a waiting jump if its book is laid out.
    fn land(&mut self) {
        let Some(path) = self.jump.path() else { return };
        let s = &self.rt.state;
        let book = match s.tabs.get(s.active) {
            Some(tab) if tab.path != path => Book::Opening,
            Some(tab) if tab.error.is_some() => Book::Failed,
            Some(tab) if tab.doc.is_some() && tab.view.placed => Book::LaidOut,
            Some(_) => Book::Opening,
            None => Book::Failed,
        };
        let Some(place) = self.jump.step(jump::Event::Looked(book)) else { return };
        let Some(page) = place.page else { return };
        self.rt.update(move |s, _| {
            let page = page as usize - 1;
            let marked = s.tab().and_then(|tab| tab.doc.as_ref()).and_then(|doc| pick::passage(doc, page, &place.passage));
            let top = marked.as_ref().map(|(_, top)| *top);
            nav::jump(s, |s| s.go_to_page(page, top));
            if let (Some((selection, _)), Some(tab)) = (marked, s.tab_mut()) {
                tab.view.selection = Some(selection);
            }
        });
        // The passage Larry marked is not one the learner picked: no bar comes up over it.
        self.offer.step(pick::Event::Marked(self.rt.state.tab().and_then(|tab| tab.view.selection)));
    }

    /// Whether the window has to draw the reader again for `size` at `scale`.
    pub(crate) fn due(&self, size: (f32, f32), scale: f32, now: f64) -> bool {
        self.pace != Pace::Still
            || self.bell.asked()
            || self.rt.has_pending_input()
            || self.rt.live_pending()
            || self.rt.window_viewport() != size
            || self.rt.window_scale() != scale
            || self.rt.wake_deadline().is_some_and(|at| at <= self.rt.clock + (now - self.at))
    }

    /// One frame of the reader at the window's `now`: `size` in points, `scale` device pixels each.
    pub(crate) fn frame(&mut self, size: (f32, f32), scale: f32, now: f64) {
        self.bell.answered();
        self.rt.set_system_dark(self.dark);
        if self.rt.window_viewport() != size || self.rt.window_scale() != scale {
            self.rt.set_viewport(size, scale);
        }
        self.step(now);
        self.land();
        // A menu the runtime wants a window to show has none here: Darkline draws its own.
        if self.rt.popup_menu().is_some() {
            self.rt.resolve_popup(None).ok();
        }
        self.rt.shell_request = None;
        let moving = self.rt.animating || self.rt.has_pending_input() || self.rt.live_pending();
        self.pace = if moving { Pace::Moving } else { Pace::Still };
        if !moving && let Some(at) = self.rt.wake_deadline() {
            self.bell.ring_after(std::time::Duration::from_secs_f64((at - self.rt.clock).clamp(0.0, 3600.0)));
        }
        if self.settle() {
            self.news = News::Unread;
        }
        if self.news == News::Unread || self.wants_window() {
            self.bell.wake();
        }
    }

    /// Steps the runtime to the window's `now`.
    fn step(&mut self, now: f64) {
        let dt = if self.at == 0.0 { 0.0 } else { (now - self.at).max(0.0) };
        self.at = now;
        self.rt.frame(dt);
    }

    /// Takes the reader's clock up to `now`, so what is queued next is stamped with its own time.
    fn catch_up(&mut self, now: f64) {
        if now - self.at > BEHIND {
            self.step(now);
        }
        self.bell.ask();
    }

    /// Reads what the host draws with, after a frame; whether any of it changed.
    fn settle(&mut self) -> bool {
        let s = &self.rt.state;
        let tab = s.tab();
        let look = Look {
            cursor: self.rt.cursor(),
            caret: self.rt.ime_area.map(|area| area.map(|edge| edge / self.zoom)),
            path: tab.map(|tab| tab.path.clone()),
            title: tab.map(|tab| tab.title.clone()).unwrap_or_default(),
        };
        let mut changed = look != self.look;
        self.look = look;
        // A selection still being dragged is not one yet.
        if !self.rt.pressing() {
            let now = tab.and_then(|tab| tab.view.selection).filter(|selection| !selection.is_empty());
            if self.offer.differs(now) {
                let picked = now.and_then(|selection| pick::read(tab?, &selection, self.released.map(|edge| edge / self.zoom)));
                changed |= self.offer.step(pick::Event::Settled(now, picked));
            }
        }
        changed
    }

    /// Whether the reader asked for something only the window can do.
    fn wants_window(&self) -> bool {
        self.copied != self.board.revision() || (self.dialog == Dialog::Closed && self.rt.file_dialog().is_some())
    }

    /// Hands what the reader asked of a window to the host's. A file dialog's choice comes back
    /// through `access`.
    pub fn deliver<S: 'static>(&mut self, access: Access<S>, tx: &mut Tx) {
        for url in self.rt.take_url_requests() {
            let _ = harness_log::open_url(tx, &url);
        }
        for request in self.rt.take_path_requests() {
            match request.action {
                PathAction::Open => tx.open_path(&request.path).ok(),
                PathAction::Reveal => tx.reveal_path(&request.path).ok(),
            };
        }
        let revision = self.board.revision();
        if revision != self.copied {
            self.copied = revision;
            if let Some(content) = self.board.content() {
                tx.copy_rich(content);
            }
        }
        if self.dialog == Dialog::Shown {
            return;
        }
        let Some((kind, options)) = self.rt.file_dialog().map(|(kind, options)| (kind, options.clone())) else { return };
        self.dialog = Dialog::Shown;
        let one = move |s: &mut S, chosen: rune::FileDialogResult, _: &mut Tx| with(s, access, |reader| reader.answer(chosen.ok().flatten().map(|path| vec![path])));
        match kind {
            rune::FileDialogKind::Save => tx.save_file(options, one),
            rune::FileDialogKind::Folder => tx.open_folder(options, one),
            rune::FileDialogKind::Open if self.rt.file_dialog_multiple() => {
                tx.open_files(options, move |s: &mut S, chosen, _| with(s, access, |reader| reader.answer(chosen.ok().flatten())));
            }
            rune::FileDialogKind::Open => tx.open_file(options, one),
        }
    }

    /// The window's file dialog closed, on `paths` or on nothing.
    fn answer(&mut self, paths: Option<Vec<PathBuf>>) {
        self.dialog = Dialog::Closed;
        if self.rt.file_dialog_multiple() {
            self.rt.resolve_file_dialog_files(paths).ok();
        } else {
            self.rt.resolve_file_dialog(paths.and_then(|paths| paths.into_iter().next())).ok();
        }
        self.bell.ask();
    }

    // Input, in the reader's points, at the window's `now`.

    fn hold(&mut self, mods: Mods) {
        if mods == self.mods {
            return;
        }
        self.mods = mods;
        self.rt.physical_input(PhysicalInput::Modifiers(mods));
        self.rt.update_if(|s, _| reader_desktop::split::alt(s, mods.alt));
    }

    pub(crate) fn moved(&mut self, at: [f32; 2], mods: Mods, now: f64) {
        self.catch_up(now);
        self.hold(mods);
        self.rt.pointer_move(at[0], at[1]);
    }

    pub(crate) fn left(&mut self, now: f64) {
        self.catch_up(now);
        self.rt.pointer_leave();
    }

    pub(crate) fn pressed(&mut self, at: [f32; 2], button: PointerButton, mods: Mods, now: f64) {
        self.moved(at, mods, now);
        match button {
            PointerButton::Primary => self.rt.pointer_down(at[0], at[1]),
            other => self.rt.button_down(at[0], at[1], other),
        }
    }

    pub(crate) fn let_go(&mut self, at: [f32; 2], button: PointerButton, now: f64) {
        self.catch_up(now);
        self.released = at;
        match button {
            PointerButton::Primary => self.rt.pointer_up(at[0], at[1]),
            other => self.rt.button_up(at[0], at[1], other),
        }
    }

    pub(crate) fn cancelled(&mut self, now: f64) {
        self.catch_up(now);
        self.rt.cancel_pointer();
    }

    pub(crate) fn right_clicked(&mut self, at: [f32; 2], mods: Mods, now: f64) {
        self.moved(at, mods, now);
        self.rt.secondary_down(at[0], at[1]);
        self.rt.secondary_up(at[0], at[1]);
    }

    /// Something that moves the page under the bar: it goes until another passage is picked.
    pub(crate) fn scrolled(&mut self, now: f64) -> bool {
        self.catch_up(now);
        self.offer.step(pick::Event::Scrolled)
    }

    pub(crate) fn key(&mut self, ev: &KeyEvent, repeat: bool, now: f64) {
        self.catch_up(now);
        self.hold(ev.mods);
        // The keymap sees a key before whatever has the focus, as the window's key capture has it.
        let mut taken = false;
        self.rt.update_if(|s, tx| {
            taken = keymap::dispatch(s, ev, tx);
            taken
        });
        match (taken, repeat) {
            (true, _) => {}
            (false, true) => self.rt.repeat_key(ev.clone()),
            (false, false) => self.rt.key(ev.clone()),
        }
    }

    pub(crate) fn key_up(&mut self, ev: &KeyEvent, now: f64) {
        self.catch_up(now);
        self.hold(ev.mods);
        self.rt.key_up(ev.clone());
    }

    /// Text the window's input method made, when the reader has the keyboard; whether it took it.
    pub fn ime(&mut self, ime: &Ime) -> bool {
        if !self.rt.window_focused() {
            return false;
        }
        self.rt.ime(ime.clone());
        self.bell.ask();
        true
    }

    pub(crate) fn focused(&mut self, focused: bool) {
        if !focused {
            self.hold(Mods::default());
        }
        self.rt.window_focus(focused);
        self.bell.ask();
    }

    /// What the window's clipboard holds, for a paste about to be typed.
    pub(crate) fn clipboard(&mut self, content: &rune::ClipboardContent) {
        self.board.set_content(content.clone());
        self.copied = self.board.revision();
    }

    /// Writes down what would be lost with the process.
    pub fn flush(&self) {
        recovery::flush(&self.rt.state);
    }
}

/// The window drew a frame: Darkline starts drawing pages once one has (`launch::first_frame`).
pub fn on_encoded(frame: &rune::FrameEncoded) {
    let first = !launch::first_frame();
    launch::on_encoded(frame);
    if first && launch::first_frame() {
        pace::ring_all();
    }
}
