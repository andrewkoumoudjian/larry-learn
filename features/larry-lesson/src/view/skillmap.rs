//! The skill map: one row per subskill on the file tree's rhythm, a five-segment meter in ink,
//! the current focus's rail, and the review line.
//!
//! It is the visual counterpart of [`SkillMap::render_ascii`](larry_library::SkillMap::render_ascii)
//! and keeps its meanings: the level as a meter, `<- current focus` as the accent rail on the
//! first subskill below the target, and `5` as a full meter. The words are in the meter's tooltip,
//! where the doctrine has them, and a number never repeats what the segments already say.

use opencode_ui::palette::Pal;
use opencode_ui::panel_chrome::INDENT;
use opencode_ui::style::{INSTANT, UI, UI_MED, UI_SMALL, hover_reveal};
use rune::{El, ScrollSpec, Tx, col, el, row, text};
use rune_theme_opencode::icons as ic;

use crate::host::{LessonHost, dispatch};
use crate::model::{LEVEL_MAX, SkillNode, SkillRow};
use crate::state::{FxKind, LessonEvent, LevelFx, Ready};
use crate::view::{ROW_INSET, evidence, mastery};

/// A meter segment's width and height, and its narrower pair in a small pane.
pub const SEG_W: f32 = 12.0;
pub const SEG_SMALL: f32 = 10.0;
pub const SEG_H: f32 = 3.0;
const SEG_GAP: f32 = 2.0;
/// A row's height: the tree's 28 (`opencode_ui::panel_chrome::ROW_H`).
const ROW_H: f32 = 28.0;
/// Below this pane width the review line steps aside for the name.
const DUE_W: f32 = 300.0;
/// Below this one the meter takes its narrower segments: the panel system's own side-pane
/// minimum is 320 (`features/panels/src/width.rs`), so the meter gives way there first.
const SMALL_W: f32 = 340.0;
/// Between one group and the next: the file tree has no rule there either, only a breath.
const GROUP_GAP: f32 = 10.0;

/// A row's element key, which the evidence popover anchors to.
pub fn row_key(subskill: &str) -> String {
    format!("lesson-row-{subskill}")
}

/// The whole map: the mastery line when every subskill is at target, the groups and their
/// subskills, then the evidence popover for the row in hand.
pub fn map<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let Some(ready) = host.lesson().ready_state() else {
        return col();
    };
    let panel = host.panel_width();
    let data = &ready.data;
    let mut list = col()
        .key("lesson-map")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(ROW_INSET)
        .pt(8.0)
        .pb(16.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(10.0);
    if data.view.mastered {
        list = list.child(mastery::state(host, p));
    }
    for (index, skill) in data.view.rows.iter().enumerate() {
        let new_group = skill.depth == 0
            && index > 0
            && data.view.rows[..index].iter().any(|row| row.depth > 0);
        if new_group {
            list = list.child(el().key(format!("lesson-gap-{index}")).h(GROUP_GAP));
        }
        list = list.child(skill_row::<H>(p, ready, skill, panel));
    }
    if let Some(subskill) = ready.popover.subskill()
        && let Some(row) = data.view.row(subskill)
    {
        list = list.child(evidence::card::<H>(
            p,
            &row.node,
            &row_key(subskill),
            card_width(panel),
        ));
    }
    list
}

/// The popover's width: the pane's, less its insets and the row's, up to a menu's own.
fn card_width(panel: f32) -> f32 {
    (panel - 2.0 * (ROW_INSET + 8.0)).clamp(196.0, 360.0)
}

fn skill_row<H: LessonHost + 'static>(p: &Pal, ready: &Ready, skill: &SkillRow, panel: f32) -> El {
    let node = &skill.node;
    let data = &ready.data;
    let is_focus = data.view.focus.as_deref() == Some(node.id.as_str());
    // Nothing may say which subskill a question is about (SOCRATIC.md §3.4): the rail and the
    // strong name need the row to be the focus *and* no question to be open.
    let ruled = is_focus && !data.question_open;
    let group = skill.group;
    // The tree row's own shape (`opencode_ui::panel_chrome::tree_row`): 28 tall, 6 pt corners,
    // 8 pt of padding and 21.5 of indent a level.
    let mut line = row()
        .key(row_key(&node.id))
        .w_full()
        .h(ROW_H)
        .pl(8.0 + skill.depth as f32 * INDENT)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0);
    if !group {
        let id = node.id.clone();
        let hovered = node.id.clone();
        line = line
            .hover_group()
            .hover(p.hover)
            .hover_motion(INSTANT, INSTANT)
            .on_press_tx(move |s: &mut H, _: &mut Tx| {
                dispatch(
                    s,
                    LessonEvent::PressSubskill {
                        subskill: id.clone(),
                    },
                );
            })
            .on_hover_change(move |s: &mut H, over: bool, _: &mut Tx| {
                dispatch(
                    s,
                    LessonEvent::HoverSubskill {
                        subskill: hovered.clone(),
                        over,
                    },
                );
            });
    }
    if ruled {
        line = line.child(
            el().key("focus")
                .absolute(0.0, (ROW_H - 16.0) * 0.5)
                .w(2.0)
                .h(16.0)
                .fill(p.accent),
        );
    }
    let ink = if group || ruled { p.text } else { p.muted };
    let font = if group { UI_MED } else { UI };
    line = line.child(
        text(node.name.clone())
            .key("name")
            .font(font)
            .color(ink)
            .truncate()
            .grow(1.0)
            .shrink()
            .min_w(0.0),
    );
    if group {
        return line;
    }
    if panel >= DUE_W
        && let Some(label) = review_line(node)
    {
        line = line.child(
            text(label)
                .key("review")
                .font(UI_SMALL)
                .color(p.faint)
                .shrink_by(0.0),
        );
    }
    line = line
        .child(meter(
            p,
            node,
            ready.fx_for(&node.id),
            ready.now,
            panel < SMALL_W,
        ))
        .child(hover_reveal(actions::<H>(p, node, is_focus, ready)));
    line
}

/// `Review due`, `Review in 2d`: the weak line before the meter, only while the review is within
/// three days (docs/larry/DESIGN.md §3).
fn review_line(node: &SkillNode) -> Option<String> {
    if node.due_days().is_some() {
        return Some("Review due".to_owned());
    }
    node.review_in()
        .filter(|days| *days <= 3)
        .map(|days| format!("Review in {days}d"))
}

/// The row's one action at rest is invisible: *Focus here*, and *Review now* when it is due
/// (DESIGN.md §4). Both are icon buttons with their words in the tooltip.
fn actions<H: LessonHost + 'static>(
    p: &Pal,
    node: &SkillNode,
    is_focus: bool,
    ready: &Ready,
) -> El {
    let mut slot = row().key("actions").gap(2.0).center_y().shrink_by(0.0);
    if node.due_days().is_some() {
        let id = node.id.clone();
        slot = slot.child(icon_button(
            p,
            "review",
            &ic::OUTLINE_ROTATE_CLOCKWISE,
            "Review now",
            move |s: &mut H, _: &mut Tx| {
                dispatch(
                    s,
                    LessonEvent::AskReview {
                        subskill: id.clone(),
                    },
                );
            },
        ));
    }
    if !is_focus && !ready.data.view.mastered {
        let id = node.id.clone();
        slot = slot.child(icon_button(
            p,
            "focus",
            &ic::ARROW_RIGHT,
            "Focus here",
            move |s: &mut H, _: &mut Tx| {
                dispatch(
                    s,
                    LessonEvent::FocusSubskill {
                        subskill: id.clone(),
                    },
                );
            },
        ));
    }
    slot
}

/// A row's 20 pt icon button: the tab strip's close button (`features/panels/src/view/strip.rs`),
/// which is the same 20 pt square with `radius(4.0)` corners.
fn icon_button<H: LessonHost + 'static>(
    p: &Pal,
    key: &'static str,
    glyph: &'static rune::Icon,
    label: &'static str,
    press: impl Fn(&mut H, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .size(20.0, 20.0)
        .center()
        .radius(4.0)
        .hover(p.hover)
        .hover_motion(INSTANT, INSTANT)
        .on_press_tx(press)
        .child(rune::icon(glyph, 16.0).color(p.icon_muted))
}

/// The five-segment meter: one ink, a track for the levels not yet reached, and one segment
/// filling (or emptying) for a level that just moved.
pub fn meter(p: &Pal, node: &SkillNode, fx: Option<&LevelFx>, now: f64, compact: bool) -> El {
    let width = if compact { SEG_SMALL } else { SEG_W };
    // The segment the change is about, and how full it is right now: the new one fills on a
    // raise, the lost one empties on a drop. Only that segment moves (DESIGN.md §7).
    let moved: Option<(u8, f32)> = fx.map(|fx| {
        let done = fx.progress(now);
        match fx.kind {
            FxKind::Raise => (node.level.saturating_sub(1), done),
            FxKind::Drop => (node.level, 1.0 - done),
        }
    });
    let mut meter = row()
        .key("meter")
        .gap(SEG_GAP)
        .center_y()
        .shrink_by(0.0)
        .help(format!("{} · {}", node.level, node.words()));
    for index in 0..LEVEL_MAX {
        let full = index < node.level;
        let held = moved
            .filter(|(at, _)| *at == index)
            .map_or(if full { 1.0 } else { 0.0 }, |(_, part)| part);
        meter = meter.child(
            el().key(format!("seg-{index}"))
                .size(width, SEG_H)
                .fill(p.border)
                .child(el().key("fill").h_full().w_frac(held).fill(p.muted)),
        );
    }
    meter
}
