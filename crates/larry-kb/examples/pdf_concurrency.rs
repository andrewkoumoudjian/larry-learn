//! PDFium end to end, in the app's shape: install the pinned library into a scratch directory on
//! first use, then open and render one page from four threads at once.
//!
//! ```text
//! TMPDIR=$PWD/target/tmp cargo run -p larry-kb --example pdf_concurrency -- \
//!   target/my-sandbox/library/linear-algebra/sources/linear-algebra-done-wrong.pdf
//! ```
//!
//! `PDFIUM_LIB_PATH` must be unset, so [`render::use_library_dir`] decides what loads: the
//! download, the sha256 check, the temporary file and the rename all run here, for real.
//!
//! Four threads at once is not decoration. PDFium is single-threaded and the app calls it from a
//! viewer worker, a citation highlight and an ingest crop at the same time, so this example is
//! where "one call at a time" is exercised — and where the pictures have to come back right.
//!
//! Everything it writes stays under `target/tmp/`.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::time::Instant;

use larry_kb::render;

/// The default book: the one in the sandbox the app is developed against.
const DEFAULT_PDF: &str = "target/my-sandbox/library/linear-algebra/sources/linear-algebra-done-wrong.pdf";

/// Every failure this example can hit, boxed.
type Problem = Box<dyn std::error::Error + Send + Sync>;

/// What one worker thread got back for the same page.
struct Shot {
    thread: usize,
    width: u32,
    points: [f32; 2],
    first_ms: u128,
    pixels: (u32, u32),
    rgba: Vec<u8>,
    ink: f64,
    chars: usize,
    page_png: PathBuf,
    region_png: PathBuf,
    region_bytes: usize,
    round_trip: bool,
    ms: u128,
}

fn main() -> Result<(), Problem> {
    let root = repo_root();
    let mut args = std::env::args().skip(1);
    let pdf_path = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join(DEFAULT_PDF));
    let out = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/tmp/pdf-concurrency"));
    // The app's own location for it, under the sandbox, so the download path is the one that ships.
    let home = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/tmp/pdfium-home"));
    let pdf = std::fs::read(&pdf_path)?;
    std::fs::create_dir_all(&out)?;

    println!("pdf: {} ({} bytes)", pdf_path.display(), pdf.len());
    println!(
        "PDFIUM_LIB_PATH: {}",
        std::env::var_os("PDFIUM_LIB_PATH").map_or_else(
            || "unset".to_string(),
            |value| value.to_string_lossy().to_string()
        )
    );
    println!(
        "pin: {} ({}, member lib/{})",
        larry_kb::pdfium::asset()?,
        larry_kb::pdfium::RELEASE,
        larry_kb::pdfium::LIBRARY
    );
    println!(
        "installing into: {} ({})",
        home.display(),
        if home.join(larry_kb::pdfium::LIBRARY).is_file() {
            "already installed"
        } else {
            "cold: this run downloads and installs it"
        }
    );
    render::use_library_dir(&home);

    // Four threads, the same page, one PDFium — and the first PDFium call of the whole process is
    // theirs, at the same moment, so the download and install are raced on purpose.
    let widths = [900u32, 900, 1400, 600];
    let pdf = Arc::new(pdf);
    let barrier = Arc::new(Barrier::new(widths.len() + 1));
    let mut workers = Vec::with_capacity(widths.len());
    for (thread, width) in widths.iter().copied().enumerate() {
        let pdf = Arc::clone(&pdf);
        let out = out.clone();
        let barrier = Arc::clone(&barrier);
        workers.push(std::thread::spawn(move || -> Result<Shot, Problem> {
            // Start together: without the one PDFium fence these four are inside it at once.
            barrier.wait();
            let started = Instant::now();
            let first = render::page_points(&pdf, 1)?;
            let first_ms = started.elapsed().as_millis();
            let (width_px, height_px, rgba) = render::render_page(&pdf, 1, width)?;
            let chars = render::page_chars(&pdf, 1)?.chars.len();
            let region = render::render_region(&pdf, 1, [0.08, 0.08, 0.92, 0.5], 900)?;
            let page_png = out.join(format!("page-1-{width}-t{thread}.png"));
            write_png(&page_png, width_px, height_px, &rgba)?;
            let region_png = out.join(format!("region-t{thread}.png"));
            std::fs::write(&region_png, &region)?;
            let (back_w, back_h, back_rgba) = read_png(&page_png)?;
            Ok(Shot {
                thread,
                width,
                points: first,
                first_ms,
                pixels: (width_px, height_px),
                ink: ink(&rgba),
                chars,
                page_png,
                region_png,
                region_bytes: region.len(),
                round_trip: (back_w, back_h) == (width_px, height_px) && back_rgba == rgba,
                rgba,
                ms: started.elapsed().as_millis(),
            })
        }));
    }
    barrier.wait();
    let mut shots = Vec::with_capacity(workers.len());
    for worker in workers {
        shots.push(worker.join().map_err(|_| "a PDFium worker panicked")??);
    }

    match larry_kb::pdfium::installed(&home) {
        Some(path) => println!(
            "library: {} ({} bytes), leftover .part files: {}",
            path.display(),
            std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0),
            parts_in(&home)
        ),
        None => println!("library: not installed"),
    }

    for shot in &shots {
        println!(
            "thread {}: first PDFium call {:.0} ms (page {:.1} x {:.1} pt) | {} px -> {}x{} px, {:.1}% ink, {:.0} ms | {} chars | page {} ({} bytes) | region {} ({} bytes) | png decodes back identical: {}",
            shot.thread,
            shot.first_ms as f64,
            shot.points[0],
            shot.points[1],
            shot.width,
            shot.pixels.0,
            shot.pixels.1,
            shot.ink,
            shot.ms as f64,
            shot.chars,
            shot.page_png.display(),
            std::fs::metadata(&shot.page_png).map(|meta| meta.len()).unwrap_or(0),
            shot.region_png.display(),
            shot.region_bytes,
            shot.round_trip
        );
    }
    // Threads 0 and 1 asked for the same width: the same page must not depend on who rendered it.
    println!(
        "threads 0 and 1 at {} px agree pixel for pixel: {}",
        shots[0].width,
        shots[0].rgba == shots[1].rgba
    );

    // A broken file through the same entries: the panic fence has to answer, not crash.
    let broken = &pdf[..pdf.len() / 3];
    println!("truncated to {} bytes, through the same entries:", broken.len());
    println!(
        "  page_count: {:?}",
        render::page_count(broken).map_err(|error| error.to_string())
    );
    println!("  title: {:?}", render::title(broken));
    println!("  outline: {} entries", render::outline(broken).len());
    println!(
        "  page_points: {:?}",
        render::page_points(broken, 1).map_err(|error| error.to_string())
    );
    println!(
        "  page_chars: {:?}",
        render::page_chars(broken, 1)
            .map(|chars| chars.chars.len())
            .map_err(|error| error.to_string())
    );
    println!(
        "  render_page: {:?}",
        render::render_page(broken, 1, 128)
            .map(|(width, height, _)| (width, height))
            .map_err(|error| error.to_string())
    );
    println!(
        "  render_region: {:?}",
        render::render_region(broken, 1, [0.1, 0.1, 0.5, 0.5], 400)
            .map(|png| png.len())
            .map_err(|error| error.to_string())
    );
    println!("survived the broken file: the process is still here");
    Ok(())
}

/// The repository root, so the default paths work from any working directory.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Install leftovers in `home`: an install that published its library leaves none.
fn parts_in(home: &Path) -> usize {
    std::fs::read_dir(home)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().ends_with(".part"))
                .count()
        })
        .unwrap_or(0)
}

/// Encode RGBA8 pixels as a PNG file.
fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), Problem> {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(rgba)?;
    }
    std::fs::write(path, &png)?;
    Ok(())
}

/// Decode a PNG file back to `(width, height, rgba)`.
fn read_png(path: &Path) -> Result<(u32, u32, Vec<u8>), Problem> {
    let bytes = std::fs::read(path)?;
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder.read_info()?;
    let size = reader.output_buffer_size().ok_or("png: no output buffer")?;
    let mut pixels = vec![0u8; size];
    let info = reader.next_frame(&mut pixels)?;
    pixels.truncate(info.buffer_size());
    Ok((info.width, info.height, pixels))
}

/// The share of a render that is not the page's white paper, as a percentage.
fn ink(rgba: &[u8]) -> f64 {
    let total = rgba.len() / 4;
    if total == 0 {
        return 0.0;
    }
    let marked = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] < 240 || pixel[1] < 240 || pixel[2] < 240)
        .count();
    marked as f64 * 100.0 / total as f64
}
