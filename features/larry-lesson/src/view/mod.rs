//! The panel's three views: the lesson (one scrolling flow, the objective then Skills then Plan),
//! the curriculum (the whole course), and the sources (every material the learner provided).
//!
//! The lesson tab keeps the skill map on screen (SOCRATIC.md §3.4): the map is the first section
//! of one scroll, the plan the second, and the learner reads down the same column. The curriculum
//! and sources tabs are the same column at another zoom — the whole course, then the materials. Sections are the app's popover group titles (`opencode_ui::popover::HEADER`), the
//! same label the evidence card uses; the scroll is the app's own (`opencode_ui::scroller`).

pub mod curriculum;
pub mod evidence;
pub mod markdown;
pub mod mastery;
pub mod plan;
pub mod skillmap;
pub mod sources;

use opencode_ui::level_meter;
use opencode_ui::palette::Pal;
use opencode_ui::popover::{self, MENU};
use opencode_ui::scroller::{self, Bar};
use opencode_ui::style::{UI, UI_MED, UI_SMALL};
use rune::{El, col, el, row, rule, text};

use crate::host::{LessonHost, Tab};
use crate::state::{LessonPanelState, Ready};

/// The header's inset: the panel strip's own 12 (`features/panels/src/view/strip.rs`).
pub const PAD: f32 = 12.0;
/// A row's own inset inside that, as a tree row has its 8 (`panel_chrome::tree_row`).
pub const ROW_INSET: f32 = 4.0;
/// Between the Skills section and the Plan section.
const SECTION_GAP: f32 = 16.0;

/// The whole panel for `host`, at `tab`: the strip's three tabs are three views of one pane.
pub fn panel_for<H: LessonHost + 'static>(host: &H, p: &Pal, tab: Tab) -> El {
    match tab {
        Tab::Lesson => panel(host, p),
        Tab::Curriculum => curriculum::view(host, p),
        Tab::Sources => sources::view(host, p),
    }
}

/// The lesson tab for `host`: the skill map and the plan of the objective beside the timeline.
pub fn panel<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let mut frame = col()
        .key("lesson-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(p.bg_base)
        .child(header(host, p));
    match host.lesson() {
        LessonPanelState::Ready(ready) => {
            // The card is the panel's child, not the scroll's: it must not be clipped by the
            // rows it points at.
            let card = ready
                .popover
                .subskill()
                .and_then(|id| ready.data.view.row(id))
                .map(|row| {
                    evidence::card::<H>(
                        p,
                        &row.node,
                        &skillmap::row_key(&row.node.id),
                        card_width(host.panel_width()),
                        host.panel_height(),
                    )
                });
            frame = frame.child(flow(host, p, ready)).children(card);
        }
        LessonPanelState::Empty => frame = frame.child(empty(p)),
    }
    frame
}

/// The title, and the one weak line that says what this is.
fn header<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let objective = host.objective();
    let title = if objective.title.trim().is_empty() {
        "Lesson".to_owned()
    } else {
        objective.title
    };
    col()
        .key("lesson-head")
        .w_full()
        .shrink_by(0.0)
        .px(PAD)
        .pt(12.0)
        .pb(6.0)
        .gap(4.0)
        .child(
            text(title.clone())
                .key("lesson-title")
                .font(UI_MED)
                .color(p.text)
                .truncate(),
        )
        .children(host.lesson().data().map(|data| meta(p, &title, data)))
        .child(rule(0.5, p.border_muted))
}

/// `Learning · 2 reviews due`, prefixed with the topic when it differs from the objective title.
fn meta(p: &Pal, title: &str, data: &crate::model::LessonData) -> El {
    let topic = data.view.topic.trim();
    let mut line = if topic.is_empty() || topic.eq_ignore_ascii_case(title.trim()) {
        data.phase.badge().to_owned()
    } else {
        format!("{topic} · {}", data.phase.badge())
    };
    match data.view.due.len() {
        0 => {}
        1 => line.push_str(" · 1 review due"),
        n => line.push_str(&format!(" · {n} reviews due")),
    }
    text(line)
        .key("lesson-meta")
        .font(UI_SMALL)
        .color(p.faint)
        .truncate()
}

/// Skills and Plan in one scroll: the doctrine's map first, then what the sitting will do.
fn flow<H: LessonHost + 'static>(host: &H, p: &Pal, ready: &Ready) -> El {
    let mut content = col()
        .key("lesson-flow")
        .w_full()
        .px(ROW_INSET)
        .pt(4.0)
        .pb(20.0)
        .child(section(p, "skills-head", "Skills", None, 4.0));
    if ready.data.view.mastered {
        content = content.child(mastery::state(host, p));
    }
    content = content
        .child(skillmap::map(host, p))
        .child(section(
            p,
            "plan-head",
            "Plan",
            plan::progress(host),
            SECTION_GAP,
        ))
        .child(plan::rows(host, p));
    let viewport = col()
        .key("lesson-scroll-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll_edge_fade(10.0);
    scroller::scroller("lesson-scroll")
        .bar(Bar::Native)
        .build::<H>(p, viewport, content)
}

/// A section's title on the app's popover group title, with an optional weak count at its end.
/// The Curriculum and Sources tabs draw their sections with the same title, so there is one.
pub(crate) fn section(p: &Pal, key: &'static str, label: &str, trailing: Option<String>, top: f32) -> El {
    row()
        .key(key)
        .w_full()
        .pl(MENU.label_x() - ROW_INSET)
        .pr(8.0)
        .pt(top)
        .pb(4.0)
        .center_y()
        .child(text(label.to_owned()).font(popover::HEADER).color(p.faint))
        .child(el().key("gap").grow(1.0))
        .children(trailing.map(|count| text(count).key("count").font(UI_SMALL).color(p.faint)))
}

/// The card's width: the pane's, less its insets and the row's, up to a menu's own.
fn card_width(panel: f32) -> f32 {
    (panel - 2.0 * (ROW_INSET + 8.0)).clamp(196.0, 360.0)
}

/// No map yet: the shape of one, and the one sentence that says what happens.
fn empty(p: &Pal) -> El {
    col()
        .key("lesson-empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAD + 12.0)
        .gap(10.0)
        .items_center()
        .justify_center()
        .child(ghost_meter(p))
        .child(
            text("Placement will build your skill map")
                .key("lesson-empty-title")
                .font(UI)
                .color(p.muted)
                .align(rune::Align::Center),
        )
}

/// Five empty segments: the map's shape before there is a map.
fn ghost_meter(p: &Pal) -> El {
    let mut meter = row().key("lesson-empty-meter").gap(2.0).center_y();
    for _ in 0..crate::model::LEVEL_MAX {
        meter = meter.child(
            el().size(level_meter::SEG_W, level_meter::SEG_H)
                .fill(p.border),
        );
    }
    meter
}
