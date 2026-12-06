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
//! Two things keep that safe when several workers ask at once. PDFium is single-threaded, so every
//! function that touches it holds one process-wide lock for its whole duration — load, document and
//! page ops together, not one FFI call at a time. And any malformed PDF can panic inside `lopdf` or
//! a PDFium wrapper, so every entry here fences the parse: a panic becomes this crate's error.
//!
//! The rectangles this module reports are **fractions of the page box** (`0.0..=1.0`, x right, y
//! down, top-left origin), so a viewer scales them by the size it draws the page at and never has
//! to carry the page's point size around. [`PageChars`] also carries that size in points, for a
//! caller that wants to work in PDF space.

use std::sync::{Mutex, MutexGuard};

use firecrawl_pdfium::{Pdfium, PixelFormat, RenderConfig};

use crate::error::{Error, Result, catching};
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

/// PDFium is single-threaded: one caller at a time, process-wide, or its document and page handles
/// race. Every function here that touches the library takes this for its whole duration — the load,
/// the document and the page ops together — so two threads are never inside it at once, whatever
/// number of viewer workers, highlight lookups or ingest crops are running.
static PDFIUM: Mutex<()> = Mutex::new(());

/// The one fence around PDFium.
///
/// A panic while holding it poisons the mutex, and the poison is ignored on purpose, as
/// `firecrawl-pdfium` ignores its own: PDFium's C side is consistent after a panic (a call either
/// completed or never started), so one malformed page must not disable rendering for the rest of
/// the process.
pub(crate) fn exclusive() -> MutexGuard<'static, ()> {
    PDFIUM.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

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
    catching("pdf page count", || {
        let document =
            lopdf::Document::load_mem(pdf).map_err(|error| Error::Model(format!("pdf: {error}")))?;
        Ok(document.get_pages().len() as u32)
    })
}

/// Render `page` (1-based) `width_px` wide to RGBA8 pixels: `(width, height, rgba)`.
pub fn render_page(pdf: &[u8], page: u32, width_px: u32) -> Result<(u32, u32, Vec<u8>)> {
    catching("pdf render page", || {
        let _only = exclusive();
        render_page_at(pdf, page, width_px)
    })
}

/// [`render_page`] with [`PDFIUM`] already held.
fn render_page_at(pdf: &[u8], page: u32, width_px: u32) -> Result<(u32, u32, Vec<u8>)> {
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
    catching("pdf page text", || {
        let _only = exclusive();
        page_chars_at(pdf, page)
    })
}

/// [`page_chars`] with [`PDFIUM`] already held.
fn page_chars_at(pdf: &[u8], page: u32) -> Result<PageChars> {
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
/// PDFium's, so the two are matched on letters and digits alone. The chunk's first [`NEEDLE`] of
/// them are looked for in the page, and the highlight then runs for as much of the chunk's own text
/// as [`MATCH`] allows — not for a fixed span past the needle. What comes back is one box per line
/// the match crosses. An empty list with a page is a normal answer: the chunk's text was not found
/// (a scanned page, a moved paragraph), and a source that is not a PDF has no page to draw on.
pub fn chunk_rects(kb: &Kb, chunk_id: &str) -> Result<(u32, Vec<[f32; 4]>)> {
    catching("pdf chunk highlight", || {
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
        let path = kb.layout().root().join(&meta.path);
        let pdf = std::fs::read(&path).map_err(|error| Error::io(&path, error))?;
        let chars = page_chars(&pdf, page)?;
        Ok((page, fractions(&chars, &chunk.text)))
    })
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

/// Where the app keeps its own pinned PDFium ([`use_library_dir`]); unset, the discovery chain
/// above applies.
static LIBRARY_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Renders through the pinned PDFium under `dir`, fetching it there on first use
/// ([`crate::pdfium::ensure`]): an installed app has no `PDFIUM_LIB_PATH` and no `target/pdfium`.
/// The first call wins.
pub fn use_library_dir(dir: &std::path::Path) {
    LIBRARY_DIR.get_or_init(|| dir.to_path_buf());
}

/// The loaded library, once one of the paths above has produced it. [`Pdfium`] is itself a handle
/// to the process-wide instance `firecrawl-pdfium` keeps, so this only skips the install check and
/// the path canonicalize on every call.
static LOADED: std::sync::OnceLock<Pdfium> = std::sync::OnceLock::new();

/// PDFium, loaded once per process at most (`Pdfium::load` keeps its own instance).
///
/// Called only with [`PDFIUM`] held: the first load here is what downloads and installs the pinned
/// library, and a second thread must not find a library the first is still writing.
fn library() -> Result<Pdfium> {
    if let Some(pdfium) = LOADED.get() {
        return Ok(*pdfium);
    }
    let pdfium = if std::env::var_os("PDFIUM_LIB_PATH").is_none()
        && let Some(dir) = LIBRARY_DIR.get()
    {
        crate::pdfium::ensure(dir)?;
        Pdfium::load_from_directory(dir).map_err(|error| Error::Model(format!("pdfium: {error}")))?
    } else {
        Pdfium::load().map_err(|error| Error::Model(format!("pdfium: {error}")))?
    };
    Ok(*LOADED.get_or_init(|| pdfium))
}

/// The one PDFium instance for the process, and the file it was loaded from, loading it if needed.
///
/// This is the crate's single loader: the source viewer, a highlight lookup and ingest's figure
/// crops all come through here, so whichever asks first decides which library the process has and
/// every other caller reuses it. `firecrawl-pdfium` keeps one instance per process and answers
/// `Error::AlreadyLoaded` to a second path — the trap [`crate::media`]'s own load fell into — so
/// `explicit` is honoured only while nothing is loaded.
///
/// Returns with [`PDFIUM`] released: a caller that renders takes the fence again for itself.
pub(crate) fn library_and_path(
    explicit: Option<&std::path::Path>,
) -> Result<(Pdfium, std::path::PathBuf)> {
    let loaded = {
        let _only = exclusive();
        match LOADED.get() {
            Some(loaded) => *loaded,
            None => {
                let pdfium = match explicit {
                    Some(path) => Pdfium::load_from_path(path)
                        .map_err(|error| Error::Model(format!("pdfium: {error}")))?,
                    None => library()?,
                };
                *LOADED.get_or_init(|| pdfium)
            }
        }
    };
    let path = loaded
        .loaded_from()
        .map_or_else(std::path::PathBuf::new, std::path::Path::to_path_buf);
    Ok((loaded, path))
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
    catching("pdf outline", || {
        let doc = lopdf::Document::load_mem(pdf)?;
        Ok(crate::extract::outline_of(&doc))
    })
    .unwrap_or_default()
}

/// The PDF's own title (its `Info` dictionary's `Title`), when it has a non-empty one.
pub fn title(pdf: &[u8]) -> Option<String> {
    catching("pdf title", || Ok(read_title(&lopdf::Document::load_mem(pdf)?)))
        .ok()
        .flatten()
}

/// `doc`'s `Info`/`Title`, when it has a non-empty one.
fn read_title(doc: &lopdf::Document) -> Option<String> {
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

/// One stroke's outline to paint into a region crop, and the colour to fill it.
///
/// `polygon` is in page fractions — the unit a region's `rect` is in — so a caller that drew the
/// stroke on the page can pass `larry-sources`' `ink::outline(points, width)` straight through.
pub struct Ink {
    /// The outline, as page fractions, in order.
    pub polygon: Vec<[f32; 2]>,
    /// The fill, straight alpha: the ink's own colour on the sheet.
    pub rgba: [u8; 4],
}

/// The long side a region crop lands at, at most.
const MAX_REGION: u32 = 2400;
/// The smallest region crop: a scribble in a corner is still a picture.
const MIN_REGION: u32 = 160;

/// `page`'s size in points, without extracting its text: what a region crop sizes itself from.
pub fn page_points(pdf: &[u8], page: u32) -> Result<[f32; 2]> {
    catching("pdf page size", || {
        let _only = exclusive();
        page_points_at(pdf, page)
    })
}

/// [`page_points`] with [`PDFIUM`] already held.
fn page_points_at(pdf: &[u8], page: u32) -> Result<[f32; 2]> {
    let pdfium = library()?;
    let document = open(&pdfium, pdf)?;
    let handle = page_at(&document, page)?;
    let size = handle.size();
    Ok([size.width.max(1.0), size.height.max(1.0)])
}

/// `rect` of `page` as a PNG, its long side about `max_px` pixels.
///
/// `rect` is `[x0, y0, x1, y1]` in page fractions, top-left origin — the unit an annotation's
/// `ink_bounds` answers in — and is clamped to the page, so a stroke drawn over the edge still
/// crops to something.
pub fn render_region(pdf: &[u8], page: u32, rect: [f32; 4], max_px: u32) -> Result<Vec<u8>> {
    render_region_with(pdf, page, rect, max_px, &[])
}

/// [`render_region`] with the learner's ink painted into the crop, so a picture of a drawing shows
/// the circles and arrows and not just the printed page under them.
///
/// The ink is filled with a scanline pass, nonzero, straight alpha: this crate has no rasterizer
/// and a stroke is a closed polygon, so a polygon fill is the whole of what is needed. Filled
/// after the crop, so a stroke that runs past the region is cut at its edge as paper would.
pub fn render_region_with(pdf: &[u8], page: u32, rect: [f32; 4], max_px: u32, ink: &[Ink]) -> Result<Vec<u8>> {
    catching("pdf render region", || {
        let _only = exclusive();
        let rect = clamp_rect(rect);
        let [page_w, page_h] = page_points_at(pdf, page)?;
        let aspect = (page_h / page_w).max(0.05);
        let (span_x, span_y) = ((rect[2] - rect[0]).max(0.02), (rect[3] - rect[1]).max(0.02));
        // The crop's longer side is `span_y * aspect` of the page's width when the region is tall.
        let long = span_x.max(span_y * aspect);
        let want = ((max_px.clamp(MIN_REGION, MAX_REGION) as f32) / long).round() as u32;
        let (width, height, rgba) = render_page_at(pdf, page, want)?;
        let (left, top, right, bottom) = crop_box(&rect, width, height);
        let (crop_w, crop_h) = (right - left, bottom - top);
        if crop_w == 0 || crop_h == 0 {
            return Err(Error::Model(format!("pdfium crop {page}: the region is off the page")));
        }
        let mut crop = Vec::with_capacity((crop_w * crop_h * 4) as usize);
        for row in top..bottom {
            let start = ((row * width + left) * 4) as usize;
            let end = start + (crop_w * 4) as usize;
            if end <= rgba.len() {
                crop.extend_from_slice(&rgba[start..end]);
            }
        }
        for piece in ink {
            paint(&mut crop, crop_w, crop_h, &rect, piece);
        }
        crate::media::encode_png(crop_w, crop_h, &crop)
    })
}

/// A region clamped to the page, with a minimum span so a dot still crops.
fn clamp_rect(rect: [f32; 4]) -> [f32; 4] {
    let x0 = rect[0].min(rect[2]).clamp(0.0, 1.0);
    let y0 = rect[1].min(rect[3]).clamp(0.0, 1.0);
    let x1 = rect[0].max(rect[2]).clamp(0.0, 1.0);
    let y1 = rect[1].max(rect[3]).clamp(0.0, 1.0);
    [x0, y0, x1.max(x0 + 0.01).min(1.0), y1.max(y0 + 0.01).min(1.0)]
}

/// The region's pixel box in a `width` × `height` render: `(left, top, right, bottom)`.
fn crop_box(rect: &[f32; 4], width: u32, height: u32) -> (u32, u32, u32, u32) {
    let at = |fraction: f32, of: u32| ((fraction * of as f32).round() as u32).min(of);
    let left = at(rect[0], width);
    let top = at(rect[1], height);
    let right = at(rect[2], width).max(left + 1).min(width);
    let bottom = at(rect[3], height).max(top + 1).min(height);
    (left, top, right, bottom)
}

/// Fill one stroke's polygon into `crop`, mapped from page fractions through `rect`.
fn paint(crop: &mut [u8], width: u32, height: u32, rect: &[f32; 4], piece: &Ink) {
    if piece.polygon.len() < 3 {
        return;
    }
    let (span_x, span_y) = ((rect[2] - rect[0]).max(1e-4), (rect[3] - rect[1]).max(1e-4));
    let points: Vec<[f32; 2]> = piece
        .polygon
        .iter()
        .map(|[x, y]| [(x - rect[0]) / span_x * width as f32, (y - rect[1]) / span_y * height as f32])
        .collect();
    // Each crossing carries its edge's direction, and a span is inside while the running winding
    // is nonzero: a freehand outline crosses itself at its caps and sharp turns, which even-odd
    // would punch out as holes (the page draws it the same way, `Shape::fill_path`).
    let mut crossings: Vec<(f32, i32)> = Vec::with_capacity(8);
    for row in 0..height {
        let at = row as f32 + 0.5;
        crossings.clear();
        for index in 0..points.len() {
            let (a, b) = (points[index], points[(index + 1) % points.len()]);
            if (a[1] <= at) != (b[1] <= at) {
                let t = (at - a[1]) / (b[1] - a[1]);
                crossings.push((a[0] + t * (b[0] - a[0]), if b[1] > a[1] { 1 } else { -1 }));
            }
        }
        if crossings.len() < 2 {
            continue;
        }
        crossings.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut winding = 0;
        for pair in crossings.windows(2) {
            winding += pair[0].1;
            if winding == 0 {
                continue;
            }
            let start = pair[0].0.floor().max(0.0) as u32;
            let end = (pair[1].0.ceil().max(0.0) as u32).min(width);
            for column in start..end {
                let at = ((row * width + column) * 4) as usize;
                if let Some(pixel) = crop.get_mut(at..at + 4) {
                    blend(pixel, piece.rgba);
                }
            }
        }
    }
}

/// `src` over one straight-alpha pixel.
fn blend(pixel: &mut [u8], src: [u8; 4]) {
    let alpha = u16::from(src[3]);
    if alpha == 0 {
        return;
    }
    let keep = 255 - alpha;
    for channel in 0..3 {
        let under = u16::from(pixel[channel]);
        pixel[channel] = ((u16::from(src[channel]) * alpha + under * keep) / 255) as u8;
    }
    pixel[3] = 255;
}
