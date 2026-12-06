//! The page column: the app's scroller (`opencode_ui::scroller`) holding one page, drawn at the
//! zoom's size, with the cited passage tinted over it.
//!
//! The tint is the code views' notes wash — the accent at 20% over the paper
//! (`crates/opencode-code-view/src/notes.rs:164`, `comment_bg`) — and it is the one accent on this
//! surface (DESIGN.md §2). An overlay from the annotation surface draws weaker, so the citation
//! still reads as the mark the reader came here for.

use opencode_ui::palette::{Pal, over};
use opencode_ui::scroller::{self, Bar};
use opencode_ui::style::UI_SMALL;
use rune::{Color, El, Pixels, SurfaceFit, col, el, text};

use crate::host::{Overlay, SourceDoc, SourcesHost};
use crate::view::{Reading, PAD};

/// The cited passage's wash: the accent at 20% of the paper, laid as a code view's notes tint is
/// (`crates/opencode-code-view/src/notes.rs:164`, `comment_bg`).
const CITED: f32 = 0.20;
/// An annotation's wash, half of it: present, never louder than the citation.
const ANNOTATION: f32 = 0.10;
/// A page whose bitmap has not landed yet is drawn at this height per unit of width.
const ASPECT: f32 = 1.3;

/// The page column, `room` points wide before the zoom.
pub fn column<H: SourcesHost + crate::annotate::AnnotateHost + 'static>(host: &H, p: &Pal, tab: &str, reading: &Reading<'_>, room: f32) -> El {
    let (page, zoom) = (reading.page, reading.zoom);
    let source: &SourceDoc = reading.source;
    let highlight = reading.highlight;
    let drawn = (room * zoom).max(80.0);
    let paper = host.bitmap(tab, page);
    let boxes = SourcesHost::overlays(host, &source.id, page);
    let mut boxed = el().key("sources-page").w(drawn).shrink_by(0.0);
    match paper.as_ref().map(Pixels::size) {
        Some((width, height)) if width > 0 && height > 0 => {
            let tall = drawn * height as f32 / width as f32;
            boxed = boxed.h(tall).child(paper_el(paper.as_ref(), drawn, tall));
            boxed = boxed.children(washes(p, page, highlight, &boxes, drawn, tall));
            // The ink layer takes the drag while a tool draws, and the bar and the note field
            // float over the passage they are about.
            boxed = boxed
                .child(crate::annotate::ink::ink_layer(host, p, &source.id, page, drawn, tall))
                .children(crate::annotate::bar(host, p))
                .children(crate::annotate::editor(host, p));
        }
        _ => {
            let tall = drawn * ASPECT;
            boxed = boxed.h(tall).child(
                col()
                    .key("sources-pending")
                    .w_full()
                    .h(tall)
                    .center()
                    .fill(p.layer1)
                    .radius(4.0)
                    .child(
                        text(format!("Rendering page {page}…"))
                            .key("sources-pending-line")
                            .font(UI_SMALL)
                            .color(p.faint),
                    ),
            );
        }
    }
    let viewport = col()
        .key("sources-page-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .py(PAD)
        .scroll_edge_fade(10.0);
    let content = col().key("sources-page-column").w_full().items_center().child(boxed);
    scroller::scroller("sources-page-scroll").bar(Bar::Native).build::<H>(p, viewport, content)
}

/// The bitmap itself, filling the page box, or the empty box it will land in.
fn paper_el(paper: Option<&Pixels>, wide: f32, tall: f32) -> El {
    match paper {
        Some(image) => el()
            .key("sources-paper")
            .absolute(0.0, 0.0)
            .size(wide, tall)
            .pixels_fit(image, SurfaceFit::Fill),
        None => el().key("sources-paper").absolute(0.0, 0.0).size(wide, tall),
    }
}

/// The cited chunk's boxes, then whatever the annotation surface knows, as absolute washes.
fn washes(
    p: &Pal,
    page: u32,
    highlight: Option<&(u32, Vec<[f32; 4]>)>,
    boxes: &[Overlay],
    wide: f32,
    tall: f32,
) -> Vec<El> {
    let mut out = Vec::new();
    let cited: &[[f32; 4]] = match highlight {
        Some((on, rects)) if *on == page => rects,
        _ => &[],
    };
    for (index, rect) in cited.iter().enumerate() {
        out.push(rect_el(format!("sources-cited-{index}"), rect, wide, tall, over(p.bg_base, p.accent, CITED)));
    }
    for (index, overlay) in boxes.iter().filter(|overlay| overlay.page == page).enumerate() {
        for (slot, rect) in overlay.rects.iter().enumerate() {
            out.push(rect_el(
                format!("sources-overlay-{index}-{slot}"),
                rect,
                wide,
                tall,
                over(p.bg_base, p.accent, ANNOTATION),
            ));
        }
    }
    out
}

/// One fraction-of-the-page box as an absolute wash inside the page box.
fn rect_el(key: String, rect: &[f32; 4], wide: f32, tall: f32, tint: Color) -> El {
    let x1 = rect[0].clamp(0.0, 1.0) * wide;
    let y1 = rect[1].clamp(0.0, 1.0) * tall;
    let x2 = rect[2].clamp(0.0, 1.0) * wide;
    let y2 = rect[3].clamp(0.0, 1.0) * tall;
    el().key(key)
        .absolute(x1, y1)
        .size((x2 - x1).max(1.0), (y2 - y1).max(1.0))
        .radius(2.0)
        .fill(tint)
}
