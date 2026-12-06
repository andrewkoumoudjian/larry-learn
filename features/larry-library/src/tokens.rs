//! The pieces both library pages are built from, borrowed from the rune surfaces DESIGN.md §1
//! names: the new-session page's frame (`apps/desktop/src/shell/view/draft.rs`), the sidebar's
//! session row (`apps/desktop/src/shell/view/sidebar/rows.rs:36`) and the panel's tree row
//! (`opencode_ui::panel_chrome`), plus the five-segment meter of `larry-lesson`'s compact map.
//!
//! No type, radius or alpha is chosen here: each takes the rune file it matches, in the doc
//! comment beside it.

use opencode_ui::palette::Pal;
use opencode_ui::style::INSTANT;
use rune::{Color, Direction, El, col, el, row, text};

pub use opencode_ui::style::{H2, UI, UI_MED, UI_SMALL};

/// The page's widest column. The new-session page's composer is 880 (`draft.rs:78`); a library
/// column stops at 760 so a row's meter stands beside its name rather than across a window.
pub const PAGE_MAX: f32 = 760.0;
/// A row's height: `panel_chrome::ROW_H` (28), and the sidebar session row's (`rows.rs:55`).
pub const ROW_H: f32 = 28.0;
/// A row's corner and inset: `rows.rs:56-59` (`.pl(8.0)`, `.radius(6.0)`).
pub const ROW_PAD: f32 = 8.0;
pub const ROW_RADIUS: f32 = 6.0;
/// A level segment: `larry-lesson`'s meter (`view/skillmap.rs:26-28`: 13 × 5, 3 apart).
pub const SEG_W: f32 = 13.0;
pub const SEG_H: f32 = 5.0;
/// The mark's slot: the wordmark's place on the new-session page, at this page's scale.
pub const MARK: f32 = 48.0;

/// The page frame: one column on `bg_base`, as `draft.rs:87-95` draws it, as tall as the content
/// area the shell hands the page.
pub fn page(key: &str, p: &Pal, height: f32) -> El {
    col().key(key.to_owned()).w_full().h(height).fill(p.bg_base)
}

/// The mark's slot, until `larry_mark::mark(p, width)` lands (worker BR): a quiet 48 pt tile in
/// `layer-02` on the row's own 6 pt corner (`rows.rs:59`), so the greeting and the rows keep the
/// place the mark will take.
pub fn mark(p: &Pal) -> El {
    el().key("larry-mark")
        .size(MARK, MARK)
        .radius(ROW_RADIUS)
        .fill(p.layer2)
        .role("img")
        .label_static("Larry")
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

/// A level as five segments of `ink` over `track`: `larry-lesson`'s meter
/// (`skillmap.rs:290-320`: 13 × 5, 3 apart, radius 3), and the only encoding of a level. Its
/// track is `layer-03` rather than the lesson panel's `layer-02`, which a page on `bg_base`
/// would lose in the light theme.
pub fn meter(level: u8, ink: Color, track: Color) -> El {
    let level = level.min(5);
    let mut meter = row()
        .gap(3.0)
        .center_y()
        .role("img")
        .label(format!("level {level} of 5"));
    for at in 0..5u8 {
        meter = meter.child(el().size(SEG_W, SEG_H).radius(3.0).fill(if at < level {
            ink
        } else {
            track
        }));
    }
    meter
}

/// A percentage as the meter's segments: one per fifth of the way, so 100 is all five.
pub fn segments(percent: u32) -> u8 {
    ((percent.min(100) as f32) / 20.0).round() as u8
}
