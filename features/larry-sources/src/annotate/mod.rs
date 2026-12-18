//! Annotations on a source: the floating **Note · Ask Larry** bar over a passage the learner
//! selected in the reader, the note field, and the list of what is marked in the book on screen.
//!
//! Built on what the official app already has (`docs/larry/DESIGN.md` §1): the bar is the timeline's
//! quote-comment popover (`features/annotations/src/quote/mod.rs`'s `bar_frame_shell` — the same 8 pt
//! fill, 2 pt padding, 24 pt buttons, raised shadow and instant motion), the note field is the
//! composer's comment field (`quote/comment.rs`: one `TextEdit`, `on_edit` straight into it), and the
//! notes list keeps a file tree row's rhythm.
//!
//! # Shape
//!
//! * [`state::SelectionState`] — `Idle`, `Selected`, `Editing`, `Saving` — one `step`, and the writes
//!   come back as [`state::Effect`]s for the host to run.
//! * [`AnnotateHost`] — the object-safe boundary: the annotations the host last read, the machine, the
//!   field's text, and what only the shell can do: append a record, append a delete, put a passage
//!   in the composer as a quote, take the reader to a record's place.
//! * [`bar`], [`editor`], [`notes_strip`] — the three views.
//!
//! # What it never does
//!
//! It does not touch the filesystem: `larry_core`'s `Subject::append_annotation` and
//! `delete_annotation` are the host's, so the app owns the write and the browser build can compile
//! this whole module. It does not keep a second copy of the library either: a record is a
//! `larry_library::annotations::Annotation`, and the file is the record (`LIBRARY_FORMAT.md` §13.1).
//!
//! Nor does it mark the page. Highlighting, drawing and typing on a page are the reader's own tools,
//! which write them into the PDF; these records are the subject's, and the tutor reads them.

pub mod state;
pub mod view;

use larry_library::annotations::Annotation;
use rune::TextEdit;
use rune::machine::{Effects, Seq};

pub use state::{Effect, Event, Selection, SelectionState, step};
pub use view::{Strip, bar, editor, notes_strip, same_source};

/// A passage put to Larry: what the composer's pending quote card carries.
///
/// The card is the official quote flow's (`features/annotations::quote::Quotes::push`): `quote` is
/// the text the model reads, and `link` travels with it, so the tutor can open the passage it is
/// being asked about (`larry-src:`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AskQuote {
    /// The selected text.
    pub quote: String,
    /// The place, as a `larry-src:` link.
    pub link: String,
    /// `p. 278` / `§Grading`: the card's label under the quote.
    pub label: String,
    /// The source id, for a card's subtitle.
    pub source: String,
}

impl AskQuote {
    /// What the learner's prompt says about the passage, before they add words of their own.
    pub fn prompt_text(&self) -> String {
        let mut out = String::new();
        for line in self.quote.lines() {
            out.push_str("> ");
            out.push_str(line);
            out.push('\n');
        }
        match self.label.is_empty() {
            true => out.trim_end().to_owned(),
            false => format!("{}\n\n({} {})", out.trim_end(), self.label, self.link),
        }
    }
}

/// The surface's storage: the machine, the note field's text, and the attempt counter.
#[derive(Default)]
pub struct Annotate {
    /// Where the surface is.
    pub state: SelectionState,
    /// The note field's text. On the host, as `features/larry-library`'s dialog title is, because
    /// `TextInput::on_edit` hands out `&mut` and the machine stays plain data.
    pub draft: TextEdit,
    seq: Seq,
}

impl Annotate {
    /// Step the machine; the effects come back for the host to carry out.
    pub fn step(&mut self, event: Event) -> Effects<Effect> {
        state::step(&mut self.seq, &mut self.state, event)
    }

    /// The note field's text.
    pub fn draft(&self) -> &TextEdit {
        &self.draft
    }

    /// The same, for `TextInput::on_edit`.
    pub fn draft_mut(&mut self) -> &mut TextEdit {
        &mut self.draft
    }

    /// The passage the surface is about.
    pub fn selection(&self) -> Option<&Selection> {
        self.state.selection()
    }

    /// Fill the field, focused, ready to type.
    fn seed(&mut self, note: Option<&str>) {
        self.draft = TextEdit::new(note.unwrap_or_default());
        self.draft.focused = true;
    }
}

/// What the annotation surface reads, and what only the shell can do.
///
/// `apps/desktop` implements it on `&mut App` with its state in an `opencode_kernel::Slot`: the
/// annotations are `larry_core`'s (`Subject::annotations`), and [`Self::persist`] and [`Self::remove`]
/// are `Subject::append_annotation` and `Subject::delete_annotation`, which append one line each
/// (§13.1, §19).
pub trait AnnotateHost {
    /// Every annotation the subject has, as last read from `sources/annotations.jsonl`.
    fn annotations(&self) -> &[Annotation];

    /// The machine.
    fn annotate(&self) -> &Annotate;

    /// The same, for a transition.
    fn annotate_mut(&mut self) -> &mut Annotate;

    /// Append one record through `larry_core`, then `post(Event::Saved { attempt, ok })` with the
    /// attempt the effect carried. The host reports the failure its own way — a toast, the status
    /// line — and the field reopens on the draft, because a step never clears it.
    fn persist(&mut self, annotation: Annotation);

    /// Append the delete of `id` through `larry_core`, then `post(Event::Saved { attempt, ok })`.
    fn remove(&mut self, id: &str);

    /// Put the passage in the composer as a pending quote card, so the learner's next prompt is
    /// about it: `Quotes::push` with a `Quote { text, source }` whose `subject` is
    /// [`AskQuote::link`].
    fn ask_quote(&mut self, ask: AskQuote);

    /// The note field's text, for `TextInput::new`.
    fn note_edit(&self) -> &TextEdit {
        self.annotate().draft()
    }

    /// The same, for `TextInput::on_edit`.
    fn note_edit_mut(&mut self) -> &mut TextEdit {
        self.annotate_mut().draft_mut()
    }

    /// Take the reader to the place `annotation` marks.
    fn go_to(&mut self, annotation: &Annotation);

    /// Whether the notes list is open.
    fn strip(&self) -> Strip;

    /// The same, for a press.
    fn strip_mut(&mut self) -> &mut Strip;

    /// Step the machine with one event and carry out what it asked for: what every press handler in
    /// the views calls.
    fn post(&mut self, event: Event)
    where
        Self: Sized,
    {
        match &event {
            Event::Note => self.annotate_mut().seed(None),
            Event::Open(annotation) => {
                let note = annotation.note.clone();
                self.annotate_mut().seed(note.as_deref());
            }
            _ => {}
        }
        for effect in self.annotate_mut().step(event) {
            match effect {
                Effect::Save(annotation) => self.persist(*annotation),
                Effect::Delete(id) => self.remove(&id),
                Effect::Ask(ask) => self.ask_quote(ask),
            }
        }
    }
}
