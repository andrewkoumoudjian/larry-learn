//! Figure crops, as PNG files in the index's media folder.
//!
//! The page itself is [`crate::render`]'s: a crop asks the engine for its own rectangle and nothing
//! else of the page is drawn.

use std::path::Path;

use crate::error::{Error, Result};
use crate::render::Pdf;

/// Long side of a crop's page, in pixels. LearnHarness caps its figure crops here too.
pub const CROP_LONG_SIDE: u32 = 1600;

/// Crop `rect` of `page` (points, top-left origin) to a PNG file, creating the directory. Returns
/// the file's size in bytes.
///
/// The page is scaled so its long side hits [`CROP_LONG_SIDE`]. The figure box is already in page
/// space with a top-left origin (`kb::figure_box` converts pdf-inspector's bottom-left y), so there
/// is no flip here.
pub fn crop_png(pdf: &Pdf, page: u32, rect: [f32; 4], target: &Path) -> Result<u64> {
    let [width, height] = pdf.page_points(page)?;
    let scale = (CROP_LONG_SIDE as f32 / width.max(height).max(1.0)).clamp(1.0, 300.0 / 72.0);
    let (width, height, pixels) = pdf.render_points(page, rect, scale)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|error| Error::io(parent, error))?;
    }
    let png = encode_png(width, height, &pixels)?;
    std::fs::write(target, &png).map_err(|error| Error::io(target, error))?;
    Ok(png.len() as u64)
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
