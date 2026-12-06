//! The viewer's toolbar: the page counter, the page turns, the zoom and the contents lever, on the
//! file viewer's bar (`features/files/src/viewer/toolbar.rs`): 25 pt faces, 5 pt corners,
//! `icon-muted` until hovered, and each lever saying its own words in its tooltip rather than on
//! screen (DESIGN.md §4).
//!
//! The counter is `278 / 912` in tabular figures — the file viewer's picture metadata, quieter than
//! the title above it. The contents lever is the one word on the bar, because the theme has no list
//! mark and a made-up one would be a second accent.

use opencode_ui::palette::Pal;
use opencode_ui::style::UI_SMALL;
use rune::{Anim, Color, El, Icon, Tx, el, icon, row, text};
use rune_theme_opencode::icons as ic;

use crate::host::{SourcesHost, dispatch};
use crate::state::{Outline, ViewerEvent, zoom_step};
use crate::view::PAD;

const INSTANT: Anim = Anim::INSTANT;

/// The page's place, the page turns, the zoom and the contents.
pub fn bar<H: SourcesHost + 'static>(p: &Pal, tab: &str, page: u32, pages: u32, zoom: f32, outline: Outline) -> El {
    // The counter is the small metric's own weight: `278 / 912`, in the weak ink (DESIGN.md §3).
    let counted = if page > 0 && pages > 0 { format!("{page} / {pages}") } else { String::new() };
    let mut line = row()
        .key("sources-bar")
        .w_full()
        .h(28.0)
        .px(PAD)
        .pb(4.0)
        .gap(2.0)
        .center_y()
        .child(text(counted).key("sources-count").font(UI_SMALL).color(p.faint))
        .child(el().key("sources-bar-gap").grow(1.0));
    if zoom > 0.0 {
        line = line
            .child(face::<H>(p, "sources-prev", &ic::OUTLINE_ARROW_LEFT, "Previous page", tab, false, ViewerEvent::Prev))
            .child(face::<H>(p, "sources-next", &ic::OUTLINE_ARROW_RIGHT, "Next page", tab, false, ViewerEvent::Next))
            .child(face::<H>(
                p,
                "sources-smaller",
                &ic::OUTLINE_MAGNIFIER_MINUS,
                "Smaller",
                tab,
                false,
                ViewerEvent::Zoom(zoom_step(zoom, false)),
            ))
            .child(face::<H>(
                p,
                "sources-larger",
                &ic::OUTLINE_MAGNIFIER_PLUS,
                "Larger",
                tab,
                false,
                ViewerEvent::Zoom(zoom_step(zoom, true)),
            ))
            .child(word::<H>(p, tab, if outline == Outline::Shown { "Hide contents" } else { "Contents" }, outline == Outline::Shown));
    }
    line
}

/// The contents lever: one word, in the metric the strip's tabs use, on the same 25 pt face.
fn word<H: SourcesHost + 'static>(p: &Pal, tab: &str, label: &'static str, on: bool) -> El {
    let tab = tab.to_owned();
    el().key("sources-contents")
        .h(25.0)
        .px(8.0)
        .radius(5.0)
        .center_y()
        .fill(if on { p.row_active } else { Color::TRANSPARENT })
        .hover(p.hover)
        .press(p.pressed)
        .hover_motion(INSTANT, INSTANT)
        .role("button")
        .label(label)
        .help(label.to_owned())
        .on_press_tx(move |s: &mut H, _: &mut Tx| {
            dispatch(s, &tab, ViewerEvent::OutlineToggle);
        })
        .child(text("Contents").font(UI_SMALL).color(if on { p.text } else { p.faint }))
}

/// A lever: the file viewer's 25 pt face, `glyph` in `icon-muted`, filled while `on`.
fn face<H: SourcesHost + 'static>(
    p: &Pal,
    key: &'static str,
    glyph: &'static Icon,
    help: &'static str,
    tab: &str,
    on: bool,
    event: ViewerEvent,
) -> El {
    let tab = tab.to_owned();
    el().key(key)
        .size(25.0, 25.0)
        .radius(5.0)
        .center()
        .fill(if on { p.row_active } else { Color::TRANSPARENT })
        .hover(p.hover)
        .press(p.pressed)
        .hover_motion(INSTANT, INSTANT)
        .role("button")
        .label(help)
        .help(help.to_owned())
        .on_press_tx(move |s: &mut H, _: &mut Tx| {
            dispatch(s, &tab, event.clone());
        })
        .child(icon(glyph, 13.0).color(if on { p.icon } else { p.icon_muted }))
}
