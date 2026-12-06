use super::*;

use rune::TextStyle;

/// The new-session wordmark's ink: the block logo's letters at the same 16% the logo draws them
/// at (`egg::view::wordmark_parts`), so the words sit in the page as quietly as the blocks did.
fn wordmark_ink(p: &Pal) -> rune::Color {
    let (stem, _weak) = crate::egg::view::letter_colors(p);
    stem.alpha(stem.a * 0.16)
}

/// The wordmark's font size for a panel `width`: the height of the box the logo took
/// (`egg::view::rest_geo`: 80% of up to 720 pt at the logo's 234:42), so the name fills the same
/// place at any window size.
fn wordmark_size(width: f32) -> f32 {
    let width = if width > 0.0 { width } else { 1280.0 };
    let span = 0.8 * (width - 48.0).min(720.0);
    (span * 42.0 / 234.0).clamp(16.0, 160.0)
}

/// The new-session wordmark: the product's name, centred where upstream draws OpenCode's block
/// logo (and its Easter egg's lodger). The logo's own Easter egg stays compiled in but never
/// starts, as nothing here carries its grip.
fn wordmark(p: &Pal, width: f32) -> El {
    let style = TextStyle::new(wordmark_size(width), 600.0).tracking(-0.02);
    row()
        .key("wordmark-row")
        .w_full()
        .justify_center()
        .child(text(crate::launch::PRODUCT_NAME).key("wordmark").font(style).color(wordmark_ink(p)))
}

/// The new-session page, as Desktop's `new-session/view.tsx`: the wordmark about a quarter of
/// the way down, the composer 32 below it with where the session will start under that.
/// `width`: the panel's width last frame.
pub(crate) fn draft_page(s: &App, p: &Pal, width: f32) -> El {
    // A server that refused our credentials or runs an incompatible version covers the draft
    // (`new-session/route.tsx:42-102`); one that's away leaves it mounted and editable.
    if let Route::Draft(id) = &*s.route
        && let Some(tab) = s.tab(id)
        && let Some(cover) = super::server_unavailable::cover(&tab.server)
    {
        return col().key("draft").grow(1.0).w_full().child(super::server_unavailable::panel(p, cover, &tab.server, Some(id)));
    }
    // The wordmark's top is 25.375% down the panel (`view.tsx:105`), under the 48 pt header;
    // before the first layout, flex shares put it near there.
    let above_h = rune::memo::layout_with("draft", |r| r[3]).map(|h| (0.25375 * h - 48.0).max(0.0));
    let egg = s.kernel.slots.untracked(&crate::egg::EGG).live.is_some();
    let composer = crate::egg::view::composer_part(s, composer(s, p).max_w(880.0));
    let composer = if egg { composer.paint_order(1) } else { composer };
    let tray = crate::egg::view::composer_part(s, super::draft_location::location(s, p, width));
    let wrap = col().key("draft-composer").w_full().mt(32.0).gap(4.0).child(composer).child(tray).children(crate::egg::view::front(s));
    let after = crate::plugin_host::draft_composer_after_slots(s, p);
    let content = col()
        .key("draft-content")
        .w_full()
        .max_w(880.0)
        .child(wordmark(p, width))
        .child(crate::egg::view::composer_wrap(s, wrap))
        .children((!after.is_empty()).then(|| col().key("plugin-draft-composer-after").w_full().mt(12.0).gap(8.0).children(after)));
    let above = match above_h {
        Some(h) => el().key("above").h(h).shrink(),
        None => el().key("above").grow(0.3),
    };
    col()
        .key("draft")
        .grow(1.0)
        .w_full()
        .children(crate::egg::view::under(s).into_iter().flatten())
        .child(row().key("header").h(48.0).pl(14.0).center_y().window_drag().child(collapsed_slot(s)))
        .child(above)
        .child(col().key("draft-column").w_full().px(24.0).center().child(content))
        .child(el().key("below").grow(0.7))
        .children(s.diag.debug.then(|| status_bar(s, p, None)))
        .children(super::home::tip::new_session(s, p))
        .children(crate::egg::view::over(s, p))
}
