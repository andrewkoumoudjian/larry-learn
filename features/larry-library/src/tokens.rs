//! The pieces both library pages are built from, borrowed from the rune surfaces DESIGN.md §1
//! names: the new-session page's frame (`apps/desktop/src/shell/view/draft.rs`), the sidebar's
//! session row (`apps/desktop/src/shell/view/sidebar/rows.rs:36`) and the panel's tree row
//! (`opencode_ui::panel_chrome`). The level meter itself is `opencode_ui::level_meter`'s, so a
//! level looks the same here as in the lesson panel.
//!
//! No type, radius or alpha is chosen here: each takes the rune file it matches, in the doc
//! comment beside it.

use opencode_ui::palette::Pal;
use opencode_ui::style::INSTANT;
use rune::{Color, Direction, El, col, el, row, text};

pub use opencode_ui::style::{H2, UI, UI_MED, UI_SMALL};

/// The home's column. The new-session page's composer is 880 (`draft.rs:78`); the home stops at
/// 560 so a row's meter stands beside its name rather than across a window.
pub const PAGE_MAX: f32 = 560.0;
/// A subject's column: five sections deep, so 760 before it would read as one long line.
pub const SUBJECT_MAX: f32 = 760.0;
/// A row's height: `panel_chrome::ROW_H` (28), and the sidebar session row's (`rows.rs:55`).
pub const ROW_H: f32 = 28.0;
/// A row's corner and inset: `rows.rs:56-59` (`.pl(8.0)`, `.radius(6.0)`).
pub const ROW_PAD: f32 = 8.0;
pub const ROW_RADIUS: f32 = 6.0;

/// The page frame: one column on `bg_base`, as `draft.rs:87-95` draws it, at least as tall as the
/// content area the shell hands the page.
///
/// `min_h`, never `h`: the page is drawn inside `opencode_ui::scroller`'s content, and a fixed
/// height there caps the column at the viewport, so a dashboard taller than the window had no way
/// to scroll.
pub fn page(key: &str, p: &Pal, height: f32) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .min_h(height)
        .fill(p.bg_base)
}

/// Larry's mark at the top of the column, where the new-session page puts its wordmark: the same
/// `opencode_ui::larry_mark::mark(p, width)`, in the same place and ink, so the two screens open
/// alike.
pub fn mark(p: &Pal, width: f32) -> El {
    opencode_ui::larry_mark::mark(p, width)
}

/// A section's title: `UI_MED` in the text ink, the lesson panel's section labels, inset the 8
/// its rows are so the page keeps one left edge (DESIGN.md §5).
pub fn heading(p: &Pal, title: &str) -> El {
    text(title.to_owned()).font(UI_MED).color(p.text).pl(8.0)
}

/// A row of the home's subjects or a dashboard section: the sidebar's session row, 28 tall,
/// hovering and pressing like it, with a lead (a plan mark), the name, a weak note and a
/// trailing piece (the meter).
pub fn line_row(
    p: &Pal,
    key: impl Into<String>,
    lead: Option<El>,
    name: impl Into<String>,
    ink: Color,
    note: Option<String>,
    trailing: Option<El>,
) -> El {
    let mut line = row()
        .key(key)
        .w_full()
        .h(ROW_H)
        .pl(ROW_PAD)
        .pr(ROW_PAD)
        .gap(8.0)
        .center_y()
        .radius(ROW_RADIUS)
        .hover(p.hover)
        .press(p.pressed)
        .hover_motion(INSTANT, INSTANT);
    if let Some(lead) = lead {
        line = line.child(lead);
    }
    line = line.child(
        text(name.into())
            .font(UI)
            .color(ink)
            .shrink()
            .min_w(0.0)
            .truncate()
            .dir(Direction::Auto),
    );
    if let Some(note) = note {
        line = line.child(
            text(note)
                .font(UI_SMALL)
                .color(p.muted)
                .shrink()
                .truncate()
                .dir(Direction::Auto),
        );
    }
    line.child(el().grow(1.0)).children(trailing)
}

/// A percentage as `opencode_ui::level_meter`'s five segments: one per fifth of the way, so 100
/// is all five.
pub fn segments(percent: u32) -> u8 {
    ((percent.min(100) as f32) / 20.0).round() as u8
}
