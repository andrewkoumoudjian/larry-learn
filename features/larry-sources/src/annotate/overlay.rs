//! Annotations as the viewer draws them: `host::Overlay` boxes over a page, in the kinds the viewer
//! tints.
//!
//! The viewer takes **fractions of the page box** (`features/larry-sources/src/host.rs`), while a
//! record stores **PDF points** (§13.1, which is what a PDF's own text layer reports), so
//! [`overlays_for`] is the one place that conversion happens: it takes the page's point size and
//! divides.
//!
//! Kinds are the viewer's ([`OverlayKind`]): a learner's highlight is `Highlight`, a learner's note
//! or question is `Note` (the viewer draws it at the page's edge, so the mark never covers the words
//! being annotated), and a tutor's point is `Comment` — the one kind left, and the one that reads as
//! someone else having marked the page.

use larry_library::annotations::{Annotation, AnnotationKind, Author};

use crate::host::{Overlay, OverlayKind};

/// A page's size when nothing better is known: US Letter, in points.
pub const LETTER: [f32; 2] = [612.0, 792.0];

/// What an annotation is drawn as.
pub fn kind_of(annotation: &Annotation) -> OverlayKind {
    match (annotation.author, annotation.kind) {
        (Author::Tutor, _) => OverlayKind::Comment,
        (Author::Learner, AnnotationKind::Highlight) => OverlayKind::Highlight,
        (Author::Learner, AnnotationKind::Note | AnnotationKind::Question) => OverlayKind::Note,
        // Ink is drawn by its own layer (`annotate::ink`), never as a page wash.
        (Author::Learner, AnnotationKind::Ink) => OverlayKind::Note,
    }
}

/// One stored box, in PDF points, as a fraction of the page box.
pub fn fraction(rect: [f32; 4], page_points: [f32; 2]) -> [f32; 4] {
    let wide = if page_points[0] > 1.0 { page_points[0] } else { LETTER[0] };
    let tall = if page_points[1] > 1.0 { page_points[1] } else { LETTER[1] };
    let x0 = rect[0].min(rect[2]) / wide;
    let y0 = rect[1].min(rect[3]) / tall;
    let x1 = rect[0].max(rect[2]) / wide;
    let y1 = rect[1].max(rect[3]) / tall;
    [x0.clamp(0.0, 1.0), y0.clamp(0.0, 1.0), x1.clamp(0.0, 1.0), y1.clamp(0.0, 1.0)]
}

/// The inverse of [`fraction`]: a viewer box as PDF points, for a record made from a selection.
pub fn point_rects(rects: &[[f32; 4]], page_points: [f32; 2]) -> Vec<[f32; 4]> {
    let wide = if page_points[0] > 1.0 { page_points[0] } else { LETTER[0] };
    let tall = if page_points[1] > 1.0 { page_points[1] } else { LETTER[1] };
    rects
        .iter()
        .map(|rect| [rect[0] * wide, rect[1] * tall, rect[2] * wide, rect[3] * tall])
        .collect()
}

/// Every annotation on `source`'s `page`, as overlays.
///
/// Ordered the way they should be drawn: tutor points first, so a learner's own mark over the same
/// words reads on top of the tutor's. An annotation anchored to a Markdown heading has no boxes and
/// comes back as an empty `rects` list on the page it names, which the viewer draws as a margin
/// mark for the page and nothing over the words.
pub fn overlays_for(
    annotations: &[Annotation],
    source: &str,
    page: u32,
    page_points: [f32; 2],
) -> Vec<Overlay> {
    let page = page.max(1);
    let mut tutor = Vec::new();
    let mut learner = Vec::new();
    for annotation in annotations {
        if annotation.page != Some(page) || !same_source(&annotation.source, source) {
            continue;
        }
        let overlay = Overlay {
            page,
            rects: annotation.rects.iter().map(|rect| fraction(*rect, page_points)).collect(),
            kind: kind_of(annotation),
        };
        match annotation.author {
            Author::Tutor => tutor.push(overlay),
            Author::Learner => learner.push(overlay),
        }
    }
    tutor.extend(learner);
    tutor
}

/// Whether `stored` and `wanted` name the same source: a link written with a leading `sources/` and
/// one written without are the same file.
fn same_source(stored: &str, wanted: &str) -> bool {
    fn key(source: &str) -> &str {
        let source = source.trim().trim_start_matches('/');
        source.strip_prefix("sources/").unwrap_or(source)
    }
    key(stored) == key(wanted)
}
