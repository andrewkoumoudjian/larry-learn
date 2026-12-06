//! Page rendering and page text through the pinned PDFium, loaded at runtime.
//!
//! The same story as [`crate::media`]: PDFium is a shared library fetched on demand
//! ([`crate::pdfium::ensure`] pins it by sha256), never linked and never bundled. `Pdfium::load()`
//! finds it through `PDFIUM_LIB_PATH`, the executable's directory, `target/pdfium` or the system.
//!
//! Everything here is synchronous and native-only, and every function is meant to run on a worker
//! thread: a page is 2–10 ms to render at screen size and a document is parsed from bytes on each
//! call, so no caller should do this inside a frame.
//!
//! The rectangles this module reports are **fractions of the page box** (`0.0..=1.0`, x right, y
//! down, top-left origin), so a viewer scales them by the size it draws the page at and never has
//! to carry the page's point size around. [`PageChars`] also carries that size in points, for a
//! caller that wants to work in PDF space.

use firecrawl_pdfium::{Pdfium, PixelFormat, RenderConfig};

use crate::error::{Error, Result};
use crate::kb::Kb;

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

/// A page's size in points, and its characters, each with the box it inks.
///
/// Rects are `[x1, y1, x2, y2]` in PDF points with a top-left origin — the convention
/// [`crate::types::Figure`]'s `bbox` uses, so one scale factor converts to pixels.
pub struct PageChars {
    /// The page's width in points.
    pub width: f32,
    /// The page's height in points.
    pub height: f32,
    /// Every character PDFium reports, in reading order.
    pub chars: Vec<(char, [f32; 4])>,
}

/// How many pages `pdf` has.
///
/// Read with `lopdf`, not PDFium, so a caller on the frame thread never loads (or fetches) it.
pub fn page_count(pdf: &[u8]) -> Result<u32> {
    let document = lopdf::Document::load_mem(pdf).map_err(|error| Error::Model(format!("pdf: {error}")))?;
    Ok(document.get_pages().len() as u32)
}

/// Render `page` (1-based) `width_px` wide to RGBA8 pixels: `(width, height, rgba)`.
pub fn render_page(pdf: &[u8], page: u32, width_px: u32) -> Result<(u32, u32, Vec<u8>)> {
    let width_px = width_px.clamp(MIN_WIDTH, MAX_WIDTH);
    let pdfium = library()?;
    let document = open(&pdfium, pdf)?;
    let handle = page_at(&document, page)?;
    let rendered = handle
        .render(
            &RenderConfig::new()
                .width(width_px)
                .pixel_format(PixelFormat::Rgba8)
                .max_output_bytes(MAX_BYTES),
        )
        .map_err(|error| Error::Model(format!("pdfium render {page}: {error}")))?;
    Ok((rendered.width(), rendered.height(), rendered.to_rgba8()))
}

/// `page`'s (1-based) characters with the box each inks, and the page's size in points.
pub fn page_chars(pdf: &[u8], page: u32) -> Result<PageChars> {
    let pdfium = library()?;
    let document = open(&pdfium, pdf)?;
    let handle = page_at(&document, page)?;
    let size = handle.size();
    let text = handle
        .text()
        .map_err(|error| Error::Model(format!("pdfium text {page}: {error}")))?;
    let mut chars = Vec::with_capacity(text.len());
    for item in text.chars() {
        let Some(character) = item.unicode else { continue };
        let bounds = item.loose_bounds;
        let rect = [
            bounds.left as f32,
            (size.height as f64 - bounds.top) as f32,
            bounds.right as f32,
            (size.height as f64 - bounds.bottom) as f32,
        ];
        if rect[2] > rect[0] && rect[3] > rect[1] {
            chars.push((character, rect));
        }
    }
    Ok(PageChars {
        width: size.width,
        height: size.height,
        chars,
    })
}

/// The page a chunk is on, and the boxes its text inks there, as fractions of the page.
///
/// Best effort by design: a chunk's text is Markdown from the extractor and a page's text is
/// PDFium's, so the two are matched on letters and digits alone — the chunk's first
/// [`NEEDLE`] of them are looked for in the page, and the match grows while the two agree, up to
/// [`MATCH`]. What comes back is one box per line the match crosses. An empty list with a page is
/// a normal answer: the chunk's text was not found (a scanned page, a moved paragraph).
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
    let path = kb.layout().root().join(&meta.path);
    let pdf = std::fs::read(&path).map_err(|error| Error::io(&path, error))?;
    let chars = page_chars(&pdf, page)?;
    Ok((page, fractions(&chars, &chunk.text)))
}

/// The rects of `text` on `chars`' page, as fractions of the page box.
fn fractions(page: &PageChars, text: &str) -> Vec<[f32; 4]> {
    let (width, height) = (page.width.max(1.0), page.height.max(1.0));
    let matched = locate(page, &needle(text));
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

/// A chunk's text as matchable letters and digits: Markdown headings and marks dropped, lowercased.
fn needle(text: &str) -> String {
    let body = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join(" ");
    normalize(&body).0.into_iter().take(NEEDLE).collect()
}

/// `text` as letters and digits, lowercased, with the index of the character each came from.
fn normalize(text: &str) -> (Vec<char>, Vec<usize>) {
    let mut out = Vec::with_capacity(text.len());
    let mut from = Vec::with_capacity(text.len());
    for (index, character) in text.char_indices() {
        for lower in character.to_lowercase() {
            if lower.is_alphanumeric() {
                out.push(lower);
                from.push(index);
            }
        }
    }
    (out, from)
}

/// The indices into `page.chars` that `needle` covers, in order.
fn locate(page: &PageChars, needle: &str) -> Vec<usize> {
    let bytes: Vec<char> = needle.chars().collect();
    if bytes.len() < 8 {
        return Vec::new();
    }
    let page_text: String = page.chars.iter().map(|(character, _)| *character).collect();
    let (flat, from) = normalize(&page_text);
    let Some(start) = flat.windows(bytes.len()).position(|window| window == bytes.as_slice()) else {
        return Vec::new();
    };
    // Grow from the needle while the page still says what the chunk says.
    let mut found = Vec::new();
    for offset in 0..MATCH {
        let Some(character) = flat.get(start + offset) else { break };
        found.push(from[start + offset]);
        if character.is_whitespace() {
            // Never a boundary: normalized text has no whitespace.
            break;
        }
    }
    found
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

/// Where the app keeps its own pinned PDFium ([`use_library_dir`]); unset, the discovery chain
/// above applies.
static LIBRARY_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Renders through the pinned PDFium under `dir`, fetching it there on first use
/// ([`crate::pdfium::ensure`]): an installed app has no `PDFIUM_LIB_PATH` and no `target/pdfium`.
/// The first call wins.
pub fn use_library_dir(dir: &std::path::Path) {
    LIBRARY_DIR.get_or_init(|| dir.to_path_buf());
}

/// PDFium, loaded once per process at most (`Pdfium::load` keeps its own instance).
fn library() -> Result<Pdfium> {
    if std::env::var_os("PDFIUM_LIB_PATH").is_none()
        && let Some(dir) = LIBRARY_DIR.get()
    {
        crate::pdfium::ensure(dir)?;
        return Pdfium::load_from_directory(dir).map_err(|error| Error::Model(format!("pdfium: {error}")));
    }
    Pdfium::load().map_err(|error| Error::Model(format!("pdfium: {error}")))
}

/// `pdf` open in memory.
fn open(pdfium: &Pdfium, pdf: &[u8]) -> Result<firecrawl_pdfium::PdfDocument> {
    pdfium
        .load_document(pdf.to_vec(), None)
        .map_err(|error| Error::Model(format!("pdfium: {error}")))
}

/// `page` (1-based) of `document`.
fn page_at<'a>(
    document: &'a firecrawl_pdfium::PdfDocument,
    page: u32,
) -> Result<firecrawl_pdfium::PdfPage<'a>> {
    document
        .page(page.saturating_sub(1) as usize)
        .map_err(|error| Error::Model(format!("pdfium page {page}: {error}")))
}

/// The PDF's own outline (its bookmarks), flattened to `(level, title, page)`: what the source
/// viewer's table of contents lists for a book the index has not seen, or one it has.
pub fn outline(pdf: &[u8]) -> Vec<crate::types::OutlineEntry> {
    lopdf::Document::load_mem(pdf).map(|doc| crate::extract::outline_of(&doc)).unwrap_or_default()
}

/// The PDF's own title (its `Info` dictionary's `Title`), when it has a non-empty one.
pub fn title(pdf: &[u8]) -> Option<String> {
    let doc = lopdf::Document::load_mem(pdf).ok()?;
    let info = doc.trailer.get(b"Info").ok()?;
    let info = match info {
        lopdf::Object::Reference(id) => doc.get_object(*id).ok()?,
        other => other,
    };
    let title = info.as_dict().ok()?.get(b"Title").ok()?;
    let text = lopdf::decode_text_string(title).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
