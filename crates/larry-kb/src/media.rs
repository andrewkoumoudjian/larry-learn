//! Figure and formula crops through PDFium, loaded at runtime.
//!
//! PDFium is not linked and not bundled: it is a shared library fetched on demand (7.3 MiB
//! `libpdfium.so`, pinned by sha256 — the same binary `firecrawl-pdfium` pins). When it is missing,
//! ingestion still works: crops are skipped and reported as zero.
//!
//! The library itself is [`crate::render`]'s: one process-wide instance and one fence, however many
//! callers ask for a page. Loading a second path beside it is what `firecrawl-pdfium` answers
//! `Error::AlreadyLoaded` to, so nothing here touches the discovery chain directly.

use std::path::{Path, PathBuf};

use firecrawl_pdfium::{Pdfium, RenderConfig};

use crate::error::{Error, Result};

/// Long side of a crop, in pixels. LearnHarness caps its figure crops here too.
pub const CROP_LONG_SIDE: u32 = 1600;

/// A rendering context, when PDFium could be loaded.
pub struct Renderer {
    pdfium: Pdfium,
    source: PathBuf,
}

impl Renderer {
    /// The process's PDFium, from `explicit`, the `PDFIUM_LIB_PATH` variable, or the pinned library
    /// under the app's data directory ([`crate::render::use_library_dir`]), in that order.
    ///
    /// Returns `Ok(None)` when no library is installed: callers degrade to text-only ingestion.
    ///
    /// `explicit` wins only while nothing is loaded: the source viewer usually asks for a page
    /// first, and its library — the pinned one under the app's data directory, which
    /// `Pdfium::load`'s discovery does not know about — is then the whole process's, crops included.
    pub fn open(explicit: Option<&Path>) -> Result<Option<Self>> {
        match (crate::render::library_and_path(explicit), explicit) {
            (Ok((pdfium, source)), _) => Ok(Some(Self { pdfium, source })),
            (Err(_), None) => Ok(None),
            (Err(error), Some(_)) => Err(error),
        }
    }

    /// The library file this renderer loaded.
    pub fn library(&self) -> &Path {
        &self.source
    }

    /// Render one page area to RGBA pixels, with the page scaled so its long side hits
    /// [`CROP_LONG_SIDE`].
    pub fn crop_rgba(
        &self,
        bytes: &[u8],
        page: u32,
        rect: [f32; 4],
    ) -> Result<(u32, u32, Vec<u8>)> {
        crate::error::catching("pdfium crop", || {
            let _only = crate::render::exclusive();
            self.crop_at(bytes, page, rect)
        })
    }

    /// [`crop_rgba`](Self::crop_rgba) with the one PDFium fence already held.
    fn crop_at(&self, bytes: &[u8], page: u32, rect: [f32; 4]) -> Result<(u32, u32, Vec<u8>)> {
        let document = self
            .pdfium
            .load_document(bytes.to_vec(), None)
            .map_err(|error| Error::Model(format!("pdfium: {error}")))?;
        let index = page.saturating_sub(1) as usize;
        let handle = document
            .page(index)
            .map_err(|error| Error::Model(format!("pdfium page {page}: {error}")))?;
        let size = handle.size();
        let long_side = size.width.max(size.height).max(1.0);
        let scale = (CROP_LONG_SIDE as f32 / long_side).clamp(1.0, 300.0 / 72.0);
        let rendered = handle
            .render(&RenderConfig::new().scale(scale).pixel_format(firecrawl_pdfium::PixelFormat::Rgba8))
            .map_err(|error| Error::Model(format!("pdfium render {page}: {error}")))?;
        let pixels = rendered.to_rgba8();
        let width = rendered.width();
        let height = rendered.height();

        // One scale per axis, and no flip: the figure box is already in page space with a top-left
        // origin (`kb::figure_box` converts pdf-inspector's bottom-left y), and `to_rgba8` rows run
        // top to bottom. Flipping y again here mirrored every crop onto the wrong half of the page.
        let across = width as f32 / size.width.max(1.0);
        let down = height as f32 / size.height.max(1.0);
        let x1 = (rect[0] * across).floor().clamp(0.0, width as f32 - 1.0) as u32;
        let y1 = (rect[1] * down).floor().clamp(0.0, height as f32 - 1.0) as u32;
        let x2 = (rect[2] * across)
            .ceil()
            .max(x1 as f32 + 1.0)
            .min(width as f32) as u32;
        let y2 = (rect[3] * down)
            .ceil()
            .max(y1 as f32 + 1.0)
            .min(height as f32) as u32;
        let (crop_w, crop_h) = (x2.saturating_sub(x1), y2.saturating_sub(y1));
        let mut out = Vec::with_capacity((crop_w * crop_h * 4) as usize);
        for row in y1..y1 + crop_h {
            let start = ((row * width + x1) * 4) as usize;
            let end = start + (crop_w * 4) as usize;
            if end <= pixels.len() {
                out.extend_from_slice(&pixels[start..end]);
            }
        }
        Ok((crop_w, crop_h, out))
    }

    /// Crop to a PNG file, creating the directory. Returns the file's size in bytes.
    pub fn crop_png(
        &self,
        bytes: &[u8],
        page: u32,
        rect: [f32; 4],
        target: &Path,
    ) -> Result<u64> {
        let (width, height, pixels) = self.crop_rgba(bytes, page, rect)?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| Error::io(parent, error))?;
        }
        let png = encode_png(width, height, &pixels)?;
        std::fs::write(target, &png).map_err(|error| Error::io(target, error))?;
        Ok(png.len() as u64)
    }
}

/// Encode RGBA8 pixels as a PNG.
pub(crate) fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|error| Error::Model(format!("png: {error}")))?;
        writer
            .write_image_data(rgba)
            .map_err(|error| Error::Model(format!("png: {error}")))?;
    }
    Ok(out)
}
