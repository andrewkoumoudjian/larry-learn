//! The level meter: five slim segments, one ink, the level's words in the tooltip.
//!
//! It is the one encoding of a skill level in Larry (docs/larry/DESIGN.md §3): filled segments in
//! the base text ink, the rest on the border, never a colour per level and never a number beside
//! it. The lesson panel draws it per subskill; the library home draws it per skill, so it lives
//! here rather than in either feature.
//!
//! `meter`/`meter_compact` are the whole meter. `meter_tween` is the same meter with one segment
//! part-filled, for a level that has just moved (DESIGN.md §7: only the changed segment moves).

use rune::{El, el, row};

use crate::palette::Pal;

/// A segment's width, its height, and the gap between segments.
pub const SEG_W: f32 = 12.0;
pub const SEG_H: f32 = 3.0;
pub const SEG_GAP: f32 = 2.0;
/// The segments' width a size down, for a pane narrower than the panel system's own minimum.
pub const SEG_SMALL: f32 = 10.0;

/// The meter for `level` of `max`: filled segments in the base ink, the rest on the border.
pub fn meter(p: &Pal, level: u8, max: u8) -> El {
    segments(p, level, max, SEG_W, None)
}

/// The same meter with narrower segments, for a narrow pane.
pub fn meter_compact(p: &Pal, level: u8, max: u8) -> El {
    segments(p, level, max, SEG_SMALL, None)
}

/// The meter with segment `at.0` filled to `at.1` (0 to 1): the one a level change is drawn on.
pub fn meter_tween(p: &Pal, level: u8, max: u8, at: (u8, f32), compact: bool) -> El {
    segments(
        p,
        level,
        max,
        if compact { SEG_SMALL } else { SEG_W },
        Some(at),
    )
}

fn segments(p: &Pal, level: u8, max: u8, width: f32, at: Option<(u8, f32)>) -> El {
    let mut meter = row()
        .key("level-meter")
        .gap(SEG_GAP)
        .center_y()
        .shrink_by(0.0)
        .help(format!("{level} of {max}"));
    for index in 0..max {
        let full = index < level;
        let held = at
            .filter(|(changed, _)| *changed == index)
            .map_or(if full { 1.0 } else { 0.0 }, |(_, part)| part);
        meter = meter.child(
            el().key(format!("seg-{index}"))
                .size(width, SEG_H)
                .fill(p.border)
                .child(el().key("fill").h_full().w_frac(held).fill(p.muted)),
        );
    }
    meter
}
