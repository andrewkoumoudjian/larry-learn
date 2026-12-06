//! Throwaway probe: pdf-inspector markdown vs math-region LaTeX on a math-heavy textbook.
//!
//! `cargo run -p larry-kb --example probe -- <pdf> [page]`

use std::collections::BTreeMap;
use std::error::Error;
use std::time::Instant;

use pdf_inspector::types::ItemType;
use pdf_inspector::{PositionFrame, TextItem};

fn page_heights(bytes: &[u8]) -> Vec<f32> {
    let mut out = Vec::new();
    if let Ok(doc) = lopdf::Document::load_mem(bytes) {
        for (_num, id) in doc.get_pages() {
            let h = doc
                .get_object(id)
                .ok()
                .and_then(|o| o.as_dict().ok())
                .and_then(|d| d.get(b"MediaBox").ok())
                .and_then(|o| o.as_array().ok())
                .and_then(|a| {
                    let nums: Vec<f32> = a
                        .iter()
                        .filter_map(|v| {
                            v.as_float()
                                .ok()
                                .or_else(|| v.as_i64().ok().map(|n| n as f32))
                        })
                        .collect();
                    (nums.len() == 4).then(|| nums[3] - nums[1])
                })
                .unwrap_or(792.0);
            out.push(h);
        }
    }
    out
}

fn is_math_font(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["stix", "cmmi", "cmsy", "cmex", "msam", "msbm", "math", "symbol", "eufm"]
        .iter()
        .any(|k| n.contains(k))
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().cloned().unwrap_or_default();
    let only: Option<u32> = args.get(1).and_then(|p| p.parse().ok());
    let bytes = std::fs::read(&path)?;
    println!("pdf: {path} {} bytes", bytes.len());

    let t0 = Instant::now();
    let res = pdf_inspector::process_pdf_mem(&bytes)?;
    println!(
        "process_pdf_mem: {} ms | type {:?} conf {:.2} pages {} | md {} bytes",
        t0.elapsed().as_millis(),
        res.pdf_type,
        res.confidence,
        res.page_count,
        res.markdown.as_ref().map_or(0, |m| m.len())
    );

    let t0 = Instant::now();
    let pages = pdf_inspector::extract_pages_markdown_mem(&bytes, only.map(|p| vec![p]).as_deref())?;
    println!(
        "pages markdown: {} ms | {} pages | tables {} | columns {} | ocr {:?}",
        t0.elapsed().as_millis(),
        pages.pages.len(),
        pages.pages_with_tables.len(),
        pages.pages_with_columns.len(),
        pages.pages_needing_ocr
    );
    for pm in &pages.pages {
        if only.is_none_or(|p| p == pm.page + 1) {
            println!("\n=== markdown page {} ===\n{}", pm.page + 1, pm.markdown);
        }
    }

    let t0 = Instant::now();
    let all = pdf_inspector::extract_text_with_positions_mem(&bytes)?;
    let wanted: Vec<&TextItem> = all
        .iter()
        .filter(|i| only.is_none_or(|p| i.page == p))
        .collect();
    println!("\npositions: {} ms | {} items ({} wanted)", t0.elapsed().as_millis(), all.len(), wanted.len());

    let heights = page_heights(&bytes);
    let mut region_map: BTreeMap<u32, Vec<[f32; 4]>> = BTreeMap::new();
    let mut by_page: BTreeMap<u32, Vec<&TextItem>> = BTreeMap::new();
    for it in &wanted {
        if matches!(it.item_type, ItemType::Text) {
            by_page.entry(it.page).or_default().push(it);
        }
    }
    for line_items in by_page.values() {
        let mut cur: Vec<&TextItem> = Vec::new();
        fn flush(cur: &mut Vec<&TextItem>, region_map: &mut BTreeMap<u32, Vec<[f32; 4]>>, heights: &[f32]) {
            if cur.is_empty() {
                return;
            }
            let math_chars: usize = cur
                .iter()
                .filter(|i| is_math_font(&i.font))
                .map(|i| i.text.chars().count())
                .sum();
            let all_chars: usize = cur.iter().map(|i| i.text.chars().count()).sum();
            let page = cur[0].page;
            if all_chars > 0 && math_chars * 2 >= all_chars && math_chars >= 2 {
                let x1 = cur.iter().map(|i| i.x).fold(f32::MAX, f32::min);
                let y1 = cur.iter().map(|i| i.y).fold(f32::MAX, f32::min);
                let x2 = cur.iter().map(|i| i.x + i.width).fold(f32::MIN, f32::max);
                let y2 = cur.iter().map(|i| i.y + i.height).fold(f32::MIN, f32::max);
                let h = heights.get(page as usize - 1).copied().unwrap_or(792.0);
                region_map
                    .entry(page - 1)
                    .or_default()
                    .push([x1 - 1.5, h - y2 - 1.5, x2 + 1.5, h - y1 + 1.5]);
            }
            cur.clear();
        }
        for it in line_items {
            match cur.last() {
                Some(last) if (last.y - it.y).abs() <= it.font_size * 0.4 => cur.push(it),
                Some(_) => {
                    flush(&mut cur, &mut region_map, &heights);
                    cur.push(it);
                }
                None => cur.push(it),
            }
        }
        flush(&mut cur, &mut region_map, &heights);
    }
    let total: usize = region_map.values().map(|v| v.len()).sum();
    println!("math regions detected: {total} on {} pages", region_map.len());
    let regions: Vec<(u32, Vec<[f32; 4]>)> = region_map.into_iter().collect();
    let t0 = Instant::now();
    let out =
        pdf_inspector::extract_math_latex_in_regions_mem(&bytes, &regions, PositionFrame::Sheet)?;
    println!("math latex: {} ms", t0.elapsed().as_millis());
    let mut pass = 0;
    let mut gates: BTreeMap<String, usize> = BTreeMap::new();
    for pg in &out {
        for r in &pg.regions {
            *gates.entry(r.gate.as_str().to_string()).or_insert(0) += 1;
            if !r.latex.is_empty() {
                pass += 1;
                if only.is_some() || pass <= 20 {
                    println!("  p{} g{:4} {}", pg.page + 1, r.glyphs, r.latex);
                }
            }
        }
    }
    println!("latex produced for {pass}/{total} regions; gates {gates:?}");

    // The comparison baseline: pdf-extract's plain per-page text, same file, same machine.
    let started = Instant::now();
    match pdf_extract::extract_text_from_mem_by_pages(&bytes) {
        Ok(pages) => {
            let chars: usize = pages.iter().map(|p| p.chars().count()).sum();
            println!(
                "\nbaseline pdf-extract: {} ms, {} pages, {} chars",
                started.elapsed().as_millis(),
                pages.len(),
                chars
            );
            if let Some(page) = pages.get(288) {
                println!("  page 289 first 400 chars: {:?}", page.chars().take(400).collect::<String>());
            }
        }
        Err(error) => println!("\nbaseline pdf-extract failed: {error}"),
    }
    Ok(())
}
