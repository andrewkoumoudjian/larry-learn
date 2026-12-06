//! A subject's dashboard: the way back and the three actions in the page's 48 pt strip, the
//! subject in the panel's title ink, its objectives as the panel's selected rows, then the
//! sections of the objective it is on.
//!
//! No pills, no badges and no cards: every part is a row of `opencode_ui::panel_chrome`'s rhythm,
//! so the page reads as the lesson panel's sibling (DESIGN.md §1).

use opencode_ui::focus::FocusExt;
use opencode_ui::palette::{Pal, kit};
use opencode_ui::style::{INSTANT, UI};
use rune::{Color, El, Tx, col, el, row, spacer, text};
use rune_kit::ButtonVariant;
use rune_theme_opencode::icons as ic;

use crate::host::LibraryHost;
use crate::machine::Event;
use crate::model::{ObjectiveView, SubjectView};
use crate::tokens::{H2, ROW_RADIUS, SUBJECT_MAX, UI_MED, UI_SMALL, page};

/// The dashboard: its strip, then the objective's sections.
pub(crate) fn view<H: LibraryHost + 'static>(host: &H, p: &Pal, view: [f32; 2]) -> El {
    let Some(subject) = host.state().subject_view().cloned() else {
        return page("larry-subject", p, view[1]);
    };
    let objective = host.state().objective_view().cloned();
    page("larry-subject", p, view[1])
        .child(strip::<H>(p, &subject, objective.as_ref()))
        .child(
            col()
                .key("larry-subject-column")
                .w_full()
                .px(24.0)
                .items_center()
                .child(
                    col()
                        .key("larry-subject-content")
                        .w_full()
                        .max_w(SUBJECT_MAX)
                        .mt(12.0)
                        .child(text(subject.title.clone()).font(H2).color(p.text).pl(8.0))
                        // No extra inset: a chip's own 8 pt padding puts its label on the same
                        // edge as every row's text.
                        .child(objectives::<H>(host, p, &subject).mt(10.0))
                        .children(objective.as_ref().map(|objective| goal(p, objective)))
                        .child(body::<H>(p, &subject, objective.as_ref())),
                ),
        )
        .child(el().key("larry-subject-below").grow(1.0))
}

/// The objective's sections, 24 apart, on one left edge.
fn body<H: LibraryHost + 'static>(
    p: &Pal,
    subject: &SubjectView,
    objective: Option<&ObjectiveView>,
) -> El {
    col()
        .key("larry-subject-body")
        .w_full()
        .gap(24.0)
        .mt(20.0)
        .child(crate::sections::skill_map(p, objective))
        .child(crate::sections::plan(p, objective))
        .child(crate::sections::curriculum(p, subject))
        .child(crate::sections::sessions::<H>(p, subject))
        .child(crate::sections::lessons(p, objective))
}

/// The 48 pt strip: the way back, then Review due, Practice and the page's one accent, Start
/// session.
fn strip<H: LibraryHost + 'static>(
    p: &Pal,
    subject: &SubjectView,
    objective: Option<&ObjectiveView>,
) -> El {
    let _ = subject;
    let mut actions = row().key("larry-subject-actions").center_y().gap(8.0);
    let due = objective.map_or(0, |objective| objective.due);
    if due > 0 {
        actions = actions.child(
            crate::action(
                "Review due",
                &ic::OUTLINE_ROTATE_CLOCKWISE,
                ButtonVariant::Ghost,
            )
            .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::ReviewDue))
            .build(kit(p))
            .key("larry-review"),
        );
    }
    actions = actions
        .child(
            crate::action("Practice", &ic::FLASK, ButtonVariant::Ghost)
                .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::Practice))
                .build(kit(p))
                .key("larry-practice"),
        )
        .children(objective.is_some().then(|| {
            crate::action("Start session", &ic::ARROW_RIGHT, ButtonVariant::Submit)
                .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::StartSession))
                .build(kit(p))
                .key("larry-start")
        }));
    row()
        .key("larry-subject-strip")
        .w_full()
        .h(48.0)
        .pl(16.0)
        .pr(16.0)
        .center_y()
        .gap(8.0)
        .child(
            crate::action("Library", &ic::ARROW_LEFT, ButtonVariant::GhostMuted)
                .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::BackToLibrary))
                .build(kit(p))
                .key("larry-back"),
        )
        .child(spacer())
        .child(actions)
}

/// The subject's objectives as the panel's selected rows: 24 tall, 6 pt corners, on `pressed`
/// while current, with New objective at the end.
fn objectives<H: LibraryHost + 'static>(host: &H, p: &Pal, subject: &SubjectView) -> El {
    let active = host.state().objective_view().map(|o| o.slug.clone());
    let mut strip = row()
        .key("larry-objectives")
        .w_full()
        .flex_wrap()
        .gap(2.0)
        .center_y();
    for objective in &subject.objectives {
        let on = active.as_deref() == Some(objective.slug.as_str());
        let slug = objective.slug.clone();
        strip = strip.child(
            row()
                .key(format!("objective-{}", objective.slug))
                .h(24.0)
                .px(8.0)
                .radius(ROW_RADIUS)
                .center_y()
                .fill(if on { p.pressed } else { Color::TRANSPARENT })
                .hover(if on { p.pressed } else { p.hover })
                .hover_motion(INSTANT, INSTANT)
                .focus_inset(p)
                .focusable(true)
                .role("tab")
                .checked(on)
                .label(objective.title.clone())
                .child(
                    text(objective.title.clone())
                        .font(if on { UI_MED } else { UI })
                        .color(if on { p.text } else { p.muted }),
                )
                .on_press_tx(move |s: &mut H, _: &mut Tx| {
                    s.post(Event::SelectObjective { slug: slug.clone() })
                }),
        );
    }
    if subject.objectives.is_empty() {
        strip = strip.child(
            text("No objectives yet".to_owned())
                .font(UI_SMALL)
                .color(p.faint),
        );
    }
    strip.child(
        crate::action("New objective", &ic::PLUS, ButtonVariant::GhostMuted)
            .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::NewObjective))
            .build(kit(p))
            .key("larry-new-objective"),
    )
}

/// What the objective wants to be able to do, one quiet line under the tabs.
fn goal(p: &Pal, objective: &ObjectiveView) -> El {
    text(objective.goal.clone())
        .key("larry-subject-goal")
        .font(UI_SMALL)
        .color(p.muted)
        .wrap()
        .max_w(640.0)
        .mt(8.0)
        .pl(8.0)
}
