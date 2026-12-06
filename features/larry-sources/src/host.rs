//! The boundary between the viewer and its host: object-safe reads, and the work only the app can
//! do.
//!
//! The host owns everything that is not a view: the knowledge base (`larry-kb`'s `Kb`, PDFium, the
//! page bitmaps), the pane, the files viewer and the annotation surface. This crate owns what is
//! drawn and where the reader is in it. Views take `&dyn`-shaped reads through [`SourcesHost`]; a
//! press steps the machine with [`dispatch`], which hands the resulting [`Effects`] back to the
//! host — a render, a metadata read, a files viewer — and never performs them itself.
//!
//! # What the host must provide
//!
//! 1. One [`ViewerState`] per tab, created on first read.
//! 2. `load`: the source's metadata and outline from `Kb::sources` (`larry-kb`), and the cited
//!    chunk's boxes from `larry_kb::render::chunk_rects`.
//! 3. `render`: `larry_kb::render::render_page` on a worker thread, the bitmap kept in a cache
//!    keyed by `(page, width)`, and [`ViewerEvent::PageRendered`] dispatched when it lands.
//! 4. `open_in_files`: the files feature, at `#heading` for a section.
//! 5. `overlays` and `select`: the annotation surface (worker AN).

use larry_library::SourceTarget;
use rune::Pixels;

use crate::state::{Effects, ViewerEvent, ViewerState, step};

/// How a source is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    /// A PDF: this viewer renders its pages.
    Pdf,
    /// Markdown, text, HTML or an EPUB chapter: it opens in the files viewer, at its heading.
    Text,
}

/// One heading in a source's outline, as the knowledge base recovered it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineRow {
    /// 1 for chapters, 2 for numbered sections, 3 for subsections.
    pub level: u8,
    /// The heading as the book writes it.
    pub title: String,
    /// The 1-based page it starts on, when it resolved.
    pub page: Option<u32>,
}

/// A source, resolved: what the toolbar says and what the outline lists.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceDoc {
    /// Where the reader asked to go.
    pub target: SourceTarget,
    /// The knowledge base's source id.
    pub id: String,
    /// The book's own title.
    pub title: String,
    /// The short title a citation uses (`Calculus Vol 1`).
    pub short: String,
    /// Whether it has pages to render.
    pub kind: SourceKind,
    /// How many pages it has (1 for text).
    pub pages: u32,
    /// Its headings, outermost first.
    pub outline: Vec<OutlineRow>,
    /// The cited chunk's boxes and the page they are on, as fractions of that page, when the
    /// target named a chunk the knowledge base knows.
    pub highlight: Option<(u32, Vec<[f32; 4]>)>,
}

/// What an overlay on a page is: the annotation surface's own kind, as far as this viewer cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKind {
    /// A highlight on a passage.
    Highlight,
    /// A comment's mark.
    Comment,
    /// A note's mark, drawn at the page's edge.
    Note,
}

/// Something drawn over a page: what worker AN's annotations come through as.
///
/// `rects` are fractions of the page box (`0.0..=1.0`, x right, y down, top-left origin), so a
/// caller never needs the page's point size or the width it was rendered at.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    /// The 1-based page it is on.
    pub page: u32,
    /// The boxes it covers.
    pub rects: Vec<[f32; 4]>,
    /// What it is.
    pub kind: OverlayKind,
}

/// A text selection on a page: the characters the reader dragged over, and the boxes they ink.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    /// The half-open range of character indices on the page, in PDFium's reading order.
    pub chars: (usize, usize),
    /// The boxes the range covers, as fractions of the page.
    pub rects: Vec<[f32; 4]>,
}

/// What the viewer reads and asks for. Object-safe: every view is built from `&dyn SourcesHost`.
pub trait SourcesHost {
    /// The machine for the tab `tab` (one tab per open source, keyed by its source id).
    fn viewer(&self, tab: &str) -> &ViewerState;

    /// The same machine, for stepping.
    fn viewer_mut(&mut self, tab: &str) -> &mut ViewerState;

    /// Read `target`'s metadata and outline, the cited chunk's boxes with it, or the one sentence
    /// that says why it could not be read. Called from [`dispatch`], on the frame thread: it is a
    /// knowledge-base row and an outline, not a page render.
    fn load(&mut self, target: &SourceTarget) -> Result<SourceDoc, String>;

    /// Render `page` of the tab's source, **off the frame thread**, at
    /// `round(pane width × scale × zoom)` pixels: `larry_kb::render::render_page`, the bitmap into
    /// the cache keyed by `(page, width)`, then [`ViewerEvent::PageRendered`] dispatched with the
    /// width used and the chunk's boxes for that page (empty when the chunk is not on it).
    fn render(&mut self, tab: &str, page: u32);

    /// The bitmap for `page` at the width the pane draws it at, when it is cached.
    fn bitmap(&self, tab: &str, page: u32) -> Option<Pixels>;

    /// Everything the annotation surface knows about `source`'s `page`. Worker AN implements this;
    /// it answers empty until the annotation store exists.
    fn overlays(&self, source: &str, page: u32) -> Vec<Overlay>;

    /// The reader selected text on `source`'s `page`. Worker AN implements the action: a comment,
    /// an ask, a citation.
    fn select(&mut self, source: &str, page: u32, selection: Selection);

    /// Open `source` in the files viewer, at `#section` when one is named: the whole of what a
    /// text source does here.
    fn open_in_files(&mut self, source: &str, section: Option<&str>);

    /// The pane's size in points, so the page renders at the pixels it draws at.
    fn pane(&self) -> (f32, f32);

    /// The pane's display scale (`PanelViewCtx::env_scale`).
    fn scale(&self) -> f32;
}

/// Step the tab's viewer for `event`, then do what the step asked for.
///
/// The metadata read is synchronous, so it is finished here and stepped again: a caller gets one
/// answer per event, never a half-open panel. A render is started and its completion comes back
/// later as [`ViewerEvent::PageRendered`].
///
/// A text source never renders: it sets [`Effects::open_in_files`] and leaves the machine
/// `Closed`, so the app closes the tab it opened for it and lets the files viewer take over.
pub fn dispatch<H: SourcesHost + ?Sized>(host: &mut H, tab: &str, event: ViewerEvent) -> Effects {
    let mut effects = step(host.viewer_mut(tab), event);
    if let Some(target) = effects.load.clone() {
        let loaded = host.load(&target);
        // A text source is not rendered here at all: it opens where it already reads well. It still
        // has to be *opened* — the effects are run below, on the one way out of here, so the files
        // viewer actually takes the reader to it.
        if let Ok(doc) = &loaded
            && doc.kind == SourceKind::Text
        {
            effects.open_in_files = Some((doc.id.clone(), doc.target.section.clone()));
            effects.render = None;
            *host.viewer_mut(tab) = ViewerState::Closed;
        } else {
            effects = step(host.viewer_mut(tab), ViewerEvent::Loaded(loaded));
        }
    }
    if let Some(page) = effects.render {
        host.render(tab, page);
    }
    if let Some((source, section)) = effects.open_in_files.clone() {
        host.open_in_files(&source, section.as_deref());
    }
    effects
}
