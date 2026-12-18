//! The source viewer in the side pane: Darkline's whole PDF reader (`crates/larry-reader`) in one
//! tab of the provider `larry-sources`.
//!
//! There is one reader to a window, and a citation is a jump in it: the book it names is already
//! open more often than not, and then nothing is loaded or laid out again, the page only moves. A
//! book that is not open opens in the reader's own tabs, beside the ones that are.
//!
//! What the knowledge base has to be asked (a cited chunk's boxes, the page a section starts on, the
//! book's short title) is read on a worker thread ([`kb::find`]) and lands as a second, finer jump;
//! the page the link names is on screen before that.
//!
//! A browser build has no reader (`viewer_web.rs`): its sources open in the files viewer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use larry_core::SourceTarget;
use larry_core::annotations::Annotation;
use larry_reader::{Passage, Picked, Place, Reader};
use larry_sources::annotate::{self, AnnotateHost as _, Event, Selection, SelectionState};
use opencode_kernel::Slot;
use opencode_ui::palette::Pal;
use rune::machine::{Attempt, Seq};
use rune::{Tx, col, el};

use crate::App;

/// The provider's namespace, as the strip keys its tab (`larry-sources:reader`).
pub(crate) const PLUGIN: &str = "larry-sources";
/// The reader's one tab.
const TAB: &str = "reader";
/// The gap between the place a selection was let go and the bar about it.
const BAR_GAP: f32 = 12.0;

/// What a document in the reader is to the subject.
#[derive(Clone, Debug)]
struct Book {
    /// The source id its citations and its notes name it by.
    source: String,
    /// Its short title, for the strip.
    title: String,
}

/// The finer place a link asked for, being looked up.
#[derive(Debug, Default)]
enum Lookup {
    #[default]
    Idle,
    /// The answer to this attempt is the one to jump to; an earlier one's is late.
    Finding(Attempt),
}

/// The viewer's state: the window's reader, and what the subject calls the books in it.
#[derive(Default)]
pub struct Surface {
    reader: larry_reader::Cell,
    /// This window's waker, for the reader's own frames.
    window: Option<rune::Waker>,
    books: HashMap<PathBuf, Book>,
    lookup: Lookup,
    seq: Seq,
    /// The passage the bar was last offered for.
    offered: Option<Picked>,
}

/// The viewer's state.
pub(crate) static SURFACE: Slot<Surface> = Slot::new();

/// What a worker found about a link.
struct Found {
    attempt: Attempt,
    path: PathBuf,
    book: Book,
    place: Option<Place>,
}

/// Links looked up, until the poll takes them.
static FOUND: Mutex<Vec<Found>> = Mutex::new(Vec::new());

/// The window's waker, so what a worker finished shows without waiting for input.
static WAKER: OnceLock<rune::Waker> = OnceLock::new();

/// Keeps the window's waker for the reader and the workers.
pub(crate) fn setup(s: &mut App, waker: rune::Waker) {
    s.kernel.slots.get_mut(&SURFACE).window = Some(waker.clone());
    WAKER.get_or_init(|| waker);
}

/// The window drawn again once a worker lands something.
pub(crate) fn wake() {
    if let Some(wake) = WAKER.get() {
        wake();
    }
}

/// The window's reader, as its handlers and the compositor reach it.
pub(crate) fn cell(s: &App) -> &larry_reader::Cell {
    &s.kernel.slots.untracked(&SURFACE).reader
}

/// Takes the reader to `target` in the document at `path`, and shows it; `false` when the file cannot
/// be read, and the caller opens it another way.
pub(crate) fn open(s: &mut App, session: &str, path: &Path, target: &SourceTarget) -> bool {
    if std::fs::File::open(path).is_err() {
        return false;
    }
    go(s, session, path, Place { page: target.page, passage: Passage::Whole });
    let subject = super::lesson::subject_directory(s);
    let surface = s.kernel.slots.get_mut(&SURFACE);
    let attempt = surface.seq.next();
    surface.lookup = Lookup::Finding(attempt);
    let (path, target) = (real(path), target.clone());
    surface.books.entry(path.clone()).or_insert_with(|| Book { source: target.source.clone(), title: stem(&path) });
    std::thread::spawn(move || {
        let (book, place) = kb::find(&path, &target, subject.as_deref());
        if let Ok(mut found) = FOUND.lock() {
            found.push(Found { attempt, path, book, place });
        }
        wake();
    });
    true
}

/// Takes the reader to the passage `annotation` marks in the document at `path`.
pub(crate) fn open_annotation(s: &mut App, session: &str, path: &Path, annotation: &Annotation) {
    let passage = match (annotation.rects.is_empty(), annotation.quote.is_empty()) {
        (false, _) => Passage::Points(annotation.rects.clone()),
        // The tutor names a passage by its words alone (`learn_point`).
        (true, false) => Passage::Words(annotation.quote.clone()),
        (true, true) => Passage::Whole,
    };
    go(s, session, path, Place { page: annotation.page, passage });
    let surface = s.kernel.slots.get_mut(&SURFACE);
    // A link still being looked up is not where the reader is wanted any more.
    surface.lookup = Lookup::Idle;
    let path = real(path);
    let title = stem(&path);
    surface.books.entry(path).or_insert_with(|| Book { source: annotation.source.clone(), title });
}

/// The reader at `place` in the document at `path`, its tab in front.
fn go(s: &mut App, session: &str, path: &Path, place: Place) {
    let surface = s.kernel.slots.get_mut(&SURFACE);
    let window = surface.window.clone().unwrap_or_else(|| std::sync::Arc::new(wake));
    let reader = surface.reader.get_mut().get_or_insert_with(|| {
        // Its recovery copies and its session are Larry's, in a folder beside Larry's own.
        let dirs = crate::workspace::system::dirs::app().map(|dirs| dirs.sibling(&format!("{}.reader", dirs.id())));
        Reader::new(dirs, window)
    });
    reader.open(path, place);
    s.open_side_tab_for_session(session, &crate::panels::panel_key(PLUGIN, TAB), Some(crate::panels::SessionPane::Side), false, false);
}

/// The reader's tab, named after the book on screen.
pub(crate) fn tabs(s: &App, open_ids: &[String]) -> Vec<crate::panels::PanelTabDesc> {
    if !open_ids.iter().any(|id| id == TAB) {
        return Vec::new();
    }
    let surface = s.kernel.slots.get(&SURFACE);
    let Ok(cell) = surface.reader.try_borrow() else { return Vec::new() };
    let Some(reader) = cell.as_ref() else { return Vec::new() };
    let title = reader.path().and_then(|path| surface.books.get(path)).map(|book| book.title.clone());
    let title = title.or_else(|| reader.path().map(stem)).unwrap_or_else(|| "Reader".to_owned());
    vec![crate::panels::PanelTabDesc::new(TAB, title)]
}

/// The reader, Larry's bar over the passage selected in it, and the notes on its book under it.
pub(crate) fn view(s: &App, p: &Pal, ctx: &crate::panels::PanelViewCtx<'_>) -> rune::El {
    // Read, so what the reader changes draws this again.
    let _ = s.kernel.slots.get(&SURFACE);
    let room = [ctx.pane_size.0, ctx.pane_size.1];
    let page = el()
        .key("sources-reader")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(larry_reader::surface(s, cell, p.dark))
        .children(annotate::bar(s, p, room))
        .children(annotate::editor(s, p, room));
    let source = on_screen(s).map(|(_, source)| source);
    col()
        .key("sources-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(page)
        .children(source.and_then(|source| annotate::notes_strip(s, p, &source)))
}

/// The document on screen, and what its notes call it: the source a link opened it as, or its own
/// name as the knowledge base would spell it, for one the learner opened in the reader.
fn on_screen(s: &App) -> Option<(PathBuf, String)> {
    let surface = s.kernel.slots.untracked(&SURFACE);
    let cell = surface.reader.try_borrow().ok()?;
    let path = cell.as_ref()?.path()?.to_path_buf();
    let source = surface.books.get(&path).map_or_else(|| super::sources::slug(&stem(&path)), |book| book.source.clone());
    Some((path, source))
}

/// What the workers found, what the reader asks of the window, and the passage picked in it; whether
/// the view is out of date.
pub(crate) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    for found in FOUND.lock().map(|mut found| std::mem::take(&mut *found)).unwrap_or_default() {
        changed = true;
        let surface = s.kernel.slots.get_mut(&SURFACE);
        surface.books.insert(found.path.clone(), found.book);
        match surface.lookup {
            Lookup::Finding(attempt) if attempt == found.attempt => surface.lookup = Lookup::Idle,
            _ => continue,
        }
        if let Some(place) = found.place
            && let Some(reader) = surface.reader.get_mut()
        {
            reader.open(&found.path, place);
        }
    }
    let picked = {
        let Ok(mut cell) = cell(s).try_borrow_mut() else { return changed };
        let Some(reader) = cell.as_mut() else { return changed };
        reader.deliver::<App>(cell_of, tx);
        changed |= reader.news();
        reader.picked().cloned()
    };
    offer(s, picked);
    if changed {
        s.kernel.slots.touch(&SURFACE);
    }
    changed
}

/// [`cell`], as the function pointer the reader's handlers keep.
fn cell_of(s: &App) -> &larry_reader::Cell {
    cell(s)
}

/// Larry's bar over a passage just picked, and gone with it. A note being written stays.
fn offer(s: &mut App, picked: Option<Picked>) {
    if s.kernel.slots.untracked(&SURFACE).offered == picked {
        return;
    }
    s.kernel.slots.get_mut(&SURFACE).offered = picked.clone();
    let writing = matches!(s.annotate().state, SelectionState::Editing { .. } | SelectionState::Saving { .. });
    match picked {
        _ if writing => {}
        None => s.post(Event::Clear),
        Some(picked) => {
            let Some((_, source)) = on_screen(s) else { return };
            let [x, y] = picked.at;
            s.post(Event::Select(
                Selection::new(source, picked.text)
                    .on_page(picked.page, picked.boxes)
                    .with_context(picked.before, picked.after)
                    .at([x, y + BAR_GAP]),
            ));
        }
    }
}

/// Text from the window's input method, when the reader has the keyboard.
pub(crate) fn ime(s: &mut App, ime: &rune::Ime) -> bool {
    if !cfg!(feature = "larry") {
        return false;
    }
    cell(s).try_borrow_mut().is_ok_and(|mut cell| cell.as_mut().is_some_and(|reader| reader.ime(ime)))
}

/// The window is closing: what the learner drew in a PDF and has not saved is kept to offer again.
pub(crate) fn flush(s: &App) {
    if cfg!(feature = "larry")
        && let Ok(cell) = cell(s).try_borrow()
        && let Some(reader) = cell.as_ref()
    {
        reader.flush();
    }
}

/// The file's one name, as the reader knows it.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

/// What the knowledge base knows about a link.
mod kb {
    use std::path::Path;

    use larry_core::SourceTarget;
    use larry_kb::render::{Pdf, chunk_rects};
    use larry_reader::{Passage, Place};
    use larry_sources::outline::{Heading, section_page};

    use super::{Book, stem};

    /// The book at `path`, and the place in it `target` means when that is more than the page it
    /// names: the cited chunk's own lines, or the page its section starts on.
    pub fn find(path: &Path, target: &SourceTarget, subject: Option<&Path>) -> (Book, Option<Place>) {
        let stem = stem(path);
        let index = subject.and_then(|dir| larry_kb::Kb::open_metadata_only(dir).ok().flatten());
        let meta = index.as_ref().and_then(|kb| kb.sources().ok()).and_then(|sources| {
            sources.into_iter().find(|meta| meta.id == target.source || meta.path.file_stem().is_some_and(|s| s.to_string_lossy() == stem))
        });
        let book = match meta {
            Some(meta) => Book { source: meta.id, title: meta.short },
            None => Book { source: target.source.clone(), title: stem },
        };
        let chunk = match (&index, &target.chunk) {
            (Some(kb), Some(chunk)) => chunk_rects(kb, chunk).ok(),
            _ => None,
        };
        if let Some((page, boxes)) = chunk {
            // A link that names another page than its chunk's means the page.
            let here = target.page.is_none_or(|named| named == page);
            return (book, here.then_some(Place { page: Some(page), passage: Passage::Fractions(boxes) }));
        }
        let section = target.section.as_deref().filter(|_| target.page.is_none());
        let place = section.and_then(|section| {
            let outline: Vec<Heading> =
                Pdf::open(path).ok()?.outline().into_iter().map(|entry| Heading { title: entry.title, page: entry.page }).collect();
            Some(Place { page: Some(section_page(&outline, section)?), passage: Passage::Whole })
        });
        (book, place)
    }
}
