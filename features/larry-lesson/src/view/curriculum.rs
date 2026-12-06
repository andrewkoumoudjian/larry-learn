//! The Curriculum tab: the whole course — its header, every unit of the curriculum map, every
//! objective with its plan — over the two markdown files the learner reads.
//!
//! It borrows the Lesson tab's pieces rather than inventing any: units are tree rows on the 28
//! rhythm (`opencode_ui::panel_chrome`), a unit's progress is the Lesson tab's own meter
//! (`opencode_ui::level_meter`), an objective's steps are the plan's marks
//! (`opencode_ui::plan_list`), sections are the panel's group titles, and the markdown is the
//! app's renderer ([`crate::view::markdown`]). One accent: the objective the subject opens on.
//!
//! [`step`] is this tab's own explicit machine: expansion is a set of row ids and nothing else, so
//! a row can only be open or closed and no flag can disagree with the set.

use larry_library::SourceTarget;
use opencode_ui::level_meter;
use opencode_ui::palette::Pal;
use opencode_ui::panel_chrome::ROW_H;
use opencode_ui::plan_list;
use opencode_ui::popover::MENU;
use opencode_ui::style::{INSTANT, UI, UI_MED, UI_SMALL};
use rune::{El, Tx, col, el, row, text};
use rune_theme_opencode::icons as ic;

use crate::curriculum::{CurriculumData, ObjectiveEntry, StepState, UnitRow, UnitStatus};
use crate::host::LessonHost;
use crate::knowledge::Reference;
use crate::state::Effects;
use crate::view::{PAD, ROW_INSET, markdown, section};

/// Between one unit and the next, and one objective and the next.
const GAP: f32 = 10.0;
/// A section's breath above it.
const SECTION_GAP: f32 = 16.0;
/// Below this pane width a row gives up its status words and keeps the meter.
const STATUS_W: f32 = 250.0;

/// What the tab is showing: nothing yet, or the course with the rows the learner has opened.
///
/// A state enum rather than a `data: Option<_>` beside a set of open rows: the empty tab has no
/// rows to have opened, so it carries none. `open` is the expansion itself — the ids of the rows
/// that are open — never a bool a second field could contradict.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CurriculumState {
    /// No curriculum on disk yet.
    #[default]
    Empty,
    /// The course is on disk; `open` holds the ids of the open rows.
    Ready(Box<Ready>),
}

/// The tab with a course to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ready {
    /// Everything the tab draws.
    pub data: CurriculumData,
    /// The open rows: an objective is open when `objective:<slug>` is here.
    pub open: Vec<String>,
}

impl CurriculumState {
    /// The tab with a course showing, its active objective's plan open.
    pub fn ready(data: CurriculumData) -> Self {
        let open = data
            .objectives
            .iter()
            .filter(|entry| entry.active)
            .map(|entry| row_id(&entry.slug))
            .collect();
        Self::Ready(Box::new(Ready { data, open }))
    }

    /// The course being shown, if there is one.
    pub fn data(&self) -> Option<&CurriculumData> {
        match self {
            Self::Empty => None,
            Self::Ready(ready) => Some(&ready.data),
        }
    }

    /// Whether `row` is open.
    pub fn is_open(&self, row: &str) -> bool {
        match self {
            Self::Empty => false,
            Self::Ready(ready) => ready.open.iter().any(|open| open == row),
        }
    }
}

/// A row's id: the objective's slug, prefixed so no other row can collide with it.
pub fn row_id(slug: &str) -> String {
    format!("objective:{slug}")
}

/// What the tab is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CurriculumEvent {
    /// The curriculum's files were read: `None` means there is no subject here.
    DataChanged { data: Option<CurriculumData> },
    /// An objective's row was pressed: open or close its plan.
    Toggle { row: String },
    /// A reference chip was pressed: open that place in the source viewer.
    OpenSource { target: SourceTarget },
}

/// The one transition: `(state, event) -> effects`.
pub fn step(state: &mut CurriculumState, event: CurriculumEvent) -> Effects {
    match event {
        CurriculumEvent::DataChanged { data } => data_changed(state, data),
        CurriculumEvent::Toggle { row } => toggle(state, &row),
        // The host's work, run by [`dispatch`]: a transition performs no I/O.
        CurriculumEvent::OpenSource { target: _ } => Effects::redraw(),
    }
}

/// Step the tab for `event`, and hand a press on a chip to the host.
pub fn dispatch<H: LessonHost + ?Sized>(host: &mut H, event: CurriculumEvent) -> Effects {
    if let CurriculumEvent::OpenSource { target } = &event {
        host.open_source(target.clone());
    }
    step(host.curriculum_mut(), event)
}

fn data_changed(state: &mut CurriculumState, data: Option<CurriculumData>) -> Effects {
    let previous = match state {
        CurriculumState::Empty => None,
        CurriculumState::Ready(ready) => Some(ready.clone()),
    };
    let changed = previous.as_ref().is_none_or(|ready| {
        data.as_ref().is_none_or(|data| ready.data != *data)
    });
    *state = match data {
        Some(data) => {
            // The open rows carry over: a level that moved must not close the plan being read.
            let mut next = CurriculumState::ready(data);
            if let (Some(before), CurriculumState::Ready(ready)) = (previous, &mut next)
                && !before.open.is_empty()
            {
                ready.open = before.open;
            }
            next
        }
        None => CurriculumState::Empty,
    };
    Effects { redraw: changed, ..Effects::NONE }
}

fn toggle(state: &mut CurriculumState, row: &str) -> Effects {
    let CurriculumState::Ready(ready) = state else {
        return Effects::NONE;
    };
    match ready.open.iter().position(|open| open == row) {
        Some(at) => {
            ready.open.remove(at);
        }
        None => ready.open.push(row.to_owned()),
    }
    Effects::redraw()
}

/// The whole tab for `host`.
pub fn view<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let panel = host.panel_width();
    let mut frame = col()
        .key("curriculum-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(p.bg_base);
    let state = host.curriculum();
    let data = state.data();
    frame = frame.child(header(p, data));
    let body = match data {
        Some(data) if !data.is_empty() => flow::<H>(p, state, data, panel),
        _ => empty(p),
    };
    frame.child(body)
}

/// The subject's name, then the one weak line the course gives: the next exam and the week, or —
/// before a course is written — how much of the map there is.
fn header(p: &Pal, data: Option<&CurriculumData>) -> El {
    let title = data
        .map(|data| data.title.trim())
        .filter(|title| !title.is_empty())
        .unwrap_or("Curriculum");
    let mut head = col()
        .key("curriculum-head")
        .w_full()
        .shrink_by(0.0)
        .px(PAD)
        .pt(12.0)
        .pb(6.0)
        .gap(4.0)
        .child(
            text(title.to_owned())
                .key("curriculum-title")
                .font(UI_MED)
                .color(p.text)
                .truncate(),
        );
    let subtitle = data
        .and_then(|data| course_line(data).or_else(|| map_line(data)))
        .or_else(|| (title != "Curriculum").then(|| "Curriculum".to_owned()));
    if let Some(line) = subtitle {
        head = head.child(
            text(line)
                .key("curriculum-meta")
                .font(UI_SMALL)
                .color(p.faint)
                .truncate(),
        );
    }
    head.child(rune::rule(0.5, p.border_muted))
}

/// `4 units · 3 objectives`, whichever parts the map has: the header's line when no course gives
/// one, so the tab always says what it is showing.
fn map_line(data: &CurriculumData) -> Option<String> {
    let mut parts = Vec::new();
    if !data.units.is_empty() {
        parts.push(format!("{} units", data.units.len()));
    }
    let objectives = data.objectives.len();
    match objectives {
        0 => {}
        1 => parts.push("1 objective".to_owned()),
        n => parts.push(format!("{n} objectives")),
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// `Midterm 1 · 12 days left · 150 min a week`, whichever parts the course gives.
fn course_line(data: &CurriculumData) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(exam) = &data.course.exam {
        parts.push(exam.line());
    }
    if let Some(minutes) = data.course.weekly_minutes {
        parts.push(format!("{minutes} min a week"));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The scrolling course: header chip, units, objectives, then the two documents.
fn flow<H: LessonHost + 'static>(p: &Pal, state: &CurriculumState, data: &CurriculumData, panel: f32) -> El {
    let mut content = col().key("curriculum-flow").w_full().px(ROW_INSET).pt(4.0).pb(20.0);
    if let Some(syllabus) = &data.course.syllabus {
        content = content.child(chips::<H>(p, std::slice::from_ref(syllabus)));
    }
    if !data.units.is_empty() {
        let secure = data
            .units
            .iter()
            .filter(|unit| unit.status == UnitStatus::Secure)
            .count();
        content = content
            .child(section(
                p,
                "curriculum-units-head",
                "Units",
                Some(format!("{secure} of {} secure", data.units.len())),
                SECTION_GAP,
            ))
            .child(units::<H>(p, data, panel));
    }
    if !data.objectives.is_empty() {
        let total = data.objectives.len();
        content = content
            .child(section(
                p,
                "curriculum-objectives-head",
                "Objectives",
                Some(if total == 1 {
                    "1 objective".to_owned()
                } else {
                    format!("{total} objectives")
                }),
                SECTION_GAP,
            ))
            .child(objectives::<H>(p, state, data));
    }
    if !data.subject_markdown.trim().is_empty() {
        content = content
            .child(section(p, "curriculum-outline-head", "Course outline", None, SECTION_GAP))
            .child(markdown::prose(p, &data.subject_markdown, text_width(panel)));
    }
    if !data.progress_markdown.trim().is_empty() {
        content = content
            .child(section(p, "curriculum-progress-head", "Progress", None, SECTION_GAP))
            .child(markdown::prose(p, &data.progress_markdown, text_width(panel)));
    }
    let viewport = col()
        .key("curriculum-scroll-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll_edge_fade(10.0);
    opencode_ui::scroller::scroller("curriculum-scroll")
        .bar(opencode_ui::scroller::Bar::Native)
        .build::<H>(p, viewport, content)
}

/// The reading column inside the pane's insets.
fn text_width(panel: f32) -> f32 {
    (panel - 2.0 * (ROW_INSET + 8.0)).max(160.0)
}

/// Every unit of the curriculum map, one row each.
fn units<H: LessonHost + 'static>(p: &Pal, data: &CurriculumData, panel: f32) -> El {
    let active = data.active_unit();
    let mut list = col().key("curriculum-units").w_full();
    for (index, unit) in data.units.iter().enumerate() {
        if index > 0 {
            list = list.child(el().key(format!("unit-gap-{index}")).h(GAP));
        }
        list = list.child(unit_row::<H>(p, unit, active == Some(unit.id.as_str()), panel));
    }
    list
}

/// One unit: its name and meter, then what it depends on, what it is for, how its use shows, and
/// the places in the materials that teach it.
fn unit_row<H: LessonHost + 'static>(p: &Pal, unit: &UnitRow, active: bool, panel: f32) -> El {
    let ink = if active { p.text } else { p.muted };
    let mut line = row()
        .key(format!("unit-{}", unit.id))
        .w_full()
        .h(ROW_H)
        .pl(8.0)
        .pr(8.0)
        .gap(8.0)
        .center_y();
    line = line.child(
        text(unit.unit.clone())
            .key("name")
            .font(if active { UI_MED } else { UI })
            .color(ink)
            .truncate()
            .grow(1.0)
            .shrink()
            .min_w(0.0),
    );
    if panel >= STATUS_W && unit.status != UnitStatus::NotStarted {
        line = line.child(
            text(unit.status.label())
                .key("status")
                .font(UI_SMALL)
                .color(p.faint)
                .shrink_by(0.0),
        );
    }
    line = line.child(level_meter::meter_compact(p, unit.level, unit.target));
    let mut block = col().key(format!("unit-block-{}", unit.id)).w_full().gap(2.0).child(line);
    for (key, value) in [
        ("after", depends(&unit.depends_on)),
        ("outcome", Some(unit.learner_outcome.clone())),
        ("evidence", Some(unit.evidence_of_use.clone())),
    ] {
        if let Some(value) = value.filter(|value| !value.trim().is_empty()) {
            block = block.child(line_in(p, key, value));
        }
    }
    if !unit.references.is_empty() {
        block = block.child(chips::<H>(p, &unit.references));
    }
    block
}

/// `after Unit 1 — Numbers`, or nothing when the unit depends on nothing.
fn depends(cell: &str) -> Option<String> {
    let cell = cell.trim();
    if cell.is_empty() || cell == "—" || cell == "-" {
        return None;
    }
    Some(format!("after {cell}"))
}

/// One quiet line under a unit's name.
fn line_in(p: &Pal, key: &str, value: String) -> El {
    text(value)
        .key(key)
        .font(UI_SMALL)
        .color(p.muted)
        .w_full()
        .pl(8.0)
        .pr(8.0)
}

/// Every objective, its phase and its plan, collapsible; the active one open to begin with.
fn objectives<H: LessonHost + 'static>(p: &Pal, state: &CurriculumState, data: &CurriculumData) -> El {
    let mut list = col().key("curriculum-objectives").w_full();
    for (index, entry) in data.objectives.iter().enumerate() {
        if index > 0 {
            list = list.child(el().key(format!("objective-gap-{index}")).h(GAP));
        }
        let id = row_id(&entry.slug);
        let open = state.is_open(&id);
        list = list
            .child(objective_row::<H>(p, entry, &id, open))
            .children(open.then(|| plan(p, entry)))
            .children(open.then(|| chips::<H>(p, &entry.references)));
    }
    list
}

/// An objective's heading row: a press opens or closes its steps.
fn objective_row<H: LessonHost + 'static>(p: &Pal, entry: &ObjectiveEntry, id: &str, open: bool) -> El {
    let glyph = if open { &ic::CHEVRON_DOWN } else { &ic::CHEVRON_RIGHT };
    let press = id.to_owned();
    let line = row()
        .key(format!("objective-{id}"))
        .role("button")
        .label(entry.title.clone())
        .w_full()
        .h(ROW_H)
        .pl(8.0)
        .pr(8.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .hover(p.hover)
        .hover_motion(INSTANT, INSTANT)
        .on_press_tx(move |s: &mut H, _: &mut Tx| {
            dispatch(s, CurriculumEvent::Toggle { row: press.clone() });
        })
        .child(rune::icon(glyph, 12.0).color(p.icon_muted))
        .child(
            text(entry.title.clone())
                .key("name")
                .font(if entry.active { UI_MED } else { UI })
                .color(if entry.active { p.text } else { p.muted })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    let trailing = match entry.progress().filter(|_| open) {
        Some(progress) => format!("{progress} · {}", entry.phase),
        None => entry.phase.clone(),
    };
    line.child(
        text(trailing)
            .key("phase")
            .font(UI_SMALL)
            .color(p.faint)
            .shrink_by(0.0),
    )
}

/// The objective's steps, as the Lesson tab draws the plan: a mark and a line per step.
fn plan(p: &Pal, entry: &ObjectiveEntry) -> El {
    if entry.steps.is_empty() {
        return text("Its plan is written once placement places the subskills")
            .key(format!("plan-empty-{}", entry.slug))
            .font(UI_SMALL)
            .color(p.faint)
            .w_full()
            .pl(MENU.label_x())
            .pr(8.0)
            .pb(2.0);
    }
    let mut list = col()
        .key(format!("plan-{}", entry.slug))
        .w_full()
        .pl(MENU.label_x() - ROW_INSET)
        .pb(2.0);
    for (index, step) in entry.steps.iter().enumerate() {
        let state = match step.state {
            StepState::Done => plan_list::Step::Done,
            StepState::Current => plan_list::Step::Current,
            StepState::Todo => plan_list::Step::Todo,
        };
        list = list.child(
            plan_list::row(
                format!("curriculum-step-{}-{index}", entry.slug),
                plan_list::mark(p, state),
                text(step.label.clone())
                    .key("label")
                    .font(plan_list::LABEL)
                    .color(plan_list::ink(p, state))
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
            .hover(p.hover)
            .radius(6.0),
        );
    }
    list
}

/// The chips under a row: `Short title §3.6 · p. 278`, quiet until hovered, one press to open.
fn chips<H: LessonHost + 'static>(p: &Pal, refs: &[Reference]) -> El {
    let mut line = row().key("refs").w_full().gap(6.0).wrap().pl(8.0).pr(8.0).pt(2.0).pb(4.0);
    for reference in refs {
        let target = reference.target.clone();
        line = line.child(
            row()
                .key(format!("ref-{}", reference.label))
                .role("button")
                .label(reference.label.clone())
                .help(format!("Open {}", reference.target.source))
                .h(20.0)
                .px(6.0)
                .gap(4.0)
                .center_y()
                .radius(4.0)
                .fill(p.hover)
                .on_press_tx(move |s: &mut H, _: &mut Tx| {
                    dispatch(
                        s,
                        CurriculumEvent::OpenSource {
                            target: target.clone(),
                        },
                    );
                })
                .child(
                    text(reference.label.clone())
                        .key("label")
                        .font(UI_SMALL)
                        .color(p.muted)
                        .truncate()
                        .max_w(220.0),
                ),
        );
    }
    line
}

/// No curriculum yet: the shape of one, and the one sentence that says what happens.
fn empty(p: &Pal) -> El {
    col()
        .key("curriculum-empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAD + 12.0)
        .gap(10.0)
        .items_center()
        .justify_center()
        .child(
            text("No curriculum yet")
                .key("curriculum-empty-title")
                .font(UI)
                .color(p.muted),
        )
        .child(
            text("Write the course map and the units appear here")
                .key("curriculum-empty-line")
                .font(UI_SMALL)
                .color(p.faint)
                .align(rune::Align::Center),
        )
}
