//! Annotations on a source: the floating **Highlight · Note · Ask Larry** bar over a selection, the
//! note field, the marks on the page, and the Notes list the viewer shows beside it.
//!
//! Built on what the official app already has (`docs/larry/DESIGN.md` §1): the bar is the timeline's
//! quote-comment popover (`features/annotations/src/quote/mod.rs`'s `bar_frame_shell` — the same 8 pt
//! fill, 2 pt padding, 24 pt buttons, raised shadow and instant motion), the note field is the
//! composer's comment field (`quote/comment.rs`: one `TextEdit`, `on_edit` straight into it), and the
//! Notes list is the outline's tree-row rhythm.
//!
//! # Shape
//!
//! * [`state::SelectionState`] — `Idle`, `Selected`, `Editing`, `Saving` — one `step`, and the writes
//!   come back as [`state::Effect`]s for the host to run.
//! * [`AnnotateHost`] — the object-safe boundary: the annotations the host last read, the machine, the
//!   field's text, and the three things only the shell can do: append a record, append a delete, and
//!   put a passage in the composer as a quote.
//! * [`overlays_for`] — what the viewer's `SourcesHost::overlays` answers: the records on a page as
//!   `host::Overlay` boxes, in the viewer's own kinds.
//! * [`bar`], [`editor`], [`notes`] — the three views.
//! * [`ink`] — the page as a canvas: the tool picker, the layer that takes the drag, and the two
//!   machines behind a stroke and a highlight drag ([`ink::ToolState`], [`ink::InkState`]).
//!
//! # What it never does
//!
//! It does not touch the filesystem: `larry_core`'s `Subject::append_annotation` and
//! `delete_annotation` are the host's, so the app owns the write and the browser build can compile
//! this whole module. It does not keep a second copy of the library either: a record is a
//! `larry_library::annotations::Annotation`, and the file is the record (`LIBRARY_FORMAT.md` §13.1).
//!
//! # A tutor point
//!
//! `learn_point` writes `{author: tutor, kind: highlight}` through the same file; it arrives as an
//! annotation like any other and is drawn as [`crate::host::OverlayKind::Comment`], so the learner
//! can tell their own marks from the tutor's at a glance.

pub mod ink;
pub mod overlay;
pub mod state;
pub mod view;

use larry_library::annotations::Annotation;
use rune::TextEdit;
use rune::machine::{Effects, Seq};

use crate::host::Overlay;

pub use ink::{
    ASK_PAD, ERASER, Ink, InkState, JOIN, NIB, AskRegion, ToolState, ink_color, ink_layer, tools_bar,
};
pub use overlay::{LETTER, fraction, kind_of, overlays_for, point_rects};
pub use state::{Effect, Event, Selection, SelectionState, step};
pub use view::{bar, editor, notes, notes_section};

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

    /// The ink layer's tool and state.
    fn ink(&self) -> &Ink;

    /// The same, for a transition.
    fn ink_mut(&mut self) -> &mut Ink;

    /// Every character on `source`'s `page`, in reading order, with its box as fractions of the
    /// page. The highlight drag maps a press to the nearest one and takes the range between the two
    /// ends; `None` (the default) means the page has no text layer, so a highlight drag does nothing
    /// and the ink tools still work. The render thread has this from `larry_kb::render::page_chars`.
    fn page_text(&self, source: &str, page: u32) -> Option<&[(char, [f32; 4])]> {
        let _ = (source, page);
        None
    }

    /// Ask Larry about a drawing: the host crops [`AskRegion::rect`] of the page with PDFium and
    /// attaches it to the composer's pending quote, so the tutor sees the picture and the
    /// `larry-src:` link it came from. The default does nothing, for a host with no renderer.
    fn ask_region(&mut self, region: AskRegion) {
        let _ = region;
    }

    /// Choose a tool (the toolbar's segmented control).
    fn set_tool(&mut self, tool: ToolState) {
        self.ink_mut().set_tool(tool);
    }

    /// Step the ink layer with one event and carry out what it asked for.
    fn post_ink(&mut self, source: &str, event: ink::Event)
    where
        Self: Sized,
    {
        for effect in self.ink_mut().step(event, source) {
            match effect {
                ink::Effect::Save(annotation) => self.persist(*annotation),
                ink::Effect::Delete(id) => self.remove(&id),
                ink::Effect::AskRegion(region) => self.ask_region(*region),
            }
        }
    }

    /// `source`'s page size in PDF points, so a stored box becomes a fraction of the page
    /// ([`overlays_for`]). The knowledge base knows it; [`LETTER`] is the fallback.
    fn page_points(&self, source: &str) -> [f32; 2] {
        let _ = source;
        LETTER
    }

    /// What the viewer's `SourcesHost::overlays` answers: everything marked on `source`'s `page`.
    fn overlays(&self, source: &str, page: u32) -> Vec<Overlay> {
        overlays_for(self.annotations(), source, page, self.page_points(source))
    }

    /// Step the machine with one event and carry out what it asked for: what every press handler in
    /// the views calls.
    fn post(&mut self, event: Event)
    where
        Self: Sized,
    {
        if matches!(event, Event::Ask)
            && let Some(id) = self.annotate().state.editing_id().map(str::to_owned)
            && let Some(annotation) = self
                .annotations()
                .iter()
                .find(|annotation| annotation.id == id && annotation.is_ink())
                .cloned()
            && let Some(region) = AskRegion::of(&annotation)
        {
            // A drawing is put to Larry as a picture of the page, not as text: the bar's Ask on an
            // ink annotation asks about the crop, and the field closes.
            self.annotate_mut().state = SelectionState::Idle;
            self.ask_region(region);
            return;
        }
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
