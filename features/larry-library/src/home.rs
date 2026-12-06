//! The library home, on the new-session page's rhythm (`apps/desktop/src/shell/view/draft.rs`):
//! the mark a quarter of the way down, one quiet line under it, the one accent of the page, then
//! the subjects as the sidebar's session rows.
//!
//! Nothing here is a card, a pill or a badge: a subject is a 28 pt row whose weak note says what
//! it owes today, and whose five segments answer a level at a glance (DESIGN.md §2-§3).

use opencode_ui::focus::FocusExt;
use opencode_ui::level_meter;
use opencode_ui::palette::{Pal, kit};
use rune::{El, Tx, col, el, row, spacer, text};
use rune_kit::ButtonVariant;
use rune_theme_opencode::icons as ic;

use crate::host::LibraryHost;
use crate::machine::Event;
use crate::model::{Snapshot, SubjectView};
use crate::tokens::{H2, PAGE_MAX, UI_SMALL, line_row, mark, page, segments};

/// The home page: its header, the mark and greeting, the primary action, then the subjects.
pub(crate) fn view<H: LibraryHost + 'static>(host: &H, p: &Pal, view: [f32; 2]) -> El {
    let width = view[0];
    let snapshot = host
        .state()
        .snapshot()
        .cloned()
        .unwrap_or_else(Snapshot::empty);
    let page = page("larry-home", p, view[1]).child(header::<H>(p));
    if snapshot.subjects.is_empty() {
        return page.child(
            col()
                .key("larry-home-empty-body")
                .w_full()
                .grow(1.0)
                .justify_center()
                .items_center()
                .child(empty::<H>(p, width)),
        );
    }
    let mut subjects = col().key("larry-subjects").w_full().gap(2.0);
    for subject in snapshot.subjects.iter() {
        subjects = subjects.child(subject_row::<H>(p, subject));
    }
    // The mark, the greeting and the one action are centred in the column, as the new-session
    // page centres its wordmark (`draft.rs:40-44`); the subjects below are rows on the column's
    // left edge.
    let content = col()
        .key("larry-home-content")
        .w_full()
        .max_w(PAGE_MAX)
        .child(mark(p, width))
        .child(
            text("Welcome back".to_owned())
                .key("larry-greeting")
                .font(H2)
                .color(p.muted)
                .w_full()
                .align(rune::Align::Center)
                .mt(20.0),
        )
        .child(
            row()
                .key("larry-continue-row")
                .w_full()
                .justify_center()
                .mt(20.0)
                .child(continue_button::<H>(p, &snapshot)),
        )
        .child(subjects.mt(28.0))
        .child(
            row()
                .key("larry-home-footer")
                .w_full()
                .center_y()
                .gap(8.0)
                .mt(12.0)
                .child(
                    crate::action("New subject", &ic::PLUS, ButtonVariant::GhostMuted)
                        .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::BeginNewSubject))
                        .build(kit(p))
                        .key("larry-new-subject"),
                ),
        );
    // The mark sits a quarter of the way down, where the new-session page puts its wordmark
    // (`draft.rs:69`, `0.25375` of the panel under the 48 pt header).
    let above = (0.25375 * view[1] - 48.0).max(24.0);
    page.child(el().key("larry-home-above").h(above))
        .child(
            col()
                .key("larry-home-column")
                .w_full()
                .px(24.0)
                .items_center()
                .child(content),
        )
        .child(el().key("larry-home-below").grow(1.0))
}

/// The 48 pt strip the new-session page opens with (`draft.rs:93`), carrying the one entry point
/// the page keeps at its end.
fn header<H: LibraryHost + 'static>(p: &Pal) -> El {
    row()
        .key("larry-home-header")
        .w_full()
        .h(48.0)
        .pl(24.0)
        .pr(16.0)
        .center_y()
        .child(spacer())
        .child(
            crate::action("Learner profile", &ic::BRAIN, ButtonVariant::GhostMuted)
                .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::OpenLearnerProfile))
                .build(kit(p))
                .key("larry-profile"),
        )
}

/// The page's one accent: the subject to carry on with — the one owing a review, else the one
/// worked on last, else the first.
fn continue_button<H: LibraryHost + 'static>(p: &Pal, snapshot: &Snapshot) -> El {
    let Some(subject) = snapshot
        .subjects
        .iter()
        .find(|subject| subject.due() > 0)
        .or_else(|| {
            snapshot
                .subjects
                .iter()
                .find(|s| s.last_session().is_some())
        })
        .or_else(|| snapshot.subjects.first())
    else {
        return el().size(0.0, 0.0);
    };
    let slug = subject.slug.clone();
    let objective = subject.active_objective().map(|o| o.slug.clone());
    let label = format!("Continue {}", subject.title);
    let button = crate::action(&label, &ic::ARROW_RIGHT, ButtonVariant::Contrast);
    let button = match objective {
        Some(objective) => button.on_press_tx(move |s: &mut H, _: &mut Tx| {
            s.intent(crate::Intent::StartSession {
                subject: slug.clone(),
                objective: objective.clone(),
            });
        }),
        None => button.on_press_tx(move |s: &mut H, _: &mut Tx| {
            s.post(Event::OpenSubject { slug: slug.clone() });
        }),
    };
    button.build(kit(p)).key("larry-continue")
}

/// What a subject's row says under its name: what it owes today, else what comes next.
fn note(subject: &SubjectView) -> Option<String> {
    let objective = subject.active_objective()?;
    if let Some(due) = objective.subskills.iter().find(|subskill| subskill.due) {
        return Some(format!("Review due · {}", due.name));
    }
    objective
        .focus
        .as_ref()
        .map(|focus| format!("Next: {focus}"))
}

/// A subject as a session row: its name, the weak note of what it owes today, and its overall
/// level as five segments of ink. Pressing it opens the subject.
fn subject_row<H: LibraryHost + 'static>(p: &Pal, subject: &SubjectView) -> El {
    let slug = subject.slug.clone();
    let title = subject.title.clone();
    line_row(
        p,
        format!("subject-{}", subject.slug),
        None,
        subject.title.clone(),
        p.text,
        note(subject),
        Some(level_meter::meter(p, segments(subject.mastery()), 5)),
    )
    .role("button")
    .label(title)
    .focusable(true)
    .focus_inset(p)
    .on_press_tx(move |s: &mut H, _: &mut Tx| s.post(Event::OpenSubject { slug: slug.clone() }))
}

/// A fresh library: the mark, one sentence, one action, centred.
fn empty<H: LibraryHost + 'static>(p: &Pal, width: f32) -> El {
    col()
        .key("larry-empty")
        .items_center()
        .child(mark(p, width))
        .child(
            text("No subjects yet".to_owned())
                .font(H2)
                .color(p.muted)
                .mt(14.0),
        )
        .child(
            text("A subject is one class or project.".to_owned())
                .font(UI_SMALL)
                .color(p.faint)
                .wrap()
                .align(rune::Align::Center)
                .max_w(width.clamp(280.0, 380.0))
                .mt(6.0),
        )
        .child(
            crate::action("Add a subject", &ic::PLUS, ButtonVariant::Contrast)
                .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::BeginNewSubject))
                .build(kit(p))
                .key("larry-empty-add")
                .mt(16.0),
        )
}
