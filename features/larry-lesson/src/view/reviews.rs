//! Reviews due: the subskills whose spaced review has come, oldest first, with one action.
//!
//! This lists what is due and nothing else: no streak, no score, no praise. Asking for a review
//! starts an unannounced re-test, and a failed review lowers the level (SOCRATIC.md §3.2), which
//! the map then shows.

use opencode_ui::palette::Pal;
use opencode_ui::style::{INSTANT, UI};
use rune::{El, ScrollSpec, TextStyle, col, row, text};

use crate::host::{LessonHost, dispatch};
use crate::state::LessonEvent;
use crate::view::{PAD, TINY, skillmap};

/// The review action's words.
const ACTION: TextStyle = TextStyle::new(11.5, 530.0).lh(14.0).tracking(-0.02);

/// The list of due subskills.
pub fn list<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let Some(ready) = host.lesson().ready_state() else {
        return col();
    };
    let due: Vec<_> = ready.data.due().cloned().collect();
    if due.is_empty() {
        return empty(p);
    }
    let mut list = col()
        .key("lesson-reviews")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAD)
        .pt(8.0)
        .pb(14.0)
        .gap(1.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(10.0);
    for (index, node) in due.iter().enumerate() {
        if index > 0 {
            list = list.child(rune::rule(0.5, p.border_muted).mx(6.0));
        }
        let id = node.id.clone();
        let mut line = row()
            .key(format!("lesson-review-{}", node.id))
            .w_full()
            .h(44.0)
            .px(6.0)
            .gap(7.0)
            .center_y()
            .radius(6.0)
            .hover(p.hover)
            .hover_motion(INSTANT, INSTANT)
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text(node.name.clone()).font(UI).color(p.text).truncate())
                    .child(
                        row()
                            .gap(5.0)
                            .center_y()
                            .child(due_word(p, node.due_days))
                            .child(
                                text(node.words().to_owned())
                                    .font(TINY)
                                    .color(p.faint)
                                    .truncate()
                                    .shrink()
                                    .min_w(0.0),
                            ),
                    ),
            )
            .child(skillmap::meter(
                p,
                node,
                ready.fx_for(&node.id),
                ready.now,
                ready.data.view.rows.len() > 8,
            ));
        if !ready.data.question_open {
            line = line.child(ask(p, node.name.clone()).on_press(move |s: &mut H| {
                dispatch(
                    s,
                    LessonEvent::AskReview {
                        subskill: id.clone(),
                    },
                );
            }));
        }
        list = list.child(line);
    }
    list
}

fn due_word(p: &Pal, days: Option<i64>) -> El {
    text(match days.unwrap_or(0) {
        0 => "due today".to_owned(),
        n => format!("{n}d overdue"),
    })
    .font(TINY)
    .color(p.warning)
}

fn ask(p: &Pal, name: String) -> El {
    text("Review".to_owned())
        .key("ask")
        .role("button")
        .label(format!("Review {name}"))
        .font(ACTION)
        .color(p.text)
        .h(22.0)
        .px(7.0)
        .center()
        .radius(5.0)
        .fill(p.layer1)
        .box_shadow(opencode_ui::palette::Pal::ring_in(p.border))
        .hover(p.layer2)
        .press(p.layer3)
        .hover_motion(INSTANT, INSTANT)
}

fn empty(p: &Pal) -> El {
    col()
        .key("lesson-reviews-empty")
        .w_full()
        .px(PAD + 6.0)
        .pt(22.0)
        .gap(6.0)
        .child(text("Nothing due").font(UI).color(p.text))
        .child(
            text("Reviews come back unannounced. A failed review lowers the level.")
                .font(TINY)
                .color(p.muted)
                .wrap()
                .w_full(),
        )
}
