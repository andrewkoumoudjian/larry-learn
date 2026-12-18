//! The three views: the floating action bar over a selection, the note field, and the notes strip.
//!
//! All three borrow from a rune surface rather than drawing one (DESIGN.md §1): the bar is the
//! timeline's quote-comment popover, the field is the composer's comment card, the list is the file
//! panel's rows (`opencode_ui::panel_chrome::ROW_H`). One ink, and no accent (DESIGN.md §2).

use larry_library::annotations::{Annotation, Author};
use opencode_ui::panel_chrome::ROW_H;
use opencode_ui::palette::{Pal, kit};
use opencode_ui::scroller::{Bar, scroller};
use opencode_ui::style::{composer_fill, UI, UI_SMALL};
use opencode_ui::widgets;
use rune::{Anim, El, Transition, Tx, row, rule, text};
use rune_kit::{ButtonVariant, TextInput};

use crate::annotate::{AnnotateHost, Event, SelectionState};

const INSTANT: Anim = Anim::INSTANT;

/// The note field's width: a text field and a footer of buttons, not a dialog.
const EDITOR_W: f32 = 320.0;
/// Tall enough for the field's three lines and its footer, for keeping it inside the pane.
const EDITOR_H: f32 = 104.0;

/// The bar's own size, for keeping it inside the pane: the two labels at `UI` with `action`'s 9 pt
/// sides, the 2 pt gaps between them, and the frame's 2 pt padding, 24 pt tall plus that padding.
fn bar_size() -> [f32; 2] {
    const LABELS: [&str; 2] = ["Note", "Ask Larry"];
    let mut wide = 4.0;
    for label in LABELS {
        wide += rune::text::measure(label, &[], UI, None).0 + 18.0;
    }
    [wide + 2.0 * (LABELS.len() - 1) as f32, 28.0]
}

/// Where a floating box goes, kept inside the pane: a passage selected at its right edge must not put
/// its actions off it.
fn fitted(at: [f32; 2], size: [f32; 2], room: [f32; 2]) -> [f32; 2] {
    [
        at[0].clamp(0.0, (room[0] - size[0]).max(0.0)),
        at[1].clamp(0.0, (room[1] - size[1]).max(0.0)),
    ]
}

/// The **Note · Ask Larry** bar over the settled selection, where the selection put it.
///
/// The frame is the official quote toolbar's (`features/annotations/src/quote/mod.rs`'s
/// `bar_frame_shell`): the composer's fill, a 0.5 pt ring, the raised shadow, 8 pt corners, and it
/// comes and goes at once. Pressing it leaves the selection, and the reader's caret, where they are
/// (`.keeps_text_selection`).
///
/// `room` is the pane it floats in, and is kept inside.
pub fn bar<H: AnnotateHost + 'static>(host: &H, p: &Pal, room: [f32; 2]) -> Option<El> {
    let state = host.annotate().state.clone();
    let SelectionState::Selected { selection } = &state else {
        return None;
    };
    let [x, y] = fitted(selection.at, bar_size(), room);
    let actions = row()
        .key("annotate-actions")
        .gap(2.0)
        .center_y()
        .child(action::<H>(p, "annotate-note", "Note", |s, _| s.post(Event::Note)))
        .child(action::<H>(p, "annotate-ask", "Ask Larry", |s, _| s.post(Event::Ask)));
    Some(
        row()
            .key("annotate-bar")
            .role("toolbar")
            .label_static("Annotation actions")
            .padding(2.0)
            .center_y()
            .radius(8.0)
            .fill(composer_fill(p))
            // --v2-elevation-raised.
            .box_shadow(Pal::ring_out(p.ring))
            .shadow(2.0, 4.0, p.shadow_far)
            .shadow(1.0, 2.0, p.shadow)
            // It comes, goes and moves at once.
            .transition(Transition::none())
            .motion(rune::Spring::NONE)
            .opacity_motion(INSTANT)
            // Pressing it leaves the selection, and the reader's caret, where they are.
            .keeps_text_selection()
            .child(actions)
            .absolute(x, y)
            .unmirrored()
            .paint_contained_self(),
    )
}

/// One bar button: 24 pt tall, 4 pt corners, the ghost fill only under the pointer, as the timeline's
/// quote button is.
fn action<H: AnnotateHost + 'static>(
    p: &Pal,
    key: &'static str,
    label: &'static str,
    on: impl Fn(&mut H, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label_static(label)
        .h(24.0)
        .px(9.0)
        .center_y()
        .radius(4.0)
        .hover(p.hover)
        .press(p.pressed)
        .on_press_tx(move |s: &mut H, tx: &mut Tx| {
            tx.instant();
            on(s, tx);
        })
        .child(text(label).font(UI).color(p.text))
}

/// The note field on the passage: the record's words, Save, and — for one that already exists —
/// Delete. Placed where the bar was, so the press that opened it did not move anything; kept inside
/// the pane `room` it floats in.
pub fn editor<H: AnnotateHost + 'static>(host: &H, p: &Pal, room: [f32; 2]) -> Option<El> {
    let annotate = host.annotate();
    let SelectionState::Editing { selection, id, kind, .. } = &annotate.state else {
        return None;
    };
    let [x, y] = fitted(selection.at, [EDITOR_W, EDITOR_H], room);
    let existing = id.is_some();
    let k = kit(p);
    let input = TextInput::new(annotate.draft())
        .width(None)
        .placeholder("What do you notice here?")
        .label("Note")
        .on_edit(|s: &mut H| s.note_edit_mut())
        .on_submit(|s: &mut H, _: &mut Tx| {
            let note = s.note_edit().text.trim().to_owned();
            s.post(Event::Commit { note });
        })
        .build(k)
        .key("annotate-note-field");
    let save = widgets::button("Save", ButtonVariant::Contrast)
        .on_press_tx(|s: &mut H, _: &mut Tx| {
            let note = s.note_edit().text.trim().to_owned();
            s.post(Event::Commit { note });
        })
        .build(k)
        .key("annotate-note-save");
    let cancel = widgets::button("Cancel", ButtonVariant::Ghost)
        .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::Escape))
        .build(k)
        .key("annotate-note-cancel");
    let mut foot = row().key("annotate-note-actions").w_full().gap(6.0).pt(6.0).center_y();
    if existing {
        let delete = widgets::button("Delete", ButtonVariant::Ghost)
            .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::Delete))
            .build(k)
            .key("annotate-note-delete");
        foot = foot.child(delete);
    }
    let foot = foot.child(rune::spacer()).child(cancel).child(save);
    let what = match kind {
        larry_library::AnnotationKind::Highlight => "Highlighted",
        larry_library::AnnotationKind::Note | larry_library::AnnotationKind::Question => "Note",
        larry_library::AnnotationKind::Ink => "Drawing",
    };
    Some(
        rune::col()
            .key("annotate-editor")
            .role("group")
            .label_static("Note on the passage")
            .w(EDITOR_W)
            .padding(8.0)
            .gap(4.0)
            .radius(8.0)
            .fill(composer_fill(p))
            .box_shadow(Pal::ring_out(p.ring))
            .shadow(2.0, 4.0, p.shadow_far)
            .shadow(1.0, 2.0, p.shadow)
            .child(text(what).font(UI_SMALL).color(p.faint))
            .child(input)
            .child(foot)
            .absolute(x, y)
            .unmirrored()
            .paint_contained_self(),
    )
}

/// The notes strip under the reader: a line that says how many records the book has, and the records
/// over it while it is open. Open or closed, no more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strip {
    /// The line alone.
    #[default]
    Closed,
    /// The records over it.
    Open,
}

impl Strip {
    fn flip(&mut self) {
        *self = match self {
            Strip::Closed => Strip::Open,
            Strip::Open => Strip::Closed,
        };
    }
}

/// The line's height.
const STRIP_H: f32 = 30.0;
/// The records' most: five and a half rows, so it shows there are more.
const LIST_H: f32 = ROW_H * 1.5 * 5.5;

/// What is marked in `source`, newest first, under the reader: each row takes the reader to its place
/// and opens the record, to rewrite or delete.
///
/// `None` when nothing is, so a book nobody annotated shows no empty section (DESIGN.md §6).
pub fn notes_strip<H: AnnotateHost + 'static>(host: &H, p: &Pal, source: &str) -> Option<El> {
    let mut items: Vec<&Annotation> = host
        .annotations()
        .iter()
        .filter(|annotation| same_source(&annotation.source, source) && annotation.page.is_some())
        .collect();
    if items.is_empty() {
        return None;
    }
    items.sort_by(|a, b| b.created.cmp(&a.created));
    let open = host.strip() == Strip::Open;
    let count = if items.len() == 1 { "1 note".to_owned() } else { format!("{} notes", items.len()) };
    let line = row()
        .key("annotate-strip-line")
        .w_full()
        .h(STRIP_H)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .role("button")
        .label(count.clone())
        .expanded(open)
        .hover(p.hover)
        .hover_motion(INSTANT, INSTANT)
        .on_press_tx(|s: &mut H, tx: &mut Tx| {
            tx.instant();
            s.strip_mut().flip();
        })
        .child(text(count).font(UI_SMALL).color(p.muted))
        .child(rune::spacer())
        .child(text(if open { "Hide" } else { "Show" }).font(UI_SMALL).color(p.faint));
    let mut strip = rune::col().key("annotate-strip").w_full().shrink_by(0.0).fill(p.bg_base).child(rule(0.5, p.border_muted));
    if open {
        let tall = (items.len() as f32 * ROW_H * 1.5 + 8.0).min(LIST_H);
        let mut rows = rune::col().key("annotate-notes-rows").w_full().py(4.0);
        for annotation in items {
            let owned = annotation.clone();
            rows = rows.child(note_row::<H>(p, annotation, move |s: &mut H, _: &mut Tx| {
                s.go_to(&owned);
                s.post(Event::Open(Box::new(owned.clone())));
            }));
        }
        let viewport = rune::col().key("annotate-notes-viewport").w_full().h(tall).min_h(0.0);
        strip = strip.child(scroller("annotate-notes-scroll").bar(Bar::Native).build::<H>(p, viewport, rows)).child(rule(0.5, p.border_muted));
    }
    Some(strip.child(line))
}

/// One row: a 2 pt mark (strong for the tutor's point, the border for the reader's own), the quote,
/// and the locator under it.
fn note_row<H: AnnotateHost + 'static>(
    p: &Pal,
    annotation: &Annotation,
    press: impl Fn(&mut H, &mut Tx) + 'static,
) -> El {
    // The words first: the reader's own note, else the passage, else what a drawing is. The line
    // under it says what kind of mark it is and where, without the source the column is already in.
    let words = annotation.note.as_deref().filter(|note| !note.trim().is_empty()).unwrap_or(&annotation.quote);
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let clip: String = if words.is_empty() && annotation.is_ink() {
        "Drawing".to_owned()
    } else {
        words.chars().take(120).collect()
    };
    let locator = mark_locator(annotation, &clip);
    let mark = match annotation.author {
        Author::Tutor => p.text,
        Author::Learner => p.border,
    };
    row()
        .key(format!("annotate-note-{}", annotation.id))
        .w_full()
        .h(ROW_H * 1.5)
        .px(10.0)
        .gap(8.0)
        .center_y()
        // A file tree row's corner, so a note reads as one.
        .radius(6.0)
        .hover(p.hover)
        .hover_motion(INSTANT, INSTANT)
        .role("button")
        .label(annotation.quote.clone())
        .on_press_tx(move |s: &mut H, tx: &mut Tx| {
            tx.instant();
            press(s, tx);
        })
        .child(
            rune::el()
                .key("annotate-note-mark")
                .w(2.0)
                .h(14.0)
                // Half its width: the 2 pt mark is a rounded rule, as the code views' note mark is.
                .radius(1.0)
                .fill(mark),
        )
        .child(
            rune::col()
                .key("annotate-note-text")
                .grow(1.0)
                .min_w(0.0)
                .child(text(clip).font(UI_SMALL).color(p.muted).truncate())
                .child(text(locator).font(UI_SMALL).color(p.faint).truncate()),
        )
}

/// `Highlight · p. 3 · §2.2 Linear independence`, and `· Larry` on a passage the tutor pointed at.
///
/// The kind is left out when the row's first line already is it (a drawing has no words).
fn mark_locator(annotation: &Annotation, first_line: &str) -> String {
    let kind = match annotation.kind {
        larry_library::annotations::AnnotationKind::Highlight => "Highlight",
        larry_library::annotations::AnnotationKind::Note => "Note",
        larry_library::annotations::AnnotationKind::Question => "Question",
        larry_library::annotations::AnnotationKind::Ink => "Drawing",
    };
    let mut parts: Vec<String> = Vec::new();
    if first_line != kind {
        parts.push(kind.to_owned());
    }
    if let Some(page) = annotation.page {
        parts.push(format!("p. {page}"));
    }
    if let Some(heading) = annotation.heading.as_deref() {
        parts.push(format!("§{heading}"));
    }
    if annotation.author == Author::Tutor {
        parts.push("Larry".to_owned());
    }
    parts.join(" · ")
}

/// Whether two source ids name the same file, with or without a leading `sources/`.
pub fn same_source(stored: &str, wanted: &str) -> bool {
    fn key(source: &str) -> &str {
        let source = source.trim().trim_start_matches('/');
        source.strip_prefix("sources/").unwrap_or(source)
    }
    key(stored) == key(wanted)
}
