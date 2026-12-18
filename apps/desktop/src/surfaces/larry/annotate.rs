//! Annotations on a source (`docs/larry/LIBRARY_FORMAT.md` §13.1): the learner's notes, the passages
//! they asked about, and the ones the tutor pointed at.
//!
//! `features/larry-sources/src/annotate` owns the bar, the note field, the notes strip and the
//! machine; this module is its host. The records are `larry_core`'s, read from the routed
//! subject's `sources/annotations.jsonl` whenever the subject's fingerprint moves, and every write
//! is one appended line (`Subject::append_annotation`, `delete_annotation`). *Ask Larry* puts the
//! passage in the composer as a pending note card, the official quote flow's
//! (`features/annotations`), carrying its `larry-src:` link.
//!
//! A passage the tutor points at (`learn_point`) is a record like any other, and the reader goes to
//! it as it arrives ([`pointed`]): it is what the tutor wants looked at now.

use std::path::PathBuf;

use larry_core::annotations::{Annotation, Author};
use larry_sources::annotate::{Annotate, AnnotateHost, AskQuote, Event, SelectionState, Strip};
use opencode_kernel::Slot;

use crate::App;

/// The annotation surface's state: the machine, and the records as last read.
#[derive(Default)]
pub struct Surface {
    annotate: Annotate,
    strip: Strip,
    records: Vec<Annotation>,
    /// The subject the records are of.
    subject: Option<PathBuf>,
    /// The subject's fingerprint when they were read; `None` once a write made them out of date.
    read: Option<(PathBuf, u64)>,
    /// Frame clock of the last fingerprint check, so `poll` does not walk the subject tree every frame.
    checked: std::cell::Cell<f64>,
}

/// The annotation surface's state.
pub(crate) static SURFACE: Slot<Surface> = Slot::new();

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

/// Rereads the routed subject's annotations when its fingerprint moved, and takes the reader to a
/// passage the tutor has just pointed at.
pub(crate) fn poll(s: &mut App) {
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
    let point = pointed(surface, &subject_dir, &records);
    surface.records = records;
    surface.subject = Some(subject_dir.clone());
    surface.read = Some((subject_dir, stamp));
    if let Some(point) = point {
        super::sources::open_annotation(s, &point);
    }
}

/// The passage the tutor pointed at since the records were last read: the newest of its records that
/// was not there. The first read of a subject finds what earlier sittings pointed at, which is not
/// news.
fn pointed(surface: &Surface, subject: &std::path::Path, records: &[Annotation]) -> Option<Annotation> {
    surface.subject.as_deref().filter(|seen| *seen == subject)?;
    records
        .iter()
        .rev()
        .find(|record| record.author == Author::Tutor && !surface.records.iter().any(|seen| seen.id == record.id))
        .cloned()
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

    fn strip(&self) -> Strip {
        self.kernel.slots.get(&SURFACE).strip
    }

    fn strip_mut(&mut self) -> &mut Strip {
        &mut self.kernel.slots.get_mut(&SURFACE).strip
    }

    fn go_to(&mut self, annotation: &Annotation) {
        super::sources::open_annotation(self, annotation);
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
