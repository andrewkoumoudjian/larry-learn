//! Page rendering, page text and outlines through Darkline's engine (`reader-core`).
//!
//! [Darkline](https://github.com/anomalyco/darkline) is a PDF reader written in Rust on Rune; its
//! engine is a UI-free crate, linked here like any other. Its browser build is the same engine
//! inside the whole Darkline app, with no page-level interface, so the crate is what a host embeds.
//! There is no shared library to download and no lock to hold: a [`Pdf`] is cheap to clone and safe
//! to use from several threads at once, so a viewer worker, a citation highlight and an ingest crop
//! never wait for each other.
//!
//! Opening parses only the file's cross-reference table. Rendering a page is still tens of
//! milliseconds, so it belongs on a worker thread, never inside a frame. A malformed PDF can panic
//! inside a parser, so every entry here fences the call: a panic becomes this crate's error.
//!
//! The rectangles this module reports are **fractions of the page box** (`0.0..=1.0`, x right, y
//! down, top-left origin), so a viewer scales them by the size it draws the page at and never has
//! to carry the page's point size around. [`PageChars`] also carries that size in points, for a
//! caller that wants to work in PDF space.

use std::path::Path;

use reader_core::{CancelToken, Document, OutlineItem, PixelRect, RenderRequest, Size};

use crate::error::{Error, Result, catching};
use crate::kb::Kb;
use crate::types::OutlineEntry;

/// The widest page a viewer may ask for, in pixels.
const MAX_WIDTH: u32 = 3000;
/// The narrowest: a thumbnail is still a page.
const MIN_WIDTH: u32 = 64;
/// The most one render may allocate, so a hostile page fails instead of exhausting memory.
const MAX_BYTES: u64 = 96 * 1024 * 1024;
/// How many of a chunk's first characters are used to find it on its page.
const NEEDLE: usize = 64;
/// The most characters of a chunk a match may span.
const MATCH: usize = 1200;
/// The most rects one chunk's highlight is drawn with.
const MAX_RECTS: usize = 160;
/// Rasteriser threads inside one page's render, besides the calling one.
const MAX_THREADS: usize = 3;
/// The narrowest box a character is given, in points: a space set with no gap is still a character
/// a selection has to carry.
const HAIRLINE: f32 = 0.1;

/// A page's size in points, and its characters, each with the box it inks.
///
/// Rects are `[x1, y1, x2, y2]` in PDF points with a top-left origin — the convention
/// [`crate::types::Figure`]'s `bbox` uses, so one scale factor converts to pixels.
pub struct PageChars {
    /// The page's width in points.
    pub width: f32,
    /// The page's height in points.
    pub height: f32,
    /// Every character the page draws, in reading order, with a space between words and lines.
    pub chars: Vec<(char, [f32; 4])>,
}

/// An open PDF. Cheap to clone, and safe to share between threads.
#[derive(Clone)]
pub struct Pdf {
    document: Document,
}

impl Pdf {
    /// Open the PDF at `path`.
    ///
    /// The file is read, not mapped as `Document::open` would map a large one: a source can be
    /// replaced or removed while it is on screen, and a mapping makes that a failure on Windows and
    /// a crash anywhere the file is cut short.
    pub fn open(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|error| Error::io(path, error))?;
        catching("pdf open", || Ok(Self { document: Document::from_bytes(bytes, None).map_err(engine)? }))
    }

    /// How many pages it has.
    pub fn page_count(&self) -> u32 {
        self.document.page_count() as u32
    }

    /// The PDF's own outline (its bookmarks), flattened to `(level, title, page)`: what the source
    /// viewer's table of contents lists for a book the index has not seen, or one it has.
    pub fn outline(&self) -> Vec<OutlineEntry> {
        catching("pdf outline", || {
            let items = self.document.outline();
            let mut rows = Vec::new();
            OutlineItem::walk(&items, &mut rows, 1);
            Ok(rows
                .into_iter()
                .filter(|(_, item)| !item.title.trim().is_empty())
                .map(|(level, item)| OutlineEntry {
                    level: level as u32,
                    title: item.title.trim().to_owned(),
                    page: item.page.map(|page| page as u32 + 1),
                })
                .collect())
        })
        .unwrap_or_default()
    }

    /// The PDF's own title (its `Info` dictionary's `Title`), when it has a non-empty one.
    pub fn title(&self) -> Option<String> {
        catching("pdf title", || Ok(self.document.info().title))
            .ok()
            .flatten()
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty())
    }

    /// `page`'s (1-based) size in points, without reading its text.
    pub fn page_points(&self, page: u32) -> Result<[f32; 2]> {
        catching("pdf page size", || {
            let size = self.size(page)?;
            Ok([size.w, size.h])
        })
    }

    /// Render `page` (1-based) `width_px` wide to RGBA8 pixels: `(width, height, rgba)`.
    pub fn render_page(&self, page: u32, width_px: u32) -> Result<(u32, u32, Vec<u8>)> {
        catching("pdf render page", || {
            let width = width_px.clamp(MIN_WIDTH, MAX_WIDTH);
            let size = self.size(page)?;
            let scale = width as f32 / size.w;
            let (_, height) = RenderRequest::full_pixels(size, scale);
            // Exactly the width asked for: the engine rounds a page's pixels up, and a viewer that
            // gets one pixel more than it wanted never finds the bitmap it has.
            self.draw(page, scale, PixelRect::new(0, 0, width, height))
        })
    }

    /// `page`'s (1-based) characters with the box each inks, and the page's size in points.
    pub fn page_chars(&self, page: u32) -> Result<PageChars> {
        catching("pdf page text", || {
            let size = self.size(page)?;
            let text = self.document.text_page(index(page)).map_err(engine)?;
            let mut chars = Vec::with_capacity(text.chars.len() + text.lines.len());
            for line in &text.lines {
                for item in text.chars.get(line.chars.clone()).unwrap_or_default() {
                    let bounds = item.quad.bbox();
                    let rect = [bounds.x0, bounds.y0, bounds.x1.max(bounds.x0 + HAIRLINE), bounds.y1];
                    if rect.iter().all(|edge| edge.is_finite()) && rect[3] > rect[1] {
                        chars.push((item.c, rect));
                    }
                }
                // The engine keeps lines apart by their ranges alone. A quote is the characters
                // themselves, so the break is a space here, or two lines' words would run together.
                if !line.hyphenated && let Some((_, last)) = chars.last().copied() {
                    chars.push((' ', [last[2], last[1], last[2] + HAIRLINE, last[3]]));
                }
            }
            Ok(PageChars { width: size.w, height: size.h, chars })
        })
    }

    /// `rect` of `page`, in points, at `scale` pixels a point: `(width, height, rgba)`.
    pub(crate) fn render_points(&self, page: u32, rect: [f32; 4], scale: f32) -> Result<(u32, u32, Vec<u8>)> {
        catching("pdf crop", || {
            let (wide, tall) = RenderRequest::full_pixels(self.size(page)?, scale);
            let x0 = (rect[0] * scale).floor().clamp(0.0, wide as f32 - 1.0) as u32;
            let y0 = (rect[1] * scale).floor().clamp(0.0, tall as f32 - 1.0) as u32;
            let x1 = ((rect[2] * scale).ceil().max(0.0) as u32).clamp(x0 + 1, wide);
            let y1 = ((rect[3] * scale).ceil().max(0.0) as u32).clamp(y0 + 1, tall);
            self.draw(page, scale, PixelRect::new(x0, y0, x1 - x0, y1 - y0))
        })
    }

    /// `page`'s size in points; a page with no area is an error here, so no caller divides by it.
    fn size(&self, page: u32) -> Result<Size> {
        let size = self.document.page_size(index(page)).map_err(engine)?;
        if size.w > 0.0 && size.h > 0.0 && size.w.is_finite() && size.h.is_finite() {
            Ok(size)
        } else {
            Err(Error::Pdf(format!("page {page} has no size")))
        }
    }

    /// Draw `region` of `page`'s pixel grid at `scale`, onto white paper.
    fn draw(&self, page: u32, scale: f32, region: PixelRect) -> Result<(u32, u32, Vec<u8>)> {
        if u64::from(region.w) * u64::from(region.h) * 4 > MAX_BYTES {
            return Err(Error::Pdf(format!("page {page} is too large to draw at this size")));
        }
        let threads = std::thread::available_parallelism().map_or(0, |cores| (cores.get() - 1).min(MAX_THREADS));
        // Drawn directly: a display list is what a reader that tiles a page replays, and this
        // caller keeps the finished bitmap instead.
        let request = RenderRequest {
            display_list: false,
            ..RenderRequest::page(index(page), scale).region(region).threads(threads as u16)
        };
        let bitmap = self.document.render(&request, &CancelToken::new()).map_err(engine)?;
        Ok((bitmap.width, bitmap.height, bitmap.data))
    }
}

/// A 1-based page as the engine counts them.
fn index(page: u32) -> usize {
    page.saturating_sub(1) as usize
}

/// The engine's error as this crate's.
fn engine(error: reader_core::Error) -> Error {
    Error::Pdf(error.message)
}

/// The page a chunk is on, and the boxes its text inks there, as fractions of the page.
///
/// Best effort by design: a chunk's text is Markdown from the extractor and a page's text is the
/// renderer's, so the two are matched on letters and digits alone. The chunk's first [`NEEDLE`] of
/// them are looked for in the page, and the highlight then runs for as much of the chunk's own text
/// as [`MATCH`] allows — not for a fixed span past the needle. What comes back is one box per line
/// the match crosses. An empty list with a page is a normal answer: the chunk's text was not found
/// (a scanned page, a moved paragraph), and a source that is not a PDF has no page to draw on.
pub fn chunk_rects(kb: &Kb, chunk_id: &str) -> Result<(u32, Vec<[f32; 4]>)> {
    let chunk = kb
        .store()
        .chunk(chunk_id)?
        .ok_or_else(|| Error::NotFound(chunk_id.to_string()))?;
    let page = chunk.locator.pdf_pages.first().copied().unwrap_or(1);
    let meta = kb
        .store()
        .source(&chunk.source)?
        .ok_or_else(|| Error::NotFound(chunk.source.clone()))?;
    if meta.kind.is_text() {
        return Ok((page, Vec::new()));
    }
    let chars = Pdf::open(&kb.layout().root().join(&meta.path))?.page_chars(page)?;
    Ok((page, fractions(&chars, &chunk.text)))
}

/// The rects of `text` on `chars`' page, as fractions of the page box.
fn fractions(page: &PageChars, text: &str) -> Vec<[f32; 4]> {
    let (width, height) = (page.width.max(1.0), page.height.max(1.0));
    let matched = locate(page, &normalize(&body(text)).0);
    let mut rects = Vec::new();
    for rect in lines(page, &matched) {
        rects.push([
            (rect[0] / width).clamp(0.0, 1.0),
            (rect[1] / height).clamp(0.0, 1.0),
            (rect[2] / width).clamp(0.0, 1.0),
            (rect[3] / height).clamp(0.0, 1.0),
        ]);
    }
    rects
}

/// A chunk's text with its Markdown headings dropped and its lines joined into one run.
///
/// A heading is repeated in the page's running text dozens of times over a book, so it would anchor
/// the match before the paragraph it introduces.
fn body(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` as letters and digits, lowercased, with the index of the character each came from.
///
/// The index is a **character** index, because it is used to index [`PageChars::chars`]: a byte
/// offset would shift every highlight after the first non-ASCII glyph, and a page of calculus is
/// nothing but `∑`, `∫`, `≈` and `θ`.
fn normalize(text: &str) -> (Vec<char>, Vec<usize>) {
    let mut out = Vec::with_capacity(text.len());
    let mut from = Vec::with_capacity(text.len());
    for (index, character) in text.chars().enumerate() {
        for lower in character.to_lowercase() {
            if lower.is_alphanumeric() {
                out.push(lower);
                from.push(index);
            }
        }
    }
    (out, from)
}

/// The indices into `page.chars` that `want` covers, in order.
fn locate(page: &PageChars, want: &[char]) -> Vec<usize> {
    if want.len() < 8 {
        return Vec::new();
    }
    let page_text: String = page.chars.iter().map(|(character, _)| *character).collect();
    let (flat, from) = normalize(&page_text);
    let head = &want[..want.len().min(NEEDLE)];
    let Some(start) = flat.windows(head.len()).position(|window| window == head) else {
        return Vec::new();
    };
    // The chunk's own length bounds the highlight: a chunk is a section's worth of text, so [MATCH]
    // is a cap on a long paragraph, never a span of page the chunk does not contain.
    let span = want.len().min(MATCH);
    (start..start + span)
        .filter_map(|at| from.get(at).copied())
        .collect()
}

/// `matched` char indices merged into one box per line they sit on.
fn lines(page: &PageChars, matched: &[usize]) -> Vec<[f32; 4]> {
    let mut rects: Vec<[f32; 4]> = Vec::new();
    let mut line: Option<[f32; 4]> = None;
    let mut top = 0.0f32;
    for index in matched {
        let Some((_, rect)) = page.chars.get(*index) else { continue };
        // A new line starts when the box's top moves more than half a line.
        let new = match line {
            Some(_) => (rect[1] - top).abs() > (rect[3] - rect[1]).max(1.0) * 0.5,
            None => true,
        };
        if new {
            if let Some(done) = line.take() {
                rects.push(done);
            }
            top = rect[1];
            line = Some(*rect);
            continue;
        }
        if let Some(open) = line.as_mut() {
            open[0] = open[0].min(rect[0]);
            open[1] = open[1].min(rect[1]);
            open[2] = open[2].max(rect[2]);
            open[3] = open[3].max(rect[3]);
        }
    }
    if let Some(done) = line {
        rects.push(done);
    }
    rects.truncate(MAX_RECTS);
    rects
}
