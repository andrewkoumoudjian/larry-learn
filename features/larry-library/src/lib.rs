//! Larry Learn's library surface: the library home and a subject's dashboard, built on the rune
//! surfaces DESIGN.md §1 names — the new-session page (`apps/desktop/src/shell/view/draft.rs`)
//! and its Home, the sidebar's session row, and the file panel's 28 pt rows — so they read as
//! part of OpenCode.
//!
//! ```text
//! Library home ── subject row ──► Subject dashboard
//!   │  New subject (dialog)         objectives · skill map · plan
//!   └  Learner profile             curriculum · sessions · lessons
//! ```
//!
//! **State** is one explicit machine ([`LibraryViewState`], [`step`], [`Effect`]): a page, the
//! snapshot it was read from, and the dialog over it. Clicks post [`Event`]s from
//! [`LibraryHost::post`], which steps the machine and forwards the intents it asks for.
//!
//! **Data** is read once per change by [`Snapshot::load`], placed on the shelf by the host when its
//! fingerprint moves, so a frame draws from memory.
//!
//! **Boundary** is [`LibraryHost`], object-safe: the shell supplies the [`larry_library::Library`],
//! its fingerprint, a clock and the machine's state, and receives [`Intent`]s (open a subject,
//! create one, start a session, open a transcript, review, practice).
//!
//! Rendering a page: [`page`], which draws the page frame, the current page and any dialog over it.
//! `apps/desktop` mounts it inside its content area; `examples/library_shots.rs` renders it headless.

#![forbid(unsafe_code)]

use opencode_ui::palette::Pal;
use rune::{El, Icon, col};
use rune_kit::{Button, ButtonVariant};

mod agents;
mod dashboard;
mod dialog;
mod home;
mod host;
mod machine;
mod model;
mod sections;
mod tokens;

pub use host::{AgentRow, Intent, LibraryHost};
pub use machine::{Dialog, Effect, Event, LibraryViewState, NewSubject, poll, step};
pub use model::{
    Clock, LessonView, ObjectiveView, PlanStep, SessionView, Snapshot, SubjectView, SubskillView,
    UnitView,
};

use tokens::PAGE_MAX;

/// The library surface, one frame: the page frame, the page the machine is on, and the dialog
/// over it. `view` is the content area's size in zoomed points.
pub fn page<H: LibraryHost + 'static>(host: &H, p: &Pal, view: [f32; 2]) -> El {
    let body = match host.state() {
        LibraryViewState::Loading => col().w_full(),
        LibraryViewState::Home { .. } => home::view(host, p, view),
        LibraryViewState::Subject { .. } => dashboard::view(host, p, view),
    };
    let content = col().key("larry-content").w_full().child(body);
    let viewport = col()
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .clip_soft(0.0)
        .focusable(true)
        .tab_index(-1)
        .role("region")
        .label_static("Larry library")
        .no_focus_ring();
    let scroller = opencode_ui::scroller::scroller("larry-page")
        .bar(opencode_ui::scroller::Bar::Native)
        .build::<H>(p, viewport, content);
    col()
        .key("larry-library")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(p.bg_base)
        .child(scroller)
        .children(dialog::overlay(host, p, view))
}

/// The library home on its own: the mark, the greeting, the one primary action and a row per
/// subject, as the new-session page composes them.
pub fn home<H: LibraryHost + 'static>(host: &H, p: &Pal, view: [f32; 2]) -> El {
    home::view(host, p, view)
}

/// A subject's dashboard on its own: its objectives, then the skill map, plan, curriculum,
/// sessions and lessons of the one it is on.
pub fn subject<H: LibraryHost + 'static>(host: &H, p: &Pal, view: [f32; 2]) -> El {
    dashboard::view(host, p, view)
}

/// The dialog over the page, as a shell's overlay layer draws it (empty when none is open).
pub fn overlays<H: LibraryHost + 'static>(host: &H, p: &Pal, view: [f32; 2]) -> Vec<El> {
    dialog::overlay(host, p, view)
}

/// The width the page's column is centred in, for a shell that has to reserve the scroller's
/// gutter itself.
pub fn page_width(view: [f32; 2]) -> f32 {
    view[0].min(PAGE_MAX)
}

/// A page action: Desktop's `button-v2` at 28 tall with a leading icon, in `variant` — `Primary`
/// for the page's one accent, `Ghost`/`GhostMuted` for the levers beside it. Attach the handler,
/// then `.build(opencode_ui::palette::kit(p))` and `.key(..)`.
pub(crate) fn action(
    label: impl Into<String>,
    glyph: &'static Icon,
    variant: ButtonVariant,
) -> Button {
    opencode_ui::widgets::button(label, variant).icon(glyph)
}
