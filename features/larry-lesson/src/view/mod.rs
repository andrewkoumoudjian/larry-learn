//! The lesson panel's frame: the objective above a two-tab strip, then the map or the plan.
//!
//! Borrowed from the file panel's chrome (docs/larry/DESIGN.md §1): a title at `UI_MED` in the
//! strong ink, one weak line under it, the strip's small tabs (`opencode_ui::tab`), and a hairline
//! where the header ends. The only progress on screen is the meters themselves.

pub mod evidence;
pub mod mastery;
pub mod plan;
pub mod skillmap;

use opencode_ui::palette::Pal;
use opencode_ui::style::{UI, UI_MED, UI_SMALL};
use opencode_ui::tab;
use rune::{El, Tx, col, el, row, rule, text};

use crate::host::{LessonHost, dispatch};
use crate::state::{LessonEvent, LessonPanelState, Tab};

/// The header's inset: the panel strip's own 12 (`features/panels/src/view/strip.rs`).
pub const PAD: f32 = 12.0;
/// A row's own inset inside that, as a tree row has its 8 (`panel_chrome::tree_row`).
pub const ROW_INSET: f32 = 4.0;

/// The whole panel for `host`.
pub fn panel<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let mut frame = col()
        .key("lesson-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(p.bg_base)
        .child(header(host, p));
    frame = match host.lesson() {
        LessonPanelState::Ready(ready) => frame.child(body(host, p, ready)),
        LessonPanelState::Empty => frame.child(empty(p)),
    };
    frame
}

/// The title, the one weak line that says what this is, and the tabs.
fn header<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let objective = host.objective();
    let mut head = col()
        .key("lesson-head")
        .w_full()
        .shrink_by(0.0)
        .px(PAD)
        .pt(12.0)
        .pb(6.0)
        .gap(4.0)
        .child(
            text(objective.title)
                .key("lesson-title")
                .font(UI_MED)
                .color(p.text)
                .truncate(),
        )
        .children(host.lesson().data().map(|data| meta(p, data)));
    // With no map there is no view to switch to: the strip belongs to a panel that has one.
    if host.lesson().data().is_some() {
        head = head.child(tabs(host, p));
    }
    head.child(rule(0.5, p.border_muted))
}

/// `Rust ownership · Learning`, and `· 2 reviews due` when any has come.
fn meta(p: &Pal, data: &crate::model::LessonData) -> El {
    let mut line = format!("{} · {}", data.view.topic, data.phase.badge());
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

/// The panel's tabs: the file strip's, two of them.
fn tabs<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let selected = host.lesson().tab();
    let mut strip = row().key("lesson-tabs").w_full().pt(6.0).pb(6.0).gap(2.0);
    for choice in Tab::ALL {
        strip = strip.child(tab::item::<H>(
            p,
            format!("lesson-tab-{}", choice.index()),
            choice.label(),
            choice == selected,
            move |s: &mut H, _: &mut Tx| {
                dispatch(s, LessonEvent::SelectTab(choice));
            },
        ));
    }
    strip
}

fn body<H: LessonHost + 'static>(host: &H, p: &Pal, ready: &crate::state::Ready) -> El {
    let body = col().key("lesson-body").w_full().grow(1.0).min_h(0.0);
    match ready.tab {
        Tab::SkillMap => body.child(skillmap::map(host, p)),
        Tab::Plan => body.child(plan::view(host, p)),
    }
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
        meter = meter.child(el().size(skillmap::SEG_W, skillmap::SEG_H).fill(p.border));
    }
    meter
}
