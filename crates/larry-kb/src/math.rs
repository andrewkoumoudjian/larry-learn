//! Math regions: find them from the fonts, turn them into LaTeX with pdf-inspector, put them back
//! into the page Markdown as `$…$` / `$$…$$`.
//!
//! pdf-inspector's Markdown flattens formulas (`sin ⎛⎝ x 3⎞⎠`, fraction bars as `<u>` spans). Its
//! `math` module reads the same glyphs and rebuilds one line of LaTeX per region, gated on the region
//! really being set in math fonts. Fractions, radicals, matrices and multi-line displays are not
//! rebuilt: those keep a crop (see [`crate::media`]) and are reported as rejected.

use std::collections::BTreeMap;
use std::time::Instant;

use pdf_inspector::types::ItemType;
use pdf_inspector::{PositionFrame, TextItem};

use crate::error::Result;
use crate::extract::PdfExtract;

/// One formula region, as found and (maybe) read.
#[derive(Debug, Clone)]
pub struct MathSpan {
    /// 1-based PDF page.
    pub page: u32,
    /// Region box in PDF points, top-left origin: `[x1, y1, x2, y2]`.
    pub rect: [f32; 4],
    /// The glyphs as the extractor saw them, used to find the run in the Markdown.
    pub raw: String,
    /// The LaTeX, empty when the gate refused the region.
    pub latex: String,
    /// `pass`, `no_glyphs`, `invisible`, `unmapped`, `non_math_fonts`.
    pub gate: String,
    /// Whether the region is a display (its own line), not inline prose.
    pub display: bool,
    /// Visible glyphs in the region.
    pub glyphs: usize,
}

/// The result of one formula pass.
#[derive(Debug, Default)]
pub struct MathRepair {
    /// Every region found, accepted or not.
    pub spans: Vec<MathSpan>,
    /// Regions whose LaTeX was written into the Markdown.
    pub replaced: usize,
    /// Per-page Markdown after replacement.
    pub pages: BTreeMap<u32, String>,
    /// Milliseconds spent on the pass.
    pub ms: u128,
}

/// Font families that mean "math" in a born-digital textbook.
///
/// STIX and the Computer Modern math families are the two that show up in practice; the rest are the
/// usual TeX bolt-ons. The test is on the whole name because subsets prefix it (`PXAAAJ+LiberationSerif`).
const MATH_FONTS: [&str; 14] = [
    "stix", "cmmi", "cmsy", "cmex", "msam", "msbm", "math", "mtmi", "mtsy", "eufm", "rsfs", "lasy",
    "wasy", "symbol",
];

fn is_math_font(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    MATH_FONTS.iter().any(|key| lower.contains(key))
}

/// Read every formula region of a document and return the repaired Markdown per page.
pub fn repair(bytes: &[u8], extract: &PdfExtract) -> Result<MathRepair> {
    let started = Instant::now();
    let mut out = MathRepair::default();
    let regions = regions_of(extract, &mut out.spans);
    if regions.is_empty() {
        out.pages = extract
            .pages
            .iter()
            .map(|p| (p.page, p.markdown.clone()))
            .collect();
        out.ms = started.elapsed().as_millis();
        return Ok(out);
    }

    let asked: Vec<(u32, Vec<[f32; 4]>)> = regions
        .iter()
        .map(|(page, rects)| (page - 1, rects.clone()))
        .collect();
    let read = pdf_inspector::extract_math_latex_in_regions_mem(bytes, &asked, PositionFrame::Sheet)?;
    let mut by_page: BTreeMap<u32, Vec<(usize, String, String)>> = BTreeMap::new();
    let mut span_cursor = 0usize;
    for page_result in &read {
        for region in &page_result.regions {
            let index = span_cursor;
            span_cursor += 1;
            if let Some(span) = out.spans.get_mut(index) {
                span.latex = region.latex.trim().to_string();
                span.gate = region.gate.as_str().to_string();
                span.glyphs = region.glyphs;
                if !span.latex.is_empty() {
                    by_page.entry(span.page).or_default().push((
                        index,
                        span.raw.clone(),
                        span.latex.clone(),
                    ));
                }
            }
        }
    }

    for page in &extract.pages {
        let mut markdown = page.markdown.clone();
        if let Some(spans) = by_page.get(&page.page) {
            for (index, raw, latex) in spans {
                let display = out.spans.get(*index).is_some_and(|s| s.display);
                if let Some(replaced) = replace_math(&markdown, raw, latex, display) {
                    markdown = replaced;
                    out.replaced += 1;
                }
            }
        }
        out.pages.insert(page.page, markdown);
    }
    out.ms = started.elapsed().as_millis();
    Ok(out)
}

/// Group positioned text into formula regions: a maximal run on one baseline that is mostly math.
fn regions_of(extract: &PdfExtract, spans: &mut Vec<MathSpan>) -> Vec<(u32, Vec<[f32; 4]>)> {
    let mut regions: Vec<(u32, Vec<[f32; 4]>)> = Vec::new();
    let mut page = 0u32;
    let mut line: Vec<&TextItem> = Vec::new();
    for item in extract.items.iter() {
        if !matches!(item.item_type, ItemType::Text) {
            continue;
        }
        if item.page != page {
            flush_line(extract, &mut line, spans, &mut regions);
            page = item.page;
        }
        match line.last() {
            Some(last) if (last.y - item.y).abs() <= item.font_size * 0.4 => line.push(item),
            Some(_) => {
                flush_line(extract, &mut line, spans, &mut regions);
                line.push(item);
            }
            None => line.push(item),
        }
    }
    flush_line(extract, &mut line, spans, &mut regions);
    regions
}

fn flush_line(
    extract: &PdfExtract,
    line: &mut Vec<&TextItem>,
    spans: &mut Vec<MathSpan>,
    regions: &mut Vec<(u32, Vec<[f32; 4]>)>,
) {
    if line.is_empty() {
        return;
    }
    let math_chars: usize = line
        .iter()
        .filter(|i| is_math_font(&i.font))
        .map(|i| i.text.chars().count())
        .sum();
    let all_chars: usize = line.iter().map(|i| i.text.chars().count()).sum();
    let page = line[0].page;
    let mostly_math = all_chars > 0 && math_chars * 2 >= all_chars && math_chars >= 2;
    if mostly_math {
        let x1 = line.iter().map(|i| i.x).fold(f32::MAX, f32::min);
        let y1 = line.iter().map(|i| i.y).fold(f32::MAX, f32::min);
        let x2 = line.iter().map(|i| i.x + i.width).fold(f32::MIN, f32::max);
        let y2 = line.iter().map(|i| i.y + i.height).fold(f32::MIN, f32::max);
        let height = extract.height(page);
        let rect = [x1 - 1.5, height - y2 - 1.5, x2 + 1.5, height - y1 + 1.5];
        let raw = line
            .iter()
            .map(|i| i.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let display = (x2 - x1) > 220.0 || math_chars * 100 / all_chars.max(1) >= 80;
        spans.push(MathSpan {
            page,
            rect,
            raw: normalize(&raw),
            latex: String::new(),
            gate: "pending".to_string(),
            display,
            glyphs: math_chars,
        });
        match regions.last_mut() {
            Some((last_page, rects)) if *last_page == page => rects.push(rect),
            _ => regions.push((page, vec![rect])),
        }
    }
    line.clear();
}

/// Put one formula back: the exact run when it can be found, else its whole line when display.
fn replace_math(markdown: &str, raw: &str, latex: &str, display: bool) -> Option<String> {
    let tokens = tokens_of(raw);
    if tokens.is_empty() {
        return None;
    }
    if let Some((start, end)) = find_tokens(markdown, &tokens, 0) {
        // Never rewrite a heading or a caption: a formula's digits occur in both ("3.6 The Chain
        // Rule" holds the tokens 3 and 6), and a heading is the structure, not the math.
        let line = line_at(markdown, start);
        if line.starts_with('#') || line.starts_with("**Figure") || line.starts_with("**Table") {
            return None;
        }
        let mut out = String::with_capacity(markdown.len() + latex.len());
        out.push_str(&markdown[..start]);
        out.push('$');
        out.push_str(latex);
        out.push('$');
        out.push_str(&markdown[end..]);
        return Some(out);
    }
    if !display {
        return None;
    }
    // Display: the region owns its line. Replace that whole line with a display block.
    let mut offset = 0usize;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.starts_with("**Figure") || trimmed.starts_with('|') {
            offset += line.len();
            continue;
        }
        let letters = trimmed.chars().filter(|c| c.is_alphabetic()).count();
        let mostly_symbols = letters * 100 / trimmed.chars().count().max(1) < 70;
        if !trimmed.is_empty() && mostly_symbols && contains_tokens(trimmed, &tokens) {
            let mut out = String::with_capacity(markdown.len() + latex.len());
            out.push_str(&markdown[..offset]);
            out.push_str("$$\n");
            out.push_str(latex);
            out.push_str("\n$$\n");
            out.push_str(&markdown[offset + line.len()..]);
            return Some(out);
        }
        offset += line.len();
    }
    None
}

fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Alphanumeric runs, lowercased, at most 14 of them (a long display keeps its identity).
fn tokens_of(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out.truncate(14);
    out
}

/// Every alphanumeric run with its byte range, lowercased.
fn token_stream(text: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while cursor < text.len() {
        let ch = match text[cursor..].chars().next() {
            Some(ch) => ch,
            None => break,
        };
        if ch.is_alphanumeric() {
            let start = cursor;
            let mut word = String::new();
            while cursor < text.len() {
                let c = match text[cursor..].chars().next() {
                    Some(c) => c,
                    None => break,
                };
                if !c.is_alphanumeric() {
                    break;
                }
                word.push(c.to_ascii_lowercase());
                cursor += c.len_utf8();
            }
            out.push((start, cursor, word));
        } else {
            cursor += ch.len_utf8();
        }
    }
    out
}

/// Find `tokens` as a consecutive run of words in `haystack`, ignoring punctuation and Markdown marks.
fn find_tokens(haystack: &str, tokens: &[String], _from: usize) -> Option<(usize, usize)> {
    let stream = token_stream(haystack);
    if stream.len() < tokens.len() {
        return None;
    }
    for start in 0..=stream.len() - tokens.len() {
        let matched = stream[start..start + tokens.len()]
            .iter()
            .zip(tokens)
            .all(|(word, want)| &word.2 == want);
        if matched {
            return Some((stream[start].0, stream[start + tokens.len() - 1].1));
        }
    }
    None
}

fn contains_tokens(line: &str, tokens: &[String]) -> bool {
    find_tokens(line, tokens, 0).is_some()
}

/// The whole line containing a byte offset, without its line break.
fn line_at(text: &str, index: usize) -> &str {
    let start = text[..index].rfind('\n').map_or(0, |at| at + 1);
    let end = text[index..]
        .find('\n')
        .map_or(text.len(), |at| index + at);
    &text[start..end]
}
