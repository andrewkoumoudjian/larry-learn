//! The evidence card: one subskill's trail, newest first, and its misconceptions.
//!
//! It says what was checked (`check`, `recall`, `review`, `assessment`, `teach-back`), how it went
//! (`pass · unprompted`), the tutor's note, and the day; a `told` entry has no result at all, and
//! reads `explained` or `revealed` (SOCRATIC.md §3.1). Misconceptions are listed apart and stay
//! until they are resolved, so the card shows what is still wrong as well as what went right.

use opencode_ui::palette::{Elevate as _, Pal};
use rune::{Align, El, Side, TextStyle, col, el, row, rule, text};

use crate::model::{LEVEL_MAX, Misconception, SkillNode, TrailEntry};
use crate::view::{CAPTION, TINY};

const NAME: TextStyle = TextStyle::new(12.5, 530.0).lh(16.0).tracking(-0.04);
const KIND_COL: f32 = 58.0;

/// The card for `node`, anchored to the row keyed `anchor`. `anchored_fit` keeps it on screen:
/// the card opens above the row and flips below when there is no room.
pub fn card(p: &Pal, node: &SkillNode, anchor: &str, width: f32) -> El {
    let mut card = col()
        .key("lesson-evidence")
        .role("dialog")
        .label(format!("{} evidence", node.name))
        .w(width)
        .radius(10.0)
        .fill(p.layer1)
        .box_shadow(Pal::ring_in(p.border))
        .elevate(p.floating)
        .clip_soft(0.0)
        .pt(9.0)
        .pb(10.0)
        .px(10.0)
        .gap(8.0)
        .anchored_fit(anchor, Side::Top, Align::Start, 6.0);
    card = card.child(head(p, node));
    if node.trail.is_empty() && node.misconceptions.is_empty() {
        return card.child(
            text("No entries yet")
                .key("lesson-evidence-empty")
                .font(TINY)
                .color(p.faint),
        );
    }
    if !node.trail.is_empty() {
        let mut trail = col().key("lesson-trail").w_full().gap(5.0);
        for (index, entry) in node.trail.iter().enumerate() {
            trail = trail.child(trail_row(p, entry).key(format!("trail-{index}")));
        }
        card = card.child(section(p, "Evidence", trail));
    }
    if !node.misconceptions.is_empty() {
        let mut list = col().key("lesson-misconceptions").w_full().gap(5.0);
        for (index, item) in node.misconceptions.iter().enumerate() {
            list = list.child(misconception_row(p, item).key(format!("misconception-{index}")));
        }
        card = card.child(section(p, "Misconceptions", list));
    }
    card
}

fn head(p: &Pal, node: &SkillNode) -> El {
    col()
        .key("lesson-evidence-head")
        .w_full()
        .gap(3.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(node.name.clone())
                        .font(NAME)
                        .color(p.text)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(format!("{}/{LEVEL_MAX}", node.level))
                        .font(TINY)
                        .color(if node.at_target { p.success } else { p.muted }),
                ),
        )
        .child(
            text(node.words().to_owned())
                .font(TINY)
                .color(p.faint)
                .truncate(),
        )
        .child(rule(0.5, p.border_muted))
}

fn section(p: &Pal, title: &str, body: El) -> El {
    col()
        .w_full()
        .gap(4.0)
        .child(text(title.to_owned()).font(CAPTION).color(p.faint))
        .child(body)
}

fn trail_row(p: &Pal, entry: &TrailEntry) -> El {
    let ink = match entry.result {
        Some(crate::model::TrailResult::Pass) => p.success,
        Some(crate::model::TrailResult::Partial) => p.warning,
        Some(crate::model::TrailResult::Fail) => p.danger,
        None => p.info,
    };
    let line = row()
        .key("trail")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            el().key("ink")
                .size(5.0, 5.0)
                .radius(2.5)
                .fill(ink)
                .shrink_by(0.0),
        )
        .child(
            text(entry.kind.label().to_owned())
                .font(TINY)
                .color(p.muted)
                .w(KIND_COL)
                .truncate()
                .shrink_by(0.0),
        )
        .child(
            text(entry.qualifier())
                .font(TINY)
                .color(ink)
                .truncate()
                .shrink(),
        )
        .child(el().key("gap").grow(1.0))
        .child(
            text(entry.day.clone())
                .font(TINY)
                .color(p.faint)
                .align(Align::End)
                .shrink_by(0.0),
        );
    let mut block = col().key("trail").w_full().gap(1.0).child(line);
    if let Some(note) = &entry.note {
        block = block.child(
            text(note.clone())
                .key("note")
                .font(TINY)
                .color(p.muted)
                .wrap()
                .max_lines(2)
                .w_full()
                .pl(11.0),
        );
    }
    block
}

fn misconception_row(p: &Pal, item: &Misconception) -> El {
    let ink = if item.resolved { p.faint } else { p.muted };
    let dot = if item.resolved {
        el().key("resolved")
            .size(5.0, 5.0)
            .radius(2.5)
            .border(1.0, p.icon_faint)
    } else {
        el().key("open").size(5.0, 5.0).radius(2.5).fill(p.warning)
    };
    row()
        .key("misconception")
        .w_full()
        .gap(6.0)
        .items_start()
        .child(el().key("dot").pt(5.0).child(dot))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(item.text.clone())
                        .font(TINY)
                        .color(ink)
                        .wrap()
                        .max_lines(3)
                        .w_full(),
                )
                .child(
                    row()
                        .gap(5.0)
                        .center_y()
                        .child(text(item.day.clone()).font(TINY).color(p.faint))
                        .child(if item.resolved {
                            text("cleared".to_owned()).font(TINY).color(p.success)
                        } else {
                            text("open".to_owned()).font(TINY).color(p.warning)
                        }),
                ),
        )
}
