//! The page column: the app's scroller (`opencode_ui::scroller`) holding one page, drawn at the
//! zoom's size, with the cited passage tinted over it.
//!
//! The tint is the code views' notes wash — the accent at 20% over the paper
//! (`crates/opencode-code-view/src/notes.rs:164`, `comment_bg`) — and it is the one accent on this
//! surface (DESIGN.md §2). An overlay from the annotation surface draws weaker, so the citation
//! still reads as the mark the reader came here for.

use larry_library::annotations::Annotation;
use opencode_ui::palette::Pal;
use opencode_ui::scroller::{self, Bar};
use opencode_ui::style::UI_SMALL;
use rune::{Color, El, Pixels, SurfaceFit, Tx, col, el, text};

use crate::annotate::{AnnotateHost, Event};
use crate::host::{Overlay, OverlayKind, SourceDoc, SourcesHost};
use crate::view::{Reading, PAD};

/// The washes laid on the page. Each is translucent, so the print shows through it as it does under
/// a marker; and the page is paper in either theme, so they are the light palette's colours, never
/// pre-blended against the app's background (which, in the dark theme, made a solid dark bar).
pub mod wash {
    use rune::Color;

    /// The passage a citation opened at: the accent, faint, as a code view's notes tint is
    /// (`crates/opencode-code-view/src/notes.rs:164`, `comment_bg`).
    pub fn cited() -> Color {
        opencode_ui::palette::pal(false).accent.alpha(0.16)
    }

    /// Text being selected: the accent a little stronger, the words still readable under it.
    pub fn selecting() -> Color {
        opencode_ui::palette::pal(false).accent.alpha(0.24)
    }

    /// A highlight the reader kept: a marker's yellow.
    pub fn marker() -> Color {
        rune::color::hex("#ffd43b").unwrap_or(Color::WHITE).alpha(0.38)
    }

    /// A passage carrying a note or a comment: the accent, quieter than a highlight.
    pub fn noted() -> Color {
        opencode_ui::palette::pal(false).accent.alpha(0.13)
    }
}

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
            boxed = boxed.children(washes::<H>(host, &source.id, page, highlight, &boxes, drawn, tall));
            // The ink layer takes the drag while a tool draws, and the bar and the note field
            // float over the passage they are about, kept inside the page box they sit on.
            boxed = boxed
                .child(crate::annotate::ink::ink_layer(host, p, &source.id, page, drawn, tall))
                .children(crate::annotate::bar(host, p, [drawn, tall]))
                .children(crate::annotate::editor(host, p, [drawn, tall]));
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
///
/// A wash the learner (or the tutor) kept is a door to its record: pressing it opens the note field on
/// the passage, so a highlight made in one sitting can be rewritten or deleted in the next.
fn washes<H: SourcesHost + AnnotateHost + 'static>(
    host: &H,
    source: &str,
    page: u32,
    highlight: Option<&(u32, Vec<[f32; 4]>)>,
    boxes: &[Overlay],
    wide: f32,
    tall: f32,
) -> Vec<El> {
    let points = host.page_points(source);
    let mut out = Vec::new();
    let cited: &[[f32; 4]] = match highlight {
        Some((on, rects)) if *on == page => rects,
        _ => &[],
    };
    for (index, rect) in cited.iter().enumerate() {
        out.push(rect_el(format!("sources-cited-{index}"), rect, wide, tall, wash::cited()));
    }
    // Every record on this page, in the order the overlays were drawn, so each wash can open the
    // record it is.
    let records: Vec<_> = host
        .annotations()
        .iter()
        .filter(|annotation| annotation.page == Some(page) && same_source(&annotation.source, source))
        .cloned()
        .collect();
    for (index, overlay) in boxes.iter().filter(|overlay| overlay.page == page).enumerate() {
        for (slot, rect) in overlay.rects.iter().enumerate() {
            let mark = rect_el(
                format!("sources-overlay-{index}-{slot}"),
                rect,
                wide,
                tall,
                match overlay.kind {
                    OverlayKind::Highlight => wash::marker(),
                    OverlayKind::Comment | OverlayKind::Note => wash::noted(),
                },
            );
            // A box belongs to the first record it covers exactly: the overlay carries no id, and a
            // record's own boxes are the ones the viewer drew for it.
            match records.iter().find(|annotation| covers(annotation, rect, points)).cloned() {
                Some(annotation) => {
                    let owned = annotation.clone();
                    out.push(
                        mark.role("button")
                            .label(annotation.quote.clone())
                            .help("Open its note")
                            .on_press_tx(move |s: &mut H, _tx: &mut Tx| {
                                s.post(Event::Open(Box::new(owned.clone())))
                            }),
                    );
                }
                None => out.push(mark),
            }
        }
    }
    out
}

/// Whether `annotation` marks the box `rect`, a fraction of the page: the overlay's boxes were made
/// from the record's own (PDF points, [`fraction`]'d), so a pressed wash finds the record it is.
fn covers(annotation: &Annotation, rect: &[f32; 4], points: [f32; 2]) -> bool {
    annotation.rects.iter().any(|stored| {
        let box_ = crate::annotate::overlay::fraction(*stored, points);
        (box_[0] - rect[0]).abs() < 0.002
            && (box_[1] - rect[1]).abs() < 0.002
            && (box_[2] - rect[2]).abs() < 0.002
            && (box_[3] - rect[3]).abs() < 0.002
    })
}

/// Whether two source ids name the same file, with or without a leading `sources/`.
fn same_source(stored: &str, wanted: &str) -> bool {
    fn key(source: &str) -> &str {
        let source = source.trim().trim_start_matches('/');
        source.strip_prefix("sources/").unwrap_or(source)
    }
    key(stored) == key(wanted)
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
