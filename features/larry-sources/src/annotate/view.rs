//! The three views: the floating action bar over a selection, the note field, and the Notes list.
//!
//! All three borrow from a rune surface rather than drawing one (DESIGN.md §1): the bar is the
//! timeline's quote-comment popover, the field is the composer's comment card, the list is the
//! outline's rows (`opencode_ui::panel_chrome::ROW_H`) after the file panel's. One ink, one accent,
//! and the accent is never here — a mark in the source viewer already carries it (DESIGN.md §2).

use larry_library::annotations::{Annotation, Author};
use opencode_ui::panel_chrome::ROW_H;
use opencode_ui::palette::{Pal, kit};
use opencode_ui::style::{composer_fill, UI, UI_SMALL};
use opencode_ui::widgets;
use rune::{Anim, El, Transition, Tx, row, text};
use rune_kit::{ButtonVariant, TextInput};

use crate::annotate::{AnnotateHost, Event, SelectionState};
use crate::host::{SourcesHost, dispatch};
use crate::state::ViewerEvent;

const INSTANT: Anim = Anim::INSTANT;

/// The note field's width: a text field and a footer of buttons, not a dialog.
const EDITOR_W: f32 = 320.0;
/// Tall enough for the field's three lines and its footer, for keeping it inside the page.
const EDITOR_H: f32 = 104.0;

/// The bar's own size, for keeping it inside the page: the three labels at `UI` with `action`'s 9 pt
/// sides, the 2 pt gaps between them, and the frame's 2 pt padding, 24 pt tall plus that padding.
fn bar_size() -> [f32; 2] {
    const LABELS: [&str; 3] = ["Highlight", "Note", "Ask Larry"];
    let mut wide = 4.0;
    for label in LABELS {
        wide += rune::text::measure(label, &[], UI, None).0 + 18.0;
    }
    [wide + 2.0 * (LABELS.len() - 1) as f32, 28.0]
}

/// Where a floating box goes, kept inside the page it is about: a passage selected at the page's right
/// edge must not put its actions off the pane.
fn fitted(at: [f32; 2], size: [f32; 2], room: [f32; 2]) -> [f32; 2] {
    [
        at[0].clamp(0.0, (room[0] - size[0]).max(0.0)),
        at[1].clamp(0.0, (room[1] - size[1]).max(0.0)),
    ]
}

/// The **Highlight · Note · Ask Larry** bar over the settled selection, where the selection put it.
///
/// The frame is the official quote toolbar's (`features/annotations/src/quote/mod.rs`'s
/// `bar_frame_shell`): the composer's fill, a 0.5 pt ring, the raised shadow, 8 pt corners, and it
/// comes and goes at once. Pressing it leaves the selection, and the reader's caret, where they are
/// (`.keeps_text_selection`).
///
/// `room` is the page box it floats in: the bar is kept inside it, so a passage selected at the page's
/// right edge does not put its actions off the pane.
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
        .child(action::<H>(p, "annotate-highlight", "Highlight", |s, _| s.post(Event::Highlight)))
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
/// the page box `room` it floats in, so it never clips off the pane.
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

/// The Notes list: every annotation on `source`, newest first, each row opening the record in the
/// field so it can be edited or deleted.
///
/// A tutor's point carries the strong ink and the learner's own marks the weak one, so who wrote a
/// row is legible without a colour (DESIGN.md §3). The row's label is the quote; the locator sits
/// under it in the small weak ink.
pub fn notes<H: AnnotateHost + 'static>(host: &H, p: &Pal, source: &str) -> El {
    let mut items: Vec<&Annotation> = host
        .annotations()
        .iter()
        .filter(|annotation| same_source(&annotation.source, source))
        .collect();
    items.sort_by(|a, b| b.created.cmp(&a.created));
    let mut column = row()
        .key("annotate-notes")
        .w_full()
        .h(24.0)
        .px(10.0)
        .pt(10.0)
        .center_y()
        .child(text("Notes").font(UI_SMALL).color(p.faint));
    if items.is_empty() {
        column = column.child(text("").font(UI_SMALL));
    }
    let mut rows = rune::col().key("annotate-notes-rows").w_full().pb(12.0);
    for annotation in items {
        let owned = annotation.clone();
        rows = rows.child(note_row::<H>(p, annotation, move |s: &mut H, _: &mut Tx| {
            s.post(Event::Open(Box::new(owned.clone())));
        }));
    }
    rune::col()
        .key("annotate-notes-section")
        .w_full()
        .child(column)
        .child(rows)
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
        // The outline's row corner (`view/outline.rs`), so a note reads as a tree row.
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

/// The viewer's side column section: every annotation on `source`, newest first, each row opening
/// the page it was made on.
///
/// `None` when the source has nothing marked, so a source nobody annotated shows no empty section
/// (DESIGN.md §6: an empty state is one sentence and one action, and a section is neither). The rows
/// are the same ones [`notes`] draws; a press jumps to the page, because in the side column the job
/// is to get the reader to the mark, not to open its field over a page they cannot see.
pub fn notes_section<H: AnnotateHost + SourcesHost + 'static>(
    host: &H,
    p: &Pal,
    tab: &str,
    source: &str,
) -> Option<El> {
    let mut items: Vec<&Annotation> = host
        .annotations()
        .iter()
        .filter(|annotation| same_source(&annotation.source, source) && annotation.page.is_some())
        .collect();
    if items.is_empty() {
        return None;
    }
    items.sort_by(|a, b| b.created.cmp(&a.created));
    let head = row()
        .key("annotate-notes")
        .w_full()
        .h(24.0)
        .px(10.0)
        .pt(10.0)
        .center_y()
        .child(text("Notes").font(UI_SMALL).color(p.faint));
    let mut rows = rune::col().key("annotate-notes-rows").w_full().pb(12.0);
    for annotation in items {
        let page = annotation.page.unwrap_or(1);
        let tab = tab.to_owned();
        let owned = annotation.clone();
        rows = rows.child(note_row::<H>(p, annotation, move |s: &mut H, tx: &mut Tx| {
            tx.instant();
            // The reader came for the mark, so the page it was made on is the page to show — and the
            // field opens on it, because a mark you can see is a mark you can rewrite or delete.
            dispatch(s, &tab, ViewerEvent::OutlinePick { page });
            s.post(Event::Open(Box::new(owned.clone())));
        }));
    }
    Some(
        rune::col()
            .key("annotate-notes-section")
            .w_full()
            .child(head)
            .child(rows),
    )
}

/// Whether two source ids name the same file, with or without a leading `sources/`.
fn same_source(stored: &str, wanted: &str) -> bool {
    fn key(source: &str) -> &str {
        let source = source.trim().trim_start_matches('/');
        source.strip_prefix("sources/").unwrap_or(source)
    }
    key(stored) == key(wanted)
}
