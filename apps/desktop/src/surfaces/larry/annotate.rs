//! Annotations on a source (`docs/larry/LIBRARY_FORMAT.md` §13.1): the learner's highlights, notes
//! and questions, and the passages the tutor pointed at, drawn over the source viewer's pages.
//!
//! `features/larry-sources/src/annotate` owns the bar, the note field, the Notes list and the
//! machine; this module is its host. The records are `larry_core`'s, read from the routed
//! subject's `sources/annotations.jsonl` whenever the subject's fingerprint moves, and every write
//! is one appended line (`Subject::append_annotation`, `delete_annotation`). *Ask Larry* puts the
//! passage in the composer as a pending note card, the official quote flow's
//! (`features/annotations`), carrying its `larry-src:` link.
//!
//! Ask Larry about a **drawing** sends the picture itself: `larry_kb::render::render_region_with`
//! crops the page and fills the learner's strokes into it with the same perfect-freehand outline
//! the page draws (`features/larry-sources/src/annotate/ink.rs`, `outline`), then the PNG lands in
//! the composer exactly as a pasted image does (`attach_pasted_image`), beside the quote card. The
//! render runs on a worker thread, as the viewer's pages do: thread, queue, poll.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use larry_core::annotations::Annotation;
#[cfg(not(target_arch = "wasm32"))]
use larry_core::annotations::InkColor;
#[cfg(not(target_arch = "wasm32"))]
use larry_sources::annotate::{ASK_PAD, ink};
use larry_sources::annotate::{Annotate, AnnotateHost, AskQuote, AskRegion, Event, Ink, LETTER, SelectionState};
use larry_sources::{Overlay, Selection};
use opencode_kernel::Slot;

use crate::App;

/// The annotation surface's state: the machine, and the records as last read.
#[derive(Default)]
pub struct Surface {
    annotate: Annotate,
    /// The pen, the eraser and the highlight drag.
    ink: Ink,
    /// The source the viewer last drew a page of: where a waiting ink group is written.
    drawing: std::cell::RefCell<Option<String>>,
    records: Vec<Annotation>,
    /// The subject the records came from, and its fingerprint then.
    read: Option<(PathBuf, u64)>,
    /// Frame clock of the last fingerprint check, so `poll` does not walk the subject tree every frame.
    checked: std::cell::Cell<f64>,
}

/// The annotation surface's state.
pub(crate) static SURFACE: Slot<Surface> = Slot::new();

/// The long side a drawing is rendered to: what the tutor's eyes get, `larry-kb`'s own cap.
#[cfg(not(target_arch = "wasm32"))]
const MAX_PX: u32 = 1200;

/// A drawing rendered off the frame thread: the place it is (`larry-src:`), and the PNG or why it
/// could not be made.
type Pictured = (String, Result<Vec<u8>, String>);

/// Pictures rendered and waiting for the poll to attach them.
fn pictured() -> &'static Mutex<Vec<Pictured>> {
    static PICTURED: OnceLock<Mutex<Vec<Pictured>>> = OnceLock::new();
    PICTURED.get_or_init(|| Mutex::new(Vec::new()))
}

/// The viewer drew a page of `source`: the ink layer on it is the one a group belongs to.
/// Never overwrite `drawing` while an ink group from another source is still waiting to flush.
pub(crate) fn drawing_on(s: &App, source: Option<String>) {
    if source.is_none() {
        return;
    }
    let surface = s.kernel.slots.untracked(&SURFACE);
    if surface.ink.state.grouping() && surface.drawing.borrow().is_some() {
        return;
    }
    surface.drawing.replace(source);
}

/// Whether the annotation selection bar or note editor is open (for the `EscapeLayer`).
pub(crate) fn bar_open(s: &App) -> bool {
    s.kernel
        .slots
        .try_untracked(&SURFACE)
        .is_some_and(|surface| !matches!(surface.annotate.state, SelectionState::Idle))
}

/// Dismisses the annotation bar on Escape.
pub(crate) fn dismiss(s: &mut App) {
    s.post(Event::Clear);
}

/// Rereads the routed subject's annotations when its fingerprint moved, and writes an ink group
/// whose 1.2 s has run out.
pub(crate) fn poll(s: &mut App) {
    attach_pictures(s);
    if s.ink().state.grouping() {
        let source = s.kernel.slots.untracked(&SURFACE).drawing.borrow().clone();
        if let Some(source) = source {
            let now = *s.clock;
            s.post_ink(&source, larry_sources::annotate::ink::Event::Due { now });
        }
    }
    let Some(subject_dir) = super::lesson::subject_directory(s) else { return };
    let clock = *s.clock;
    {
        let surface = s.kernel.slots.untracked(&SURFACE);
        let needs_immediate = surface.read.as_ref().is_none_or(|(dir, _)| *dir != subject_dir);
        let checked = surface.checked.get();
        if !needs_immediate && checked > 0.0 && clock - checked < 1.0 {
            return;
        }
        surface.checked.set(clock);
    }
    let Ok(subject) = larry_core::Subject::open(&subject_dir) else { return };
    let stamp = subject.fingerprint();
    let seen = s.kernel.slots.untracked(&SURFACE).read.as_ref().is_some_and(|(dir, at)| *dir == subject_dir && *at == stamp);
    if seen {
        return;
    }
    let records = subject.annotations().map(|all| all.items).unwrap_or_default();
    let surface = s.kernel.slots.get_mut(&SURFACE);
    surface.records = records;
    surface.read = Some((subject_dir, stamp));
}

/// What the store knows about `source`'s `page`, as the viewer draws it.
pub(crate) fn overlays(s: &App, source: &str, page: u32) -> Vec<Overlay> {
    AnnotateHost::overlays(s, source, page)
}

/// The reader selected text on `source`'s `page`: the bar opens over it.
pub(crate) fn select(_s: &mut App, source: &str, page: u32, selection: Selection) {
    let _ = (source, page, selection);
    // The page view hands its drag to `annotate::ink_layer`, which posts `Event::Select` itself
    // with the text it read; the viewer's own hook has nothing left to do.
}

/// The subject a write goes to.
fn subject(s: &App) -> Option<larry_core::Subject> {
    larry_core::Subject::open(super::lesson::subject_directory(s)?).ok()
}

/// The attempt the machine is waiting on, so the write's answer reaches the right one.
fn saved(s: &mut App, ok: bool) {
    let attempt = match &s.kernel.slots.untracked(&SURFACE).annotate.state {
        SelectionState::Saving { attempt, .. } => *attempt,
        _ => return,
    };
    s.post(Event::Saved { attempt, ok });
    // Read back what was written, so the page draws it on the next frame.
    s.kernel.slots.get_mut(&SURFACE).read = None;
}

/// The drawings the workers finished, into the composer: the picture of the page, beside the quote
/// card that already names the place. A failed render leaves the card alone and says why.
fn attach_pictures(s: &mut App) {
    let done: Vec<Pictured> = pictured().lock().map(|mut queue| std::mem::take(&mut *queue)).unwrap_or_default();
    for (link, result) in done {
        match result {
            Ok(png) => {
                // The pasted-image path itself, so the model reads it as a picture of the page.
                if session_view::composer::attachments::attach_pasted_image(s, "image/png", "png", png) {
                    s.composer.focused = true;
                } else {
                    crate::status_toast::fail(s, "The drawing was not attached".to_owned(), link);
                }
            }
            Err(message) => crate::status_toast::fail(s, "The drawing was not pictured".to_owned(), message),
        }
    }
}

/// Render the drawing `region` is about on a worker thread: the page cropped to the strokes, the
/// strokes filled into it, and the PNG queued for [`attach_pictures`].
///
/// A browser build has no PDFium and keeps the text card alone, so the caller gates this.
#[cfg(not(target_arch = "wasm32"))]
fn start_picture(s: &App, region: &AskRegion) {
    let Some((_, bytes)) = super::viewer::source_pdf(s, &region.source) else { return };
    let ink = ink_of(s, region);
    let (page, rect, link) = (region.page, region.rect, region.link.clone());
    std::thread::spawn(move || {
        let result = larry_kb::render::render_region_with(&bytes, page, rect, MAX_PX, &ink)
            .map_err(|error| error.to_string());
        if let Ok(mut queue) = pictured().lock() {
            queue.push((link, result));
        }
        super::viewer::wake();
    });
}

/// The strokes of the drawing `region` is about, as `larry-kb` fills them: each stroke's
/// perfect-freehand outline in page fractions, in the ink it was drawn in.
#[cfg(not(target_arch = "wasm32"))]
fn ink_of(s: &App, region: &AskRegion) -> Vec<larry_kb::render::Ink> {
    // The record the region came from: `AskRegion::of` built `rect` from exactly this drawing's
    // bounds, and the machine only asks about a saved row.
    let surface = s.kernel.slots.untracked(&SURFACE);
    let Some(record) = surface.records.iter().find(|annotation| {
        annotation.is_ink()
            && annotation.page == Some(region.page)
            && annotation.source == region.source
            && annotation.ink_bounds(ASK_PAD) == Some(region.rect)
    }) else {
        return Vec::new();
    };
    record
        .strokes
        .iter()
        .map(|stroke| larry_kb::render::Ink {
            polygon: ink::outline(&stroke.points, stroke.width),
            rgba: ink_rgba(stroke.color),
        })
        .collect()
}

/// An ink's colour as straight-alpha RGBA8, in the light palette the page is paper in.
#[cfg(not(target_arch = "wasm32"))]
fn ink_rgba(ink: InkColor) -> [u8; 4] {
    let color = ink::ink_color(opencode_ui::palette::pal(false), ink);
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    [channel(color.r), channel(color.g), channel(color.b), channel(color.a)]
}

impl AnnotateHost for App {
    fn annotations(&self) -> &[Annotation] {
        &self.kernel.slots.get(&SURFACE).records
    }

    fn annotate(&self) -> &Annotate {
        &self.kernel.slots.get(&SURFACE).annotate
    }

    fn annotate_mut(&mut self) -> &mut Annotate {
        &mut self.kernel.slots.get_mut(&SURFACE).annotate
    }

    fn ink(&self) -> &Ink {
        &self.kernel.slots.get(&SURFACE).ink
    }

    fn ink_mut(&mut self) -> &mut Ink {
        &mut self.kernel.slots.get_mut(&SURFACE).ink
    }

    fn page_text(&self, source: &str, page: u32) -> Option<&[(char, [f32; 4])]> {
        super::viewer::page_text(self, source, page)
    }

    fn page_points(&self, source: &str) -> [f32; 2] {
        super::viewer::page_points(self, source).unwrap_or(LETTER)
    }

    /// Ask Larry about a drawing: the page and the box around the strokes, as a pending card with
    /// the passage's link, so the tutor opens the place the learner marked.
    fn ask_region(&mut self, region: AskRegion) {
        let [x0, y0, x1, y1] = region.rect;
        let note = opencode_kit::model::NoteComment {
            origin: "larry-source".into(),
            label: format!("{} · p. {} · drawing", region.source, region.page),
            title: None,
            subtitle: None,
            icon: None,
            subject: format!(
                "what I drew on page {} of {} ({}), around {:.0}–{:.0}% across and {:.0}–{:.0}% down the page",
                region.page,
                region.source,
                region.link,
                x0 * 100.0,
                x1 * 100.0,
                y0 * 100.0,
                y1 * 100.0
            ),
            comment: String::new(),
            href: Some(region.link.clone()),
            live_subject: None,
            live_href: None,
        };
        opencode_feature_annotations::QuoteHost::quotes_mut(self).push(note);
        self.composer.focused = true;
        // The picture of it, rendered off the frame thread and attached when it lands; a browser
        // build has no PDFium, so it keeps the text card alone.
        #[cfg(not(target_arch = "wasm32"))]
        start_picture(self, &region);
    }

    fn persist(&mut self, annotation: Annotation) {
        let written = subject(self).map(|subject| subject.append_annotation(&annotation));
        let ok = matches!(written, Some(Ok(())));
        if let Some(Err(error)) = written {
            crate::status_toast::fail(self, "Annotation not saved".to_owned(), error.to_string());
        }
        self.kernel.slots.get_mut(&SURFACE).read = None;
        saved(self, ok);
    }

    fn remove(&mut self, id: &str) {
        let written = subject(self).map(|subject| subject.delete_annotation(id));
        let ok = matches!(written, Some(Ok(())));
        if let Some(Err(error)) = written {
            crate::status_toast::fail(self, "Annotation not removed".to_owned(), error.to_string());
        }
        self.kernel.slots.get_mut(&SURFACE).read = None;
        saved(self, ok);
    }

    fn ask_quote(&mut self, ask: AskQuote) {
        let label = if ask.label.is_empty() { ask.source.clone() } else { format!("{} · {}", ask.source, ask.label) };
        let note = opencode_kit::model::NoteComment {
            origin: "larry-source".into(),
            label,
            title: None,
            subtitle: None,
            icon: None,
            subject: format!("this passage of {} ({}): {}", ask.source, ask.link, ask.prompt_text()),
            comment: String::new(),
            href: Some(ask.link.clone()),
            live_subject: None,
            live_href: None,
        };
        opencode_feature_annotations::QuoteHost::quotes_mut(self).push(note);
        self.composer.focused = true;
    }
}
