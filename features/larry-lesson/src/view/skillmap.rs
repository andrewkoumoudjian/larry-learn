//! The skill map: one row per subskill (a two-level tree when the map has parents), each with a
//! five-segment level meter, the level's own words, the doctrine's current-focus marker, a due
//! badge, open misconceptions, and a pointer to the evidence trail.
//!
//! This is the visual counterpart of [`SkillMap::render_ascii`](larry_library::SkillMap::render_ascii)
//! and keeps its meanings: `n/5`, `* independent` at the target, `<- current focus` on the first
//! subskill below it.

use larry_library::NodeState;
use opencode_ui::palette::Pal;
use opencode_ui::style::{INSTANT, UI, UI_MED, UI_SMALL};
use rune::tok::motion;
use rune::{Align, Color, El, ScrollSpec, Tx, col, el, row, rule, text};

use crate::host::{LessonHost, dispatch};
use crate::model::{LEVEL_MAX, SkillNode, SkillRow};
use crate::state::{FxKind, LessonEvent, LevelFx, Ready};
use crate::view::{CAPTION, NUM, PAD, TINY, evidence, mastery};

/// A parent row's height, and a child's.
const ROW_H: f32 = 32.0;
const CHILD_H: f32 = 28.0;
/// Where a child's name starts, past its parent's.
const INDENT: f32 = 17.0;
/// A meter segment's width and height, and the narrower pair a compact row uses.
const SEG_W: f32 = 13.0;
const SEG_W_SMALL: f32 = 10.0;
const SEG_H: f32 = 5.0;
/// The slot the row's status chips right-align in, so every meter starts at one x.
const STATUS_COL: f32 = 82.0;
/// Below this pane width the rows keep every width for the name.
const COMPACT_W: f32 = 320.0;
/// From this pane width the rows have room for the level's words and the spelled-out action.
pub const WORDS_W: f32 = 468.0;
/// The words' column, and the `n/5` column.
const WORDS_COL: f32 = 104.0;
const FRACTION_COL: f32 = 24.0;

/// The *Focus here* target, quiet enough to sit on every row.
static FOCUS: rune::Icon = rune::Icon {
    name: "lesson-focus",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.2" stroke="currentColor" fill="none"/><circle cx="8" cy="8" r="1.7" fill="currentColor"/>"#,
};

/// A row's element key, which the evidence card anchors to.
pub fn row_key(subskill: &str) -> String {
    format!("lesson-row-{subskill}")
}

/// The whole map: the mastery moment when every subskill is at target, then the rows, then the
/// evidence card for the row in hand.
pub fn map<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let Some(ready) = host.lesson().ready_state() else {
        return col();
    };
    let data = &ready.data;
    let panel = host.panel_width();
    let wide = panel >= WORDS_W;
    let compact = panel < COMPACT_W;
    let mut list = col()
        .key("lesson-map")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAD)
        .pt(8.0)
        .pb(12.0)
        .gap(1.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(10.0);
    if data.view.mastered {
        list = list.child(mastery::card(host, p, ready));
    }
    for (index, skill) in data.view.rows.iter().enumerate() {
        if skill.depth == 0
            && index > 0
            && ready.data.view.rows[..index]
                .iter()
                .any(|row| row.depth > 0)
        {
            list = list.child(rule(0.5, p.border_muted).mt(7.0).mb(3.0));
        }
        list = list.child(skill_row::<H>(p, ready, skill, wide, compact));
    }
    if let Some(subskill) = ready.popover.subskill()
        && let Some(row) = data.view.row(subskill)
    {
        list = list.child(evidence::card(
            p,
            &row.node,
            &row_key(subskill),
            card_width(panel),
        ));
    }
    list
}

/// The card's width: the pane's, less its insets, up to 340.
fn card_width(panel: f32) -> f32 {
    (panel - 2.0 * PAD).clamp(200.0, 372.0)
}

fn skill_row<H: LessonHost + 'static>(
    p: &Pal,
    ready: &Ready,
    skill: &SkillRow,
    wide: bool,
    compact: bool,
) -> El {
    let node = &skill.node;
    let data = &ready.data;
    let focus = !data.question_open && data.view.focus.as_deref() == Some(node.id.as_str());
    let fx = ready.fx_for(&node.id);
    let id = node.id.clone();
    let mut line = row()
        .key(row_key(&node.id))
        .w_full()
        .h(if skill.depth == 0 { ROW_H } else { CHILD_H })
        .pl(if skill.depth == 0 { 6.0 } else { 6.0 + INDENT })
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .fill(flash(p, fx, ready.now))
        .hover(p.hover)
        .hover_motion(INSTANT, INSTANT)
        .on_press_tx(move |s: &mut H, _: &mut Tx| {
            dispatch(
                s,
                LessonEvent::PressSubskill {
                    subskill: id.clone(),
                },
            );
        });
    let hovered = node.id.clone();
    line = line.on_hover_change(move |s: &mut H, over: bool, _: &mut Tx| {
        dispatch(
            s,
            LessonEvent::HoverSubskill {
                subskill: hovered.clone(),
                over,
            },
        );
    });

    let ink = if focus {
        p.accent
    } else if skill.depth == 0 {
        p.text
    } else {
        p.muted
    };
    let font = match (focus, skill.depth) {
        (true, _) => UI_MED,
        (false, 0) => UI,
        (false, _) => UI_SMALL,
    };
    if focus {
        // `<- current focus`: an accent rail down the row's leading edge.
        line = line.child(
            el().key("focus-rail")
                .absolute(0.0, 6.0)
                .w(2.0)
                .h(if skill.depth == 0 { ROW_H } else { CHILD_H } - 12.0)
                .radius(1.0)
                .fill(p.accent),
        );
    }
    if skill.depth > 0 {
        line = line.child(
            el().key("bullet")
                .size(3.0, 3.0)
                .radius(1.5)
                .fill(p.icon_faint),
        );
    }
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
    if wide {
        line = line.child(
            text(node.words())
                .key("words")
                .font(TINY)
                .color(p.faint)
                .align(Align::End)
                .truncate()
                .w(WORDS_COL)
                .shrink_by(0.0),
        );
    }
    // The meter and `n/5` sit in fixed columns so levels line up down the panel; the status
    // chips right-align in a slot of their own after them.
    line = line.child(meter(p, node, fx, ready.now, compact)).child(
        text(format!("{}/5", node.level))
            .key("fraction")
            .font(NUM)
            .color(if node.at_target { p.text } else { p.muted })
            .align(Align::End)
            .w(FRACTION_COL)
            .shrink_by(0.0),
    );
    let mut status = row()
        .key("status")
        .w(if compact { 0.0 } else { STATUS_COL })
        .gap(4.0)
        .center_y()
        .justify_end()
        .shrink_by(0.0);
    let open = node.open_misconceptions();
    if open > 0 {
        status = status.child(misconception_mark(p, open));
    }
    if let Some(days) = node.due_days {
        status = status.child(due_badge(p, days));
    }
    line = line.child(status);
    line.child(focus_action::<H>(
        p,
        node,
        focus,
        ready,
        wide && !compact,
        compact,
    ))
}

/// *Focus here*: the learner steering where the sitting starts (SOCRATIC.md §3.4). Faint until the
/// pointer is on it; absent while a question is open (nothing may cue the subskill under test),
/// and on the subskill that already holds the focus.
fn focus_action<H: LessonHost + 'static>(
    p: &Pal,
    node: &SkillNode,
    focus: bool,
    ready: &Ready,
    wide: bool,
    compact: bool,
) -> El {
    let hidden = focus || compact || ready.data.question_open || ready.data.view.mastered;
    let ink = if hidden { Color::TRANSPARENT } else { p.faint };
    let mut action = row()
        .key("focus-here")
        .role("button")
        .label(format!("Focus on {}", node.name))
        .help(format!("Focus on {}", node.name))
        .h(18.0)
        .px(3.0)
        .gap(4.0)
        .center_y()
        .radius(3.0)
        .shrink_by(0.0)
        .hover_motion(INSTANT, INSTANT)
        .child(rune::icon(&FOCUS, 13.0).key("glyph").color(ink));
    if wide {
        action = action.child(text("Focus here").font(TINY).color(ink));
    }
    if !hidden {
        action = action.hover(p.hover);
        let id = node.id.clone();
        action = action.on_press(move |s: &mut H| {
            dispatch(
                s,
                LessonEvent::FocusSubskill {
                    subskill: id.clone(),
                },
            );
        });
    }
    action
}

/// The five-segment meter. A raise lights its newest segment a shade brighter and a little taller;
/// the fill springs on the row's own spring.
pub fn meter(p: &Pal, node: &SkillNode, fx: Option<&LevelFx>, now: f64, compact: bool) -> El {
    let width = if compact { SEG_W_SMALL } else { SEG_W };
    let ink = if node.at_target { p.success } else { p.accent };
    let raising = fx
        .filter(|fx| fx.kind == FxKind::Raise)
        .map(|fx| fx.progress(now));
    let mut meter = row()
        .key("meter")
        .gap(3.0)
        .center_y()
        .motion(motion::POP)
        .shrink_by(0.0);
    for index in 0..LEVEL_MAX {
        let lit = index < node.level;
        let newest = lit && index + 1 == node.level;
        // 1.0 when the segment rests; below 1.0 while a raise pops it taller and brighter.
        let popping = raising.is_some() && newest;
        let pop = raising
            .filter(|_| popping)
            .map_or(1.0, |t| (t * std::f32::consts::PI).sin());
        let seg = if lit {
            let mut seg = el().size(width, SEG_H + 2.0 * pop).radius(3.0).fill(ink);
            if popping {
                seg = seg.box_shadow(rune::Shadow {
                    blur: 6.0,
                    spread: 1.0,
                    color: ink.alpha(0.35 * pop),
                    ..rune::Shadow::default()
                });
            }
            seg
        } else {
            el().size(width, SEG_H).radius(3.0).fill(p.layer2)
        };
        meter = meter.child(seg);
    }
    meter
}

/// A plan node's state as a small dot: filled when done, a ring when it is the one in hand.
pub fn state_dot(p: &Pal, state: NodeState) -> El {
    let dot = match state {
        NodeState::Done => el().size(6.0, 6.0).radius(3.0).fill(p.success),
        NodeState::Current => el().size(6.0, 6.0).radius(3.0).border(1.5, p.accent),
        NodeState::Todo => el().size(6.0, 6.0).radius(3.0).border(1.0, p.border),
    };
    el().key("state-dot").size(8.0, 8.0).center().child(dot)
}

/// The wash behind a row whose level just moved: warm on a raise, dry red on a review failure.
fn flash(p: &Pal, fx: Option<&LevelFx>, now: f64) -> Color {
    match fx {
        Some(fx) => {
            let left = 1.0 - fx.progress(now);
            let ink = match fx.kind {
                FxKind::Raise => p.accent,
                FxKind::Drop => p.danger,
            };
            ink.alpha((if fx.kind == FxKind::Raise { 0.12 } else { 0.1 }) * left)
        }
        None => Color::TRANSPARENT,
    }
}

/// Days past due, in the warning ink: `due`, `due 2d`.
fn due_badge(p: &Pal, days: i64) -> El {
    let label = if days <= 0 {
        "due".to_owned()
    } else {
        format!("due {days}d")
    };
    text(label)
        .key("due")
        .font(TINY)
        .color(p.warning)
        .h(15.0)
        .px(4.0)
        .center()
        .radius(3.0)
        .fill(p.warning.alpha(if p.dark { 0.16 } else { 0.12 }))
}

/// A still-open misconception: a hollow warning dot and how many there are.
fn misconception_mark(p: &Pal, count: usize) -> El {
    row()
        .key("misconceptions")
        .role("status")
        .label(format!("{count} open misconception"))
        .gap(2.0)
        .center_y()
        .child(el().size(5.0, 5.0).radius(2.5).fill(p.warning))
        .child(text(count.to_string()).font(TINY).color(p.warning))
}

/// A caption over a block of the panel's own, in the design system's caps.
pub fn caption(p: &Pal, label: &str) -> El {
    text(label.to_owned())
        .key("caption")
        .font(CAPTION)
        .color(p.faint)
}
