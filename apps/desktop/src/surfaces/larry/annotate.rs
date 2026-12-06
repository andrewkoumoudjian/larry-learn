//! Annotations on a source (`docs/larry/LIBRARY_FORMAT.md` §13.1): the learner's highlights, notes
//! and questions, and the passages the tutor pointed at, drawn over the source viewer's pages.
//!
//! `features/larry-sources/src/annotate` owns the bar, the note field, the Notes list and the
//! machine; this module is its host. The records are `larry_core`'s, read from the routed
//! subject's `sources/annotations.jsonl` whenever the subject's fingerprint moves, and every write
//! is one appended line (`Subject::append_annotation`, `delete_annotation`). *Ask Larry* puts the
//! passage in the composer as a pending note card, the official quote flow's
//! (`features/annotations`), carrying its `larry-src:` link.

use std::path::PathBuf;

use larry_core::annotations::Annotation;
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
}

/// The annotation surface's state.
pub(crate) static SURFACE: Slot<Surface> = Slot::new();

/// The viewer drew a page of `source`: the ink layer on it is the one a group belongs to.
pub(crate) fn drawing_on(s: &App, source: Option<String>) {
    if source.is_some() {
        s.kernel.slots.untracked(&SURFACE).drawing.replace(source);
    }
}

/// Rereads the routed subject's annotations when its fingerprint moved, and writes an ink group
/// whose 1.2 s has run out.
pub(crate) fn poll(s: &mut App) {
    if s.ink().state.grouping() {
        let source = s.kernel.slots.untracked(&SURFACE).drawing.borrow().clone();
        if let Some(source) = source {
            let now = *s.clock;
            s.post_ink(&source, larry_sources::annotate::ink::Event::Due { now });
        }
    }
    let Some(subject_dir) = super::lesson::subject_directory(s) else { return };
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
    }

    fn persist(&mut self, annotation: Annotation) {
        let written = subject(self).map(|subject| subject.append_annotation(&annotation));
        let ok = matches!(written, Some(Ok(())));
        if let Some(Err(error)) = written {
            crate::status_toast::fail(self, "Annotation not saved".to_owned(), error.to_string());
        }
        saved(self, ok);
    }

    fn remove(&mut self, id: &str) {
        let written = subject(self).map(|subject| subject.delete_annotation(id));
        let ok = matches!(written, Some(Ok(())));
        if let Some(Err(error)) = written {
            crate::status_toast::fail(self, "Annotation not removed".to_owned(), error.to_string());
        }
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
