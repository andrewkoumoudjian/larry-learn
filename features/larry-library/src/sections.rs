//! The dashboard's sections, each the same shape: a `UI_MED` title and rows borrowed from the
//! surfaces DESIGN.md §1 names — the lesson panel's own subskill row for the skill map,
//! `opencode_ui::plan_list` for a plan step (the panel and the timeline todos draw it the same
//! way), the sidebar's session row for a session.
//!
//! One encoding per fact (DESIGN.md §3): a level is `opencode_ui::level_meter`, a review due is
//! weak text just before that meter, and progress is shown once — the skill map.

use larry_library::NodeState;
use opencode_ui::focus::FocusExt;
use opencode_ui::level_meter;
use opencode_ui::palette::Pal;
use opencode_ui::plan_list::{self, Step};
use opencode_ui::style::{INSTANT, UI, UI_SMALL};
use rune::{El, Tx, col, el, row, text};

use crate::host::LibraryHost;
use crate::machine::Event;
use crate::model::{ObjectiveView, SubjectView};
use crate::tokens::{ROW_H, ROW_PAD, ROW_RADIUS, heading, line_row};

/// The objective's skill map, on the lesson panel's own subskill row
/// (`features/larry-lesson/src/view/skillmap.rs::skill_row`): 28 tall, 6 pt corners, the focus
/// marked by the 2 pt accent rail at the row's start and the name in `text_strong` — never by a
/// fill — then the due note weak and the level's meter at the end.
pub(crate) fn skill_map(p: &Pal, objective: Option<&ObjectiveView>) -> El {
    let mut rows = col().key("larry-skill-map").w_full().gap(2.0);
    match objective {
        Some(objective) if !objective.subskills.is_empty() => {
            for (at, subskill) in objective.subskills.iter().enumerate() {
                let focus = objective.focus.as_deref() == Some(subskill.name.as_str());
                let mut line = row()
                    .key(format!("subskill-{at}"))
                    .w_full()
                    .h(ROW_H)
                    .pl(ROW_PAD)
                    .pr(ROW_PAD)
                    .gap(8.0)
                    .center_y()
                    .radius(ROW_RADIUS)
                    .hover(p.hover)
                    .hover_motion(INSTANT, INSTANT)
                    .label(format!("{}, level {} of 5", subskill.name, subskill.level));
                if focus {
                    // The lesson panel's focus rail: 2 by 16 at the row's inline start, a sixth of
                    // the row down (`skill_row`'s `(ROW_H - 16.0) * 0.5`).
                    line = line.child(
                        el().key("focus")
                            .absolute(0.0, (ROW_H - 16.0) * 0.5)
                            .w(2.0)
                            .h(16.0)
                            .fill(p.accent),
                    );
                }
                line = line.child(
                    text(subskill.name.clone())
                        .key("name")
                        .font(UI)
                        .color(if focus { p.text } else { p.muted })
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                );
                if subskill.due {
                    line = line.child(
                        text("Review due".to_owned())
                            .key("review")
                            .font(UI_SMALL)
                            .color(p.faint)
                            .shrink_by(0.0),
                    );
                }
                rows = rows.child(line.child(level_meter::meter(p, subskill.level, 5)));
            }
        }
        _ => rows = rows.child(quiet(p, "No skill map yet")),
    }
    section(p, "larry-skill-map-section", "Skill map", rows)
}

/// The plan on `opencode_ui::plan_list`: the todo list's mark, the step's words, and `after X`
/// when the prerequisite is not the row above (`features/larry-lesson/src/view/plan.rs`).
pub(crate) fn plan(p: &Pal, objective: Option<&ObjectiveView>) -> El {
    let mut rows = col().key("larry-plan").w_full();
    match objective {
        Some(objective) if !objective.plan.is_empty() => {
            for (at, step) in objective.plan.iter().enumerate() {
                let state = match step.state {
                    NodeState::Done => Step::Done,
                    NodeState::Current => Step::Current,
                    NodeState::Todo => Step::Todo,
                };
                let words = col()
                    .key("words")
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .child(
                        text(step.label.clone())
                            .key("label")
                            .font(plan_list::LABEL)
                            .color(plan_list::ink(p, state))
                            .truncate()
                            .w_full(),
                    )
                    .children(step.after.clone().map(|after| {
                        text(format!("after {after}"))
                            .key("after")
                            .font(UI_SMALL)
                            .color(p.faint)
                            .truncate()
                            .w_full()
                    }));
                // The tree row's corners (`panel_chrome::tree_row`), as the lesson panel's plan
                // has them.
                rows = rows.child(
                    plan_list::row(format!("step-{at}"), plan_list::mark(p, state), words)
                        .hover(p.hover)
                        .radius(6.0)
                        .label(format!("{}: {}", state_word(step.state), step.label)),
                );
            }
        }
        _ => rows = rows.child(quiet(p, "No plan yet")),
    }
    let done = objective.map_or(0, |objective| objective.done());
    let total = objective.map_or(0, |objective| objective.plan.len());
    let note = (total > 0).then(|| format!("{done} of {total} done"));
    section_with(p, "larry-plan-section", "Plan", note, rows)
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
    section_with(p, key, title, None, rows)
}

/// A section whose title carries its own accounting at the end, as the lesson panel's plan does
/// (`2 of 8 done`, `features/larry-lesson/src/view/plan.rs::progress`).
fn section_with(p: &Pal, key: &str, title: &str, note: Option<String>, rows: El) -> El {
    let mut head = row()
        .key("head")
        .w_full()
        .center_y()
        .gap(8.0)
        .child(heading(p, title));
    if let Some(note) = note {
        head = head
            .child(el().grow(1.0))
            .child(text(note).font(UI_SMALL).color(p.faint).pr(8.0));
    }
    col()
        .key(key.to_owned())
        .w_full()
        .child(head)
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

/// A plan step's state, for the row's accessible label.
fn state_word(state: NodeState) -> &'static str {
    match state {
        NodeState::Done => "Done",
        NodeState::Current => "Now",
        NodeState::Todo => "To do",
    }
}
