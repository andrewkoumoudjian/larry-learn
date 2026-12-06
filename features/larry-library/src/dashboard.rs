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

/// The dashboard: its strip, then the objective's sections — or, on a subject the tutor has not
/// started, the one card that says what the first session will do.
pub(crate) fn view<H: LibraryHost + 'static>(host: &H, p: &Pal, view: [f32; 2]) -> El {
    let Some(subject) = host.state().subject_view().cloned() else {
        return page("larry-subject", p, view[1]);
    };
    let objective = host.state().objective_view().cloned();
    let fresh = first_run(&subject, objective.as_ref());
    let mut content = col()
        .key("larry-subject-content")
        .w_full()
        .max_w(SUBJECT_MAX)
        .mt(12.0)
        .child(text(subject.title.clone()).font(H2).color(p.text).pl(8.0))
        // The tutor is the subject's own setting rather than a step of the page: it sits under the
        // title, quiet, instead of holding a row of its own between the objectives and the work.
        .child(tutor::<H>(host, p, &subject))
        // No extra inset: a chip's own 8 pt padding puts its label on the same
        // edge as every row's text.
        .child(objectives::<H>(host, p, &subject).mt(10.0));
    content = match objective.as_ref() {
        Some(objective) if !fresh => content.children(Some(goal(p, objective))),
        _ => content,
    };
    content = content.child(if fresh {
        first_run_card::<H>(p, &subject)
    } else {
        body::<H>(p, &subject, objective.as_ref())
    });
    page("larry-subject", p, view[1])
        .child(strip::<H>(p, &subject, objective.as_ref()))
        .child(
            col()
                .key("larry-subject-column")
                .w_full()
                .px(24.0)
                .pb(40.0)
                .items_center()
                .child(content.child(archive::<H>(p))),
        )
        .child(el().key("larry-subject-below").grow(1.0))
}

/// Whether the subject is still untouched: no curriculum, no session, and nothing mapped for the
/// objective it would open on. Everything the sections would draw is a placeholder in that case, so
/// the page says one thing instead of five.
fn first_run(subject: &SubjectView, objective: Option<&ObjectiveView>) -> bool {
    if !subject.sessions.is_empty() || !subject.units.is_empty() {
        return false;
    }
    match objective {
        None => true,
        Some(objective) => {
            objective.subskills.is_empty()
                && objective.plan.is_empty()
                && objective.lessons.is_empty()
        }
    }
}

/// The first-run card: what the first session does, the course folder it will survey, and the one
/// thing to do (DESIGN.md §6: an empty state is one sentence and one action).
fn first_run_card<H: LibraryHost + 'static>(p: &Pal, subject: &SubjectView) -> El {
    let folder = subject
        .folder
        .as_deref()
        .map(str::trim)
        .filter(|folder| !folder.is_empty());
    let mut card = col()
        .key("larry-first-run")
        .w_full()
        .mt(20.0)
        .pl(8.0)
        .pr(8.0)
        .gap(6.0)
        .child(
            text("Nothing here yet. The first session builds your skill map, plan and curriculum."
                .to_owned())
            .font(UI)
            .color(p.muted)
            .wrap(),
        );
    if let Some(folder) = folder {
        card = card.child(
            row()
                .key("larry-first-run-folder")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text("Course folder".to_owned())
                        .font(UI_SMALL)
                        .color(p.faint),
                )
                .child(
                    text(folder.to_owned())
                        .font(UI_SMALL)
                        .color(p.muted)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }
    card.child(
        row()
            .key("larry-first-run-cta")
            .w_full()
            .mt(6.0)
            .child(
                crate::action(
                    "Start your first session",
                    &ic::ARROW_RIGHT,
                    ButtonVariant::Contrast,
                )
                .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::StartSession))
                .build(kit(p))
                .key("larry-first-run-start"),
            ),
    )
    .child(
        text(
            match folder {
                Some(_) => "Your tutor surveys the course folder and builds your plan.",
                None => "Your tutor asks about the course, then builds your plan.",
            }
            .to_owned(),
        )
        .key("larry-first-run-hint")
        .font(UI_SMALL)
        .color(p.faint)
        .w_full()
        .wrap(),
    )
}

/// Archiving is the one destructive lever the dashboard has, so it sits at the end of the page as
/// a ghost: out of the list, still on disk (`docs/larry/LIBRARY_FORMAT.md`).
fn archive<H: LibraryHost + 'static>(p: &Pal) -> El {
    row()
        .key("larry-subject-footer")
        .w_full()
        .center_y()
        .mt(24.0)
        .pl(8.0)
        .child(
            crate::action("Archive subject", &ic::ARCHIVE, ButtonVariant::GhostMuted)
                .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::ArchiveSubject))
                .build(kit(p))
                .key("larry-archive"),
        )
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
    // A learner who used LearnHarness or codex-learn brings their record in here, once per subject.
    actions = actions.child(
        crate::action(
            "Import progress…",
            &ic::DOWNLOAD,
            ButtonVariant::GhostMuted,
        )
        .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::ImportProgress))
        .build(kit(p))
        .key("larry-import"),
    );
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
        .child(
            crate::action("Start session", &ic::ARROW_RIGHT, ButtonVariant::Contrast)
                .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::StartSession))
                .build(kit(p))
                .key("larry-start"),
        );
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

/// The subject's tutor agent, switchable in place: a new session starts with the one picked. It
/// sits under the title as the subject's own setting, so it never stands between the learner and
/// the work the page is about.
fn tutor<H: LibraryHost + 'static>(host: &H, p: &Pal, subject: &SubjectView) -> El {
    row()
        .key("larry-subject-tutor")
        .w_full()
        .mt(8.0)
        .pl(8.0)
        .gap(8.0)
        .center_y()
        .child(text("Tutor".to_owned()).font(UI_SMALL).color(p.faint))
        .child(crate::agents::picker::<H>(
            "larry-tutor",
            p,
            &host.agents(),
            host.subject_agent(Some(&subject.slug)).as_deref(),
            |agent| Event::SetAgent { agent },
        ))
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
