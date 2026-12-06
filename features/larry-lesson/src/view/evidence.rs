//! The evidence popover, on the app's one popover surface (`opencode_ui::popover::surface`).
//!
//! It lists a subskill's trail newest first — what was checked, how it went, whether the recall
//! was cold, the tutor's note, the day — and, apart, the misconceptions the tutor exposed: still
//! open or cleared. A `told` entry is not graded and says so: `explained`, `revealed`, `just tell
//! me` (SOCRATIC.md §3.1).

use opencode_ui::palette::Pal;
use opencode_ui::popover::{self, MENU};
use opencode_ui::style::{UI_MED, UI_SMALL};
use rune::{Align, El, Side, col, el, row, text};

use crate::host::LessonHost;
use crate::model::{Misconception, SkillNode, TrailEntry, TrailResult};

/// The kind column: wide enough for `integrative` at 12.
const KIND_COL: f32 = 74.0;
/// A row's inset from the surface's edge: the menu look's own label x (12), so the name, the
/// group headers and the rows share one edge.
const ROW_PAD: f32 = MENU.pad_l;

/// The card for `node`, anchored above the row keyed `anchor` and flipped below when the room is
/// above it.
pub fn card<H: LessonHost + 'static>(p: &Pal, node: &SkillNode, anchor: &str, width: f32) -> El {
    let mut card = popover::surface::<H>(
        p,
        MENU,
        "lesson-evidence",
        format!("{} evidence", node.name),
    )
    .w(width)
    .pt(ROW_PAD)
    .pb(ROW_PAD - 2.0)
    .gap(2.0)
    .anchored_fit(anchor.to_owned(), Side::Top, Align::Start, 6.0)
    .child(head(p, node));
    if !node.trail.is_empty() {
        card = card
            .child(popover::divider(p, "evidence-rule"))
            .child(popover::group_header(
                p,
                MENU,
                "trail-head",
                "Evidence",
                8.0,
            ));
        for (index, entry) in node.trail.iter().enumerate() {
            card = card.child(trail_row(p, entry).key(format!("trail-{index}")));
        }
    }
    if !node.misconceptions.is_empty() {
        card = card.child(popover::group_header(
            p,
            MENU,
            "misconceptions-head",
            "Misconceptions",
            10.0,
        ));
        let mut list = col().key("misconceptions").w_full().gap(6.0).pb(2.0);
        for (index, item) in node.misconceptions.iter().enumerate() {
            list = list.child(misconception_row(p, item).key(format!("misconception-{index}")));
        }
        card = card.child(list);
    }
    card
}

fn head(p: &Pal, node: &SkillNode) -> El {
    col()
        .key("evidence-head")
        .w_full()
        .px(ROW_PAD)
        .pb(6.0)
        .gap(1.0)
        .child(
            text(node.name.clone())
                .key("name")
                .font(UI_MED)
                .color(p.text)
                .truncate(),
        )
        .child(
            text(node.words().to_owned())
                .key("words")
                .font(UI_SMALL)
                .color(p.faint)
                .truncate(),
        )
}

fn trail_row(p: &Pal, entry: &TrailEntry) -> El {
    // Only a failure takes an ink of its own (DESIGN.md §2): a pass is simply the base ink.
    let ink = match entry.result {
        Some(TrailResult::Fail) => p.danger,
        _ => p.muted,
    };
    let mut block = col()
        .key("trail")
        .w_full()
        .px(ROW_PAD)
        .py(3.0)
        .gap(1.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(entry.kind.label().to_owned())
                        .key("kind")
                        .font(UI_SMALL)
                        .color(p.faint)
                        .w(KIND_COL)
                        .truncate()
                        .shrink_by(0.0),
                )
                .child(
                    text(entry.qualifier())
                        .key("qualifier")
                        .font(UI_SMALL)
                        .color(ink)
                        .truncate()
                        .shrink(),
                )
                .child(el().key("gap").grow(1.0))
                .child(
                    text(entry.day.clone())
                        .key("day")
                        .font(UI_SMALL)
                        .color(p.faint)
                        .align(Align::End)
                        .shrink_by(0.0),
                ),
        );
    if let Some(note) = &entry.note {
        block = block.child(
            text(note.clone())
                .key("note")
                .font(UI_SMALL)
                .color(p.faint)
                .wrap()
                .max_lines(2)
                .w_full()
                .pl(KIND_COL + 8.0),
        );
    }
    block
}

fn misconception_row(p: &Pal, item: &Misconception) -> El {
    let (state, ink) = if item.resolved {
        ("Cleared", p.faint)
    } else {
        ("Open", p.muted)
    };
    col()
        .key("misconception")
        .w_full()
        .px(ROW_PAD)
        .gap(1.0)
        .child(
            text(item.text.clone())
                .key("text")
                .font(UI_SMALL)
                .color(if item.resolved { p.faint } else { p.muted })
                .wrap()
                .max_lines(3)
                .w_full(),
        )
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(text(state.to_owned()).font(UI_SMALL).color(ink))
                .child(text("·").font(UI_SMALL).color(p.faint))
                .child(text(item.day.clone()).font(UI_SMALL).color(p.faint)),
        )
}
