//! The annotation machine: what the reader selected, the note they are writing, and the write in
//! flight.
//!
//! One `enum State`, one transition function ([`step`]), and the writes come back as [`Effect`]s for
//! the host to carry out (`AGENTS.md`, "Explicit state machines"). A record is a
//! `larry_library::annotations::Annotation` — the file is the record (§13.1) — so nothing here keeps
//! a copy of the library.
//!
//! ```text
//! Idle ──Select──► Selected ──Highlight──► Saving ──Saved ok──► Idle
//!                     │  ▲                   ▲
//!                     │  └──Escape───────────┘ (a failed write returns to the field)
//!                     ├──Note / Open──► Editing ──Commit──► Saving
//!                     │                   └──Delete──► Saving
//!                     └──Ask──► Effect::Ask, Idle   (the passage becomes the prompt's quote)
//! ```

use larry_library::annotations::{Annotation, AnnotationKind, Author};
use larry_library::source_link::SourceTarget;
use rune::machine::{Attempt, Effects, Seq};

/// A passage the reader selected in the source viewer, with everything a record needs about it.
///
/// `rects` are **PDF points** (`[x0, y0, x1, y1]`, top-left origin), as the record stores them; the
/// viewer's own boxes are fractions of the page, so the host converts with
/// [`point_rects`](super::overlay::point_rects) before building one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    /// The source id, or its path under `sources/`.
    pub source: String,
    /// The 1-based PDF page, for a PDF source.
    pub page: Option<u32>,
    /// The heading, for a Markdown source.
    pub heading: Option<String>,
    /// The 1-based, inclusive line range, for a Markdown source.
    pub lines: Option<[u32; 2]>,
    /// The marked boxes, in PDF points.
    pub rects: Vec<[f32; 4]>,
    /// The selected text.
    pub quote: String,
    /// Up to 32 characters before it, to re-anchor the quote.
    pub prefix: Option<String>,
    /// Up to 32 characters after it.
    pub suffix: Option<String>,
    /// Where the action bar floats: the selection's top-left corner in the pane's points.
    pub at: [f32; 2],
}

impl Selection {
    /// A selection of `quote` in `source`, with no page yet.
    pub fn new(source: impl Into<String>, quote: impl Into<String>) -> Self {
        Self { source: source.into(), quote: quote.into(), ..Self::default() }
    }

    /// A selection on `page`, covering `rects` in PDF points.
    pub fn on_page(mut self, page: u32, rects: impl IntoIterator<Item = [f32; 4]>) -> Self {
        self.page = Some(page.max(1));
        self.rects = rects.into_iter().collect();
        self
    }

    /// A selection in a Markdown source, under `heading` on `lines`.
    pub fn on_lines(mut self, heading: impl Into<String>, lines: [u32; 2]) -> Self {
        self.heading = Some(heading.into());
        self.lines = Some([lines[0].min(lines[1]).max(1), lines[0].max(lines[1])]);
        self
    }

    /// The words around the quote.
    pub fn with_context(mut self, prefix: impl Into<String>, suffix: impl Into<String>) -> Self {
        self.prefix = Some(prefix.into()).filter(|text| !text.is_empty());
        self.suffix = Some(suffix.into()).filter(|text| !text.is_empty());
        self
    }

    /// The corner the action bar floats at.
    pub fn at(mut self, at: [f32; 2]) -> Self {
        self.at = [at[0], at[1].max(0.0)];
        self
    }

    /// The place, as the `larry-src:` link the tutor cites and the viewer opens.
    pub fn link(&self) -> SourceTarget {
        let mut target = SourceTarget::source(self.source.clone());
        target.page = self.page;
        if let Some(heading) = &self.heading {
            target.section = Some(heading.clone());
        }
        target
    }

    /// `Book p. 278` / `notes.md §Grading`: what a card's subtitle says.
    pub fn label(&self) -> String {
        match (self.heading.as_deref(), self.page) {
            (Some(heading), _) => format!("§{heading}"),
            (None, Some(page)) => format!("p. {page}"),
            (None, None) => String::new(),
        }
    }

    /// The selection an annotation sits at, for reopening it in the field.
    pub fn from_annotation(annotation: &Annotation) -> Self {
        Self {
            source: annotation.source.clone(),
            page: annotation.page,
            heading: annotation.heading.clone(),
            lines: annotation.lines,
            rects: annotation.rects.clone(),
            quote: annotation.quote.clone(),
            prefix: annotation.prefix.clone(),
            suffix: annotation.suffix.clone(),
            at: anchor(annotation),
        }
    }

    /// The record this selection makes, with `kind` and `note`.
    pub fn annotation(&self, kind: AnnotationKind, note: Option<&str>) -> Annotation {
        let mut annotation = Annotation::new(kind, Author::Learner, self.source.clone(), &self.link())
            .with_quote(&self.quote)
            .with_context(self.prefix.as_deref().unwrap_or_default(), self.suffix.as_deref().unwrap_or_default());
        annotation = match (self.heading.as_deref(), self.lines) {
            (Some(heading), Some(lines)) => annotation.with_lines(heading, lines),
            _ => annotation.with_rects(self.rects.iter().copied()),
        };
        match note {
            Some(note) => annotation.with_note(note),
            None => annotation,
        }
    }
}

/// Where an existing annotation's mark is, as the corner the bar and the field float at.
///
/// A record stores boxes in PDF points and strokes in page fractions, neither of which is the pane's
/// points, so the bar opens at the mark's own top-left and the view keeps it inside the pane
/// (`super::view`). A Markdown record has neither: it opens at the pane's corner.
fn anchor(annotation: &Annotation) -> [f32; 2] {
    if let Some(bounds) = annotation.ink_bounds(0.0) {
        return [bounds[0], bounds[1]];
    }
    match annotation.rects.first() {
        Some(rect) => [rect[0].min(rect[2]), rect[1].min(rect[3])],
        None => [0.0, 0.0],
    }
}

/// The annotation surface's state.
///
/// `Editable` is not a flag: `id` is `None` for a new note and `Some` for one that already exists,
/// which is exactly what decides whether the field offers Delete and whether Enter edits or creates.
#[derive(Clone, Debug, Default)]
pub enum SelectionState {
    /// Nothing selected, nothing open: the bar and the field are both away.
    #[default]
    Idle,
    /// A settled selection: the action bar floats over it.
    Selected {
        /// The passage.
        selection: Selection,
    },
    /// The note field is open on the passage, with the record's kind and the id it edits.
    Editing {
        /// The passage.
        selection: Selection,
        /// `note` for a note, `highlight` when a tutor point is being annotated by the reader.
        kind: AnnotationKind,
        /// `Some` when an existing record is open.
        id: Option<String>,
        /// The record as it was when the field opened, for one that already exists: a rewrite
        /// keeps what a rewrite cannot change ([`keep`]).
        origin: Option<Box<Annotation>>,
    },
    /// A write is in flight; the field shows it and takes no keys until [`Event::Saved`] lands.
    Saving {
        /// The passage.
        selection: Selection,
        /// The record's kind.
        kind: AnnotationKind,
        /// The id, when an existing record is being rewritten.
        id: Option<String>,
        /// The record being rewritten, as it was: what a failed write reopens the field on.
        origin: Option<Box<Annotation>>,
        /// Which write this is: a `Saved` for another attempt is ignored.
        attempt: Attempt,
    },
}

impl SelectionState {
    /// The passage it is about, when it is about one.
    pub fn selection(&self) -> Option<&Selection> {
        match self {
            SelectionState::Idle => None,
            SelectionState::Selected { selection }
            | SelectionState::Editing { selection, .. }
            | SelectionState::Saving { selection, .. } => Some(selection),
        }
    }

    /// Whether the action bar shows.
    pub fn offered(&self) -> bool {
        matches!(self, SelectionState::Selected { .. })
    }

    /// Whether the note field shows.
    pub fn editing(&self) -> bool {
        matches!(self, SelectionState::Editing { .. })
    }

    /// The record the field edits, when one is open.
    pub fn editing_id(&self) -> Option<&str> {
        match self {
            SelectionState::Editing { id, .. } | SelectionState::Saving { id, .. } => id.as_deref(),
            _ => None,
        }
    }

    /// A write is in flight.
    pub fn saving(&self) -> bool {
        matches!(self, SelectionState::Saving { .. })
    }
}

/// What happened, as the viewer or a press reports it.
pub enum Event {
    /// The reader let go of a selection, or a quote arrived from a citation.
    Select(Selection),
    /// They cleared the selection, or pressed somewhere else.
    Clear,
    /// They clicked a mark on the page or a row in the Notes list.
    Open(Box<Annotation>),
    /// **Highlight**: save the passage marked, with no words of their own.
    Highlight,
    /// **Note**: open the field on the passage.
    Note,
    /// **Ask Larry**: put the passage in the composer as a quote, so the next prompt is about it.
    Ask,
    /// The field's Save.
    Commit { note: String },
    /// The field's Delete, for the record it edits.
    Delete,
    /// Escape, or the field's Cancel.
    Escape,
    /// The host's write landed (`ok`) or did not, for the attempt it was started with.
    Saved { attempt: Attempt, ok: bool },
}

/// What the host must do after a step: I/O, never state.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Append this record through `larry_core` (`Subject::append_annotation`).
    Save(Box<Annotation>),
    /// Append the delete of this id.
    Delete(String),
    /// Put the quote in the composer, as a pending quote card.
    Ask(super::AskQuote),
}

/// The transition function. Nothing is performed here: the effects come back for the host.
pub fn step(seq: &mut Seq, state: &mut SelectionState, event: Event) -> Effects<Effect> {
    match event {
        Event::Select(selection) => {
            *state = SelectionState::Selected { selection };
            Effects::none()
        }
        Event::Clear => {
            *state = SelectionState::Idle;
            Effects::none()
        }
        Event::Open(annotation) => {
            *state = SelectionState::Editing {
                selection: Selection::from_annotation(&annotation),
                kind: annotation.kind,
                id: Some(annotation.id.clone()),
                origin: Some(annotation),
            };
            Effects::none()
        }
        Event::Highlight => {
            let Some(selection) = selected(state) else { return Effects::none() };
            let annotation = selection.annotation(AnnotationKind::Highlight, None);
            start(state, seq, selection, AnnotationKind::Highlight, None, None, annotation)
        }
        Event::Note => {
            if let SelectionState::Selected { selection } = state {
                *state = SelectionState::Editing {
                    selection: selection.clone(),
                    kind: AnnotationKind::Note,
                    id: None,
                    origin: None,
                };
            }
            Effects::none()
        }
        Event::Ask => match state {
            SelectionState::Selected { selection } => {
                let ask = super::AskQuote {
                    quote: selection.quote.clone(),
                    link: selection.link().to_link(),
                    label: selection.label(),
                    source: selection.source.clone(),
                };
                *state = SelectionState::Idle;
                Effects::one(Effect::Ask(ask))
            }
            _ => Effects::none(),
        },
        Event::Commit { note } => {
            let Some(Open { selection, kind, id, origin }) = editing(state) else { return Effects::none() };
            let note = note.trim().to_owned();
            // A note with nothing in it is a highlight: the field's Save on a blank draft marks the
            // passage rather than storing an empty note.
            let (kind, note) = match (&id, note.is_empty()) {
                (None, true) => (AnnotationKind::Highlight, None),
                (_, true) => (kind, None),
                (_, false) => (kind, Some(note)),
            };
            let annotation = match &id {
                Some(id) => keep(selection.annotation(kind, note.as_deref()).with_id(id.clone()), origin.as_deref()),
                None => selection.annotation(kind, note.as_deref()),
            };
            start(state, seq, selection, kind, id, origin, annotation)
        }
        Event::Delete => {
            let Some(Open { selection, kind, id: Some(id), origin }) = editing(state) else { return Effects::none() };
            let attempt = seq.next();
            *state = SelectionState::Saving { selection, kind, id: Some(id.clone()), origin, attempt };
            Effects::one(Effect::Delete(id))
        }
        Event::Escape => {
            // A new note goes back to the selection it was made on (the bar returns); an existing
            // record simply closes, and so does a bar nobody used.
            let back = editing(state).and_then(|open| match open.id {
                None => Some(open.selection),
                Some(_) => None,
            });
            *state = match back {
                Some(selection) => SelectionState::Selected { selection },
                None => SelectionState::Idle,
            };
            Effects::none()
        }
        Event::Saved { attempt, ok } => match state {
            SelectionState::Saving { selection, kind, id, origin, attempt: flying } if *flying == attempt => {
                let (selection, kind, id, origin) = (selection.clone(), *kind, id.clone(), origin.clone());
                *state = if ok {
                    SelectionState::Idle
                } else {
                    // The write did not land: the field reopens on what they wrote (the draft the
                    // host keeps is never cleared by a step), so nothing is lost.
                    SelectionState::Editing { selection, kind, id, origin }
                };
                Effects::none()
            }
            _ => Effects::none(),
        },
    }
}

/// The passage a `Selected` state carries, copied out so the state can be written to.
fn selected(state: &SelectionState) -> Option<Selection> {
    match state {
        SelectionState::Selected { selection } => Some(selection.clone()),
        _ => None,
    }
}

/// What an `Editing` state carries, copied out so the state can be written to: the passage, the
/// record's kind, the id it rewrites, and the record itself as the field found it.
struct Open {
    selection: Selection,
    kind: AnnotationKind,
    id: Option<String>,
    origin: Option<Box<Annotation>>,
}

fn editing(state: &SelectionState) -> Option<Open> {
    match state {
        SelectionState::Editing { selection, kind, id, origin } => Some(Open {
            selection: selection.clone(),
            kind: *kind,
            id: id.clone(),
            origin: origin.clone(),
        }),
        _ => None,
    }
}

/// A rewrite keeps what a rewrite cannot change: the stroke geometry of a drawing, whose word the
/// mark is, the sitting and subskill it evidences, and when it was made. Only the kind, the words
/// and the place are the field's to write (`LIBRARY_FORMAT.md` §13.1: an edit appends a newer record
/// with the same id, and the newer record is the whole record).
fn keep(mut rewrite: Annotation, origin: Option<&Annotation>) -> Annotation {
    if let Some(origin) = origin {
        rewrite.strokes = origin.strokes.clone();
        rewrite.author = origin.author;
        rewrite.session = origin.session.clone();
        rewrite.subskill = origin.subskill.clone();
        rewrite.created = origin.created.clone();
    }
    rewrite
}

/// The `Saving` arm of a write: the record goes out, the attempt is what a `Saved` must match.
fn start(
    state: &mut SelectionState,
    seq: &mut Seq,
    selection: Selection,
    kind: AnnotationKind,
    id: Option<String>,
    origin: Option<Box<Annotation>>,
    annotation: Annotation,
) -> Effects<Effect> {
    let attempt = seq.next();
    *state = SelectionState::Saving { selection, kind, id, origin, attempt };
    Effects::one(Effect::Save(Box::new(annotation)))
}
