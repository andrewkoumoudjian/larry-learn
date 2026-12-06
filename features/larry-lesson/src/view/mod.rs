//! The lesson panel's frame: the objective header (title, phase badge, mode chip, overall
//! meter), the segmented header that switches views, and the body.
//!
//! The skill map is never absent (docs/larry/SOCRATIC.md §3.4): the Skill map tab draws it full
//! size, and the Plan and Reviews tabs keep it as a compact band under the header, so a level
//! change is visible whatever the learner is looking at.

pub mod evidence;
pub mod mastery;
pub mod plan;
pub mod reviews;
pub mod skillmap;

use opencode_ui::palette::Pal;
use opencode_ui::style::{UI, UI_MED, UI_SMALL};
use rune::{El, TextStyle, Transition, Tx, col, el, row, rule, text};
use rune_kit::{Badge, SegmentedControl};

use crate::host::{LessonHost, dispatch};
use crate::state::{LessonEvent, LessonPanelState, Tab};
use larry_library::Phase;

/// Small print: days, counts, the phase badge's word.
pub const TINY: TextStyle = TextStyle::new(10.5, 440.0).lh(13.0).tracking(-0.02);
/// A caption in the panel: "EVIDENCE", "MISCONCEPTIONS".
pub const CAPTION: TextStyle = TextStyle::new(10.0, 530.0).lh(12.0).tracking(0.06);
/// Tabular figures: percentages, `n/5`, due days.
pub const NUM: TextStyle = TextStyle::new(11.0, 530.0).lh(13.0).features("\"tnum\"");

/// The panel's inset from its pane edges, matching the panels strip's own 10 pt.
pub const PAD: f32 = 10.0;

/// The whole panel for `host`.
pub fn panel<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let mut frame = col()
        .key("lesson-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(p.bg_base)
        .child(header(host, p));
    if let LessonPanelState::Ready(ready) = host.lesson() {
        frame = frame.child(body(host, p, ready));
    } else {
        frame = frame.child(empty(host, p));
    }
    frame
}

fn header<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let objective = host.objective();
    let data = host.lesson().data();
    let phase = data.map_or(Phase::Diagnosing, |data| data.phase.clone());
    let mut head = col()
        .key("lesson-head")
        .w_full()
        .shrink_by(0.0)
        .px(PAD)
        .pt(9.0)
        .pb(7.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(objective.title.clone())
                        .key("lesson-title")
                        .font(UI_MED)
                        .color(p.text)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(phase_badge(p, phase)),
        );
    if let Some(data) = data {
        head = head
            .child(meta_row(p, &objective.mode, data))
            .child(overall_line(p, data.view.overall_percent));
    }
    head = head.child(tabs(host, p));
    head.child(rule(0.5, p.border))
}

/// Topic, the sitting's mode, the overall percentage and the target the plan aims at.
fn meta_row(p: &Pal, mode: &str, data: &crate::model::LessonData) -> El {
    row()
        .key("lesson-meta")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(data.view.topic.clone())
                .key("lesson-topic")
                .font(UI_SMALL)
                .color(p.muted)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(mode_chip(p, mode))
        .child(el().key("gap").grow(1.0))
        .child(
            text(format!("{}%", data.view.overall_percent))
                .font(NUM)
                .color(p.text),
        )
        .child(
            text(format!("target {}", data.view.target_level))
                .font(TINY)
                .color(p.faint),
        )
}

/// The overall level as a 2 pt line: the map's header bar, under the words.
fn overall_line(p: &Pal, percent: u32) -> El {
    el().key("lesson-overall")
        .w_full()
        .h(2.0)
        .radius(1.0)
        .fill(p.layer2)
        .child(
            el().key("lesson-overall-fill")
                .h_full()
                .w_frac((percent.min(100) as f32 / 100.0).max(0.0))
                .radius(1.0)
                .fill(p.accent),
        )
}

/// The phase chip: Diagnosing · Learning · Reviewing · Assessing · Mastered (and Paused).
fn phase_badge(p: &Pal, phase: Phase) -> El {
    let ink = match phase {
        Phase::Diagnosing => p.info,
        Phase::Learning => p.accent,
        Phase::Reviewing => p.warning,
        Phase::Assessing { .. } => p.accent,
        Phase::Mastered => p.success,
        Phase::Paused { .. } => p.muted,
    };
    row()
        .key("lesson-phase")
        .role("status")
        .label(format!("Phase: {}", phase.badge()))
        .h(16.0)
        .pl(5.0)
        .pr(6.0)
        .gap(5.0)
        .center_y()
        .radius(3.0)
        .fill(ink.alpha(if p.dark { 0.14 } else { 0.1 }))
        .child(el().key("dot").size(5.0, 5.0).radius(2.5).fill(ink))
        .child(text(phase.badge()).font(TINY).color(ink))
}

/// The sitting's mode, as the picker named it.
fn mode_chip(p: &Pal, mode: &str) -> El {
    let mode = if mode.trim().is_empty() {
        "Learn"
    } else {
        mode.trim()
    };
    text(mode.to_owned())
        .key("lesson-mode")
        .role("note")
        .label(format!("Mode: {mode}"))
        .font(TINY)
        .color(p.muted)
        .px(5.0)
        .h(16.0)
        .center()
        .radius(3.0)
        .fill(p.layer2)
}

/// The segmented header: Skill map · Plan · Reviews, with the due count on Reviews.
fn tabs<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let state = host.lesson();
    let selected = state.tab();
    let narrow = host.panel_width() < 320.0;
    let labels: Vec<&str> = Tab::ALL
        .iter()
        .map(|tab| {
            if narrow {
                tab.short_label()
            } else {
                tab.label()
            }
        })
        .collect();
    let due = state.data().map_or(0, |data| data.view.due.len());
    let mut control = SegmentedControl::new(&labels, Some(selected.index()))
        .as_tabs()
        .label("Lesson view")
        .width(None)
        .on_pick(move |s: &mut H, index: usize, _: &mut Tx| {
            if let Some(tab) = Tab::from_index(index) {
                dispatch(s, LessonEvent::SelectTab(tab));
            }
        });
    if due > 0 {
        control = control.trailing(
            Tab::Reviews.index(),
            Badge::new(due.to_string()).build(opencode_ui::palette::kit(p)),
        );
    }
    let control = control.build(opencode_ui::palette::kit(p));
    el().key("lesson-tabs").w_full().pt(1.0).child(control)
}

fn body<H: LessonHost + 'static>(host: &H, p: &Pal, ready: &crate::state::Ready) -> El {
    let body = col().key("lesson-body").w_full().grow(1.0).min_h(0.0);
    match ready.tab {
        Tab::SkillMap => body.child(skillmap::map(host, p)),
        Tab::Plan => body
            .child(compact_map(host, p, ready))
            .child(plan::view(host, p)),
        Tab::Reviews => body
            .child(compact_map(host, p, ready))
            .child(reviews::list(host, p)),
    }
}

/// The map kept in view under the header on the other tabs: the overall level and, unless a
/// question is open, the subskill the sitting is on.
///
/// It draws nothing while a question is on screen beyond the overall line: which subskill is
/// under test must not be cued (SOCRATIC.md §3.4).
fn compact_map<H: LessonHost + 'static>(_host: &H, p: &Pal, ready: &crate::state::Ready) -> El {
    let data = &ready.data;
    let focus = data
        .view
        .focus
        .as_deref()
        .filter(|_| !data.question_open)
        .and_then(|id| data.node(id));
    let mut band = row()
        .key("lesson-compact-map")
        .w_full()
        .shrink_by(0.0)
        .px(PAD)
        .pt(7.0)
        .pb(6.0)
        .gap(7.0)
        .center_y()
        .child(
            el().key("compact-track")
                .w(72.0)
                .h(3.0)
                .radius(1.5)
                .fill(p.layer2)
                .child(
                    el().key("compact-fill")
                        .h_full()
                        .w_frac(data.view.overall_percent.min(100) as f32 / 100.0)
                        .radius(1.5)
                        .fill(p.accent),
                ),
        )
        .children(focus.is_none().then(|| {
            text(format!("{}%", data.view.overall_percent))
                .font(NUM)
                .color(p.text)
        }));
    if let Some(node) = focus {
        band = band.child(text("·").font(TINY).color(p.faint));
        band = band.child(
            text(node.name.clone())
                .key("compact-focus")
                .font(UI_SMALL)
                .color(p.muted)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    }
    band
}

/// No map yet: placement builds it, so say that and nothing else.
fn empty<H: LessonHost + 'static>(_host: &H, p: &Pal) -> El {
    col()
        .key("lesson-empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAD + 6.0)
        .gap(10.0)
        .items_center()
        .justify_center()
        .child(ghost_meter(p))
        .child(
            text("Placement will build your skill map")
                .key("lesson-empty-title")
                .font(UI)
                .color(p.text)
                .align(rune::Align::Center),
        )
        .child(
            text("A few diagnostic questions place each subskill. Then you choose where to start.")
                .key("lesson-empty-body")
                .font(UI_SMALL)
                .color(p.muted)
                .align(rune::Align::Center)
                .wrap()
                .w_full()
                .max_w(268.0),
        )
        .transition(Transition::none())
}

/// Five empty segments, the map's shape before there is a map.
fn ghost_meter(p: &Pal) -> El {
    let mut meter = row().key("lesson-empty-meter").gap(3.0).center_y();
    for _ in 0..crate::model::LEVEL_MAX {
        meter = meter.child(el().size(13.0, 5.0).radius(2.5).fill(p.layer3));
    }
    meter
}
