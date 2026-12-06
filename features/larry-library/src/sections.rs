//! The dashboard's sections, each the same shape: a `UI_MED` title and rows of the sidebar's
//! 28 pt rhythm (`opencode_ui::panel_chrome::tree_row`), never a card.
//!
//! One encoding per fact (DESIGN.md §3): a level is the five-segment meter in ink, a review due
//! is a weak note, a plan step is its mark, and progress is shown once — the skill map.

use larry_library::NodeState;
use opencode_ui::focus::FocusExt;
use opencode_ui::palette::Pal;
use rune::{El, Tx, col, el, icon, text};
use rune_theme_opencode::icons as ic;

use crate::host::LibraryHost;
use crate::machine::Event;
use crate::model::{ObjectiveView, SubjectView};
use crate::tokens::{UI_SMALL, heading, line_row, meter};

/// The objective's skill map: every subskill as a row, the one the tutor works on next in the
/// text ink, its level as the meter.
pub(crate) fn skill_map(p: &Pal, objective: Option<&ObjectiveView>) -> El {
    let mut rows = col().key("larry-skill-map").w_full().gap(2.0);
    match objective {
        Some(objective) if !objective.subskills.is_empty() => {
            for (at, subskill) in objective.subskills.iter().enumerate() {
                let focus = objective.focus.as_deref() == Some(subskill.name.as_str());
                rows = rows.child(
                    line_row(
                        p,
                        format!("subskill-{at}"),
                        None,
                        subskill.name.clone(),
                        if focus { p.text } else { p.muted },
                        subskill.due.then(|| "Review due".to_owned()),
                        Some(meter(subskill.level, p.text, p.layer3)),
                    )
                    .label(format!("{}, level {} of 5", subskill.name, subskill.level)),
                );
            }
        }
        _ => rows = rows.child(quiet(p, "No skill map yet")),
    }
    section(p, "larry-skill-map-section", "Skill map", rows)
}

/// The plan: its nodes in the order they run, with the todo list's marks
/// (`features/timeline-extras/src/todos.rs`): done faded with a check, the current step carrying
/// the accent bar, the rest plain.
pub(crate) fn plan(p: &Pal, objective: Option<&ObjectiveView>) -> El {
    let mut rows = col().key("larry-plan").w_full().gap(2.0);
    match objective {
        Some(objective) if !objective.plan.is_empty() => {
            for (at, step) in objective.plan.iter().enumerate() {
                let (lead, ink) = match step.state {
                    NodeState::Done => (check(p), p.faint),
                    NodeState::Current => (bar(p), p.text),
                    NodeState::Todo => (el().size(14.0, 14.0), p.muted),
                };
                rows = rows.child(
                    line_row(
                        p,
                        format!("step-{at}"),
                        Some(lead),
                        step.label.clone(),
                        ink,
                        None,
                        None,
                    )
                    .label(format!(
                        "{}: {}",
                        state_word(step.state),
                        step.label
                    )),
                );
            }
        }
        _ => rows = rows.child(quiet(p, "No plan yet")),
    }
    section(p, "larry-plan-section", "Plan", rows)
}

/// The curriculum map's units, each with the outcome it promises.
pub(crate) fn curriculum(p: &Pal, subject: &SubjectView) -> El {
    let mut rows = col().key("larry-curriculum").w_full().gap(2.0);
    if subject.units.is_empty() {
        rows = rows.child(quiet(p, "No curriculum map yet"));
    }
    for (at, unit) in subject.units.iter().enumerate() {
        rows = rows.child(line_row(
            p,
            format!("unit-{at}"),
            None,
            unit.unit.clone(),
            p.text,
            Some(unit.outcome.clone()),
            None,
        ));
    }
    section(p, "larry-curriculum-section", "Curriculum", rows)
}

/// The subject's sessions, newest first; pressing one opens its transcript.
pub(crate) fn sessions<H: LibraryHost + 'static>(p: &Pal, subject: &SubjectView) -> El {
    let mut rows = col().key("larry-sessions").w_full().gap(2.0);
    if subject.sessions.is_empty() {
        rows = rows.child(quiet(p, "No sessions yet"));
    }
    for session in &subject.sessions {
        let id = session.id.clone();
        rows = rows.child(
            line_row(
                p,
                format!("session-{}", session.id),
                None,
                session.title.clone(),
                p.text,
                Some(session.ago.clone()),
                None,
            )
            .role("button")
            .label(format!("{}, {}", session.title, session.ago))
            .focusable(true)
            .focus_inset(p)
            .cursor(rune::Cursor::Pointer)
            .on_press_tx(move |s: &mut H, _: &mut Tx| {
                s.post(Event::OpenSession {
                    session: id.clone(),
                })
            }),
        );
    }
    section(p, "larry-sessions-section", "Recent sessions", rows)
}

/// The objective's lesson records, newest first.
pub(crate) fn lessons(p: &Pal, objective: Option<&ObjectiveView>) -> El {
    let mut rows = col().key("larry-lessons").w_full().gap(2.0);
    match objective {
        Some(objective) if !objective.lessons.is_empty() => {
            for (at, lesson) in objective.lessons.iter().enumerate() {
                rows = rows.child(line_row(
                    p,
                    format!("lesson-{at}"),
                    None,
                    lesson.title.clone(),
                    p.text,
                    Some(lesson.ago.clone()),
                    None,
                ));
            }
        }
        _ => rows = rows.child(quiet(p, "No lessons yet")),
    }
    section(p, "larry-lessons-section", "Lessons", rows)
}

/// A section: its title, then its rows 6 below, on one left edge.
fn section(p: &Pal, key: &str, title: &str, rows: El) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .child(heading(p, title))
        .child(rows.mt(6.0))
}

/// What a section says when it has nothing: one weak line, no empty box.
fn quiet(p: &Pal, words: &str) -> El {
    text(words.to_owned())
        .font(UI_SMALL)
        .color(p.faint)
        .pl(8.0)
        .py(4.0)
}

/// A done step's mark: the todo list's check (`timeline-extras/src/todos.rs` filled glyph) at
/// the 14 the row's lead leaves it.
fn check(p: &Pal) -> El {
    el().size(14.0, 14.0)
        .center()
        .child(icon(&ic::CHECK, 14.0).color(p.icon_faint))
}

/// The current step's mark: the accent bar `session-view` draws at a changed range's edge
/// (`crates/session-view/src/compaction.rs:226`, `w(2.0).radius(2.0)`), 2 by 12.
fn bar(p: &Pal) -> El {
    el().size(14.0, 14.0)
        .center()
        .child(el().size(2.0, 12.0).radius(2.0).fill(p.text))
}

/// A plan step's state, for the row's accessible label.
fn state_word(state: NodeState) -> &'static str {
    match state {
        NodeState::Done => "Done",
        NodeState::Current => "Now",
        NodeState::Todo => "To do",
    }
}
