//! Math regions: find them from the fonts, turn them into LaTeX with pdf-inspector, put the good ones
//! back into the page Markdown as `$…$` / `$$…$$`.
//!
//! pdf-inspector's Markdown flattens formulas (`sin ⎛⎝ x 3⎞⎠`, fraction bars as `<u>` spans). Its
//! `math` module reads the same glyphs and rebuilds one line of LaTeX per region, gated on the region
//! really being set in math fonts. Two things that gate does not check, and this module does:
//!
//! 1. **Region shape.** A region that starts or ends mid-formula yields fragments (`$n_⎝^⎛$`). Regions
//!    are therefore built from runs of math items joined across small gaps, and a candidate that would
//!    cover less than half of its line with only two characters is dropped.
//! 2. **Span quality.** pdf-inspector returns unbalanced braces, leftover delimiter glyphs and
//!    run-together prose often enough (29 % of spans on OpenStax Calculus Vol 1) that a learner would
//!    see garbage. [`quality`] is a pure predicate over the span; a span that fails it keeps the
//!    original text and gets no `$…$` at all.
//!
//! Fractions, radicals, matrices and multi-line displays are not rebuilt by pdf-inspector: those keep a
//! crop (see [`crate::media`]) and are reported as rejected.

use std::collections::BTreeMap;
use std::time::Instant;

use pdf_inspector::types::ItemType;
use pdf_inspector::{PositionFrame, TextItem};

use crate::error::Result;
use crate::extract::PdfExtract;
pub use crate::gate::quality;

/// What to do with a region whose LaTeX is empty or unusable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanVerdict {
    /// The LaTeX is in the Markdown.
    Accepted,
    /// pdf-inspector's own gate refused the region (no math glyphs, OCR layer, unmapped).
    GateRefused,
    /// The LaTeX came back, but [`quality`] refuses it.
    BadLatex,
    /// The LaTeX is good but the run cannot be found in its page's Markdown.
    Unmatched,
}

impl SpanVerdict {
    /// The stored spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::GateRefused => "gate_refused",
            Self::BadLatex => "bad_latex",
            Self::Unmatched => "unmatched",
        }
    }
}

/// One formula region, as found and (maybe) read.
#[derive(Debug, Clone)]
pub struct MathSpan {
    /// 1-based PDF page.
    pub page: u32,
    /// Region box in PDF points, top-left origin: `[x1, y1, x2, y2]`.
    pub rect: [f32; 4],
    /// The glyphs as the extractor saw them, used to find the run in the Markdown.
    pub raw: String,
    /// The LaTeX, empty when it was refused.
    pub latex: String,
    /// `pass`, `no_glyphs`, `invisible`, `unmapped`, `non_math_fonts`.
    pub gate: String,
    /// Whether the region is a display (its own line), not inline prose.
    pub display: bool,
    /// Visible glyphs in the region.
    pub glyphs: usize,
    /// What became of it.
    pub verdict: SpanVerdict,
    /// Why it was refused, when it was.
    pub reason: String,
}

/// The result of one formula pass.
#[derive(Debug, Default)]
pub struct MathRepair {
    /// Every region found, accepted or not.
    pub spans: Vec<MathSpan>,
    /// Regions whose LaTeX was written into the Markdown.
    pub replaced: usize,
    /// Regions pdf-inspector's own gate refused.
    pub refused: usize,
    /// Regions whose LaTeX [`quality`] refused.
    pub bad: usize,
    /// Regions whose run could not be located in its page Markdown.
    pub unmatched: usize,
    /// Per-page Markdown after replacement.
    pub pages: BTreeMap<u32, String>,
    /// Milliseconds spent on the pass.
    pub ms: u128,
}

/// Font families that mean "math" in a born-digital textbook.
///
/// STIX and the Computer Modern math families are the two that show up in practice; the rest are the
/// usual TeX bolt-ons. The test is on the whole name because subsets prefix it (`PXAAAJ+LiberationSerif`).
const MATH_FONTS: [&str; 24] = [
    "stix", "cmmi", "cmsy", "cmex", "msam", "msbm", "math", "mtmi", "mtsy", "eufm", "rsfs", "lasy",
    "wasy", "symbol", "lmmi", "lmsy", "lmex", "txmi", "pxmi", "cambria", "asana", "xits", "fourier",
    "eulervm",
];

fn is_math_font(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    MATH_FONTS.iter().any(|key| lower.contains(key))
}

/// One accepted replacement, before the page is assembled.
struct Plan {
    start: usize,
    end: usize,
    latex: String,
    display: bool,
    /// The index into [`MathRepair::spans`] the verdict is written to.
    index: usize,
}

/// Read every formula region of a document and return the repaired Markdown per page.
///
/// Fenced against panics, like the extraction pass it follows: a region read is another PDFium-free
/// but fallible parse of a real-world file.
pub fn repair(bytes: &[u8], extract: &PdfExtract) -> Result<MathRepair> {
    crate::error::catching("pdf math regions", || read(bytes, extract))
}

/// [`repair`] without the panic fence.
fn read(bytes: &[u8], extract: &PdfExtract) -> Result<MathRepair> {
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
    let mut by_page: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    let mut cursor = 0usize;
    for page_result in &read {
        for region in &page_result.regions {
            let index = cursor;
            cursor += 1;
            let Some(span) = out.spans.get_mut(index) else {
                continue;
            };
            span.latex = region.latex.trim().to_string();
            span.gate = region.gate.as_str().to_string();
            span.glyphs = region.glyphs;
            if span.latex.is_empty() {
                span.verdict = SpanVerdict::GateRefused;
                span.reason = span.gate.clone();
                out.refused += 1;
                continue;
            }
            if let Err(reason) = quality(&span.latex, &span.raw) {
                span.verdict = SpanVerdict::BadLatex;
                span.reason = reason.to_string();
                out.bad += 1;
                continue;
            }
            by_page.entry(span.page).or_default().push(index);
        }
    }

    // Every replacement is located against the page's own Markdown and the page is assembled in one
    // pass. Rewriting in place span by span let a later span find its tokens inside an earlier
    // `$…$` and nest one formula in another (`$$a.$f(x)$$$`); a plan cannot.
    for page in &extract.pages {
        let markdown = escape_dollars(&page.markdown);
        let mut plans: Vec<Plan> = Vec::new();
        for index in by_page.get(&page.page).map_or(&[][..], Vec::as_slice) {
            let Some(span) = out.spans.get(*index) else {
                continue;
            };
            match locate(&markdown, &span.raw, span.display) {
                Some((start, end)) => plans.push(Plan {
                    start,
                    end,
                    latex: span.latex.clone(),
                    display: span.display,
                    index: *index,
                }),
                None => {
                    out.unmatched += 1;
                    if let Some(span) = out.spans.get_mut(*index) {
                        span.verdict = SpanVerdict::Unmatched;
                        span.reason = "the run is not on one line of the page Markdown".to_string();
                    }
                }
            }
        }
        plans.sort_by_key(|plan| plan.start);
        let mut assembled = String::with_capacity(markdown.len() + 64 * plans.len());
        let mut cursor = 0usize;
        for plan in plans {
            if plan.start < cursor {
                out.unmatched += 1;
                if let Some(span) = out.spans.get_mut(plan.index) {
                    span.verdict = SpanVerdict::Unmatched;
                    span.reason = "another formula on the same line covers it".to_string();
                }
                continue;
            }
            assembled.push_str(&markdown[cursor..plan.start]);
            if plan.display {
                assembled.push_str("$$");
                assembled.push_str(&plan.latex);
                assembled.push_str("$$");
            } else {
                assembled.push('$');
                assembled.push_str(&plan.latex);
                assembled.push('$');
            }
            cursor = plan.end;
            out.replaced += 1;
            if let Some(span) = out.spans.get_mut(plan.index) {
                span.verdict = SpanVerdict::Accepted;
            }
        }
        assembled.push_str(&markdown[cursor..]);
        out.pages.insert(page.page, assembled);
    }
    out.ms = started.elapsed().as_millis();
    Ok(out)
}

/// Why regions were refused, most common first. `pass` is not counted.
pub fn reasons(repair: &MathRepair) -> Vec<(String, usize)> {
    let mut tally: BTreeMap<String, usize> = BTreeMap::new();
    for span in &repair.spans {
        if span.verdict == SpanVerdict::Accepted || span.reason.is_empty() {
            continue;
        }
        *tally.entry(span.reason.clone()).or_default() += 1;
    }
    let mut out: Vec<(String, usize)> = tally.into_iter().collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// Up to `limit` refused regions, as `(reason, raw, latex)`, one per reason when there are enough.
pub fn samples(repair: &MathRepair, limit: usize) -> Vec<(String, String, String)> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for span in &repair.spans {
        if span.verdict == SpanVerdict::Accepted || span.reason.is_empty() {
            continue;
        }
        let count = seen.entry(span.reason.clone()).or_default();
        if *count >= 2 {
            continue;
        }
        *count += 1;
        out.push((span.reason.clone(), span.raw.clone(), span.latex.clone()));
        if out.len() >= limit {
            break;
        }
    }
    out
}

/// The `$…$` and `$$…$$` spans of a Markdown text, as `(display, latex)`.
pub fn spans_in(markdown: &str) -> Vec<(bool, String)> {
    let chars: Vec<char> = markdown.chars().collect();
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] != '$' || (index > 0 && chars[index - 1] == '\\') {
            index += 1;
            continue;
        }
        let display = chars.get(index + 1) == Some(&'$');
        let start = index + if display { 2 } else { 1 };
        let mut end = start;
        let mut close = None;
        while end < chars.len() {
            if chars[end] == '$' && (end == 0 || chars[end - 1] != '\\') {
                if !display {
                    close = Some((end, 1));
                    break;
                }
                if chars.get(end + 1) == Some(&'$') {
                    close = Some((end, 2));
                    break;
                }
            }
            end += 1;
        }
        match close {
            Some((stop, width)) => {
                out.push((display, chars[start..stop].iter().collect()));
                index = stop + width;
            }
            None => index = start,
        }
    }
    out
}

/// Group positioned text into formula regions.
///
/// A *display* region is a whole line that is mostly math. An *inline* region is a run of math items
/// inside a prose line, joined across gaps of at most one em: that is what keeps `sin(x^3)` together
/// instead of handing pdf-inspector the fragment `n_⎝^⎛`.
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
    if all_chars > 0 && math_chars * 2 >= all_chars && math_chars >= 2 {
        // The whole line is the formula.
        push_region(extract, line.iter().copied(), true, spans, regions);
    } else {
        // Inline: runs of math items, joined across gaps of at most one em (a space glyph inside the
        // run is kept). That is what keeps `sin(x^3)` whole instead of handing pdf-inspector `n_⎝^⎛`.
        let mut run: Vec<&TextItem> = Vec::new();
        let mut last_end: Option<f32> = None;
        for item in line.iter() {
            let math = is_math_font(&item.font);
            let em = item.font_size.max(6.0);
            let gap = last_end.map_or(em * 2.0, |end| item.x - end);
            let touches = gap <= em;
            let space = !math && item.text.trim().is_empty() && gap <= em * 0.6;
            if math && (run.is_empty() || touches) || (!run.is_empty() && space) {
                run.push(item);
                last_end = Some(item.x + item.width);
            } else {
                flush_run(extract, &mut run, spans, regions);
                if math {
                    run.push(item);
                    last_end = Some(item.x + item.width);
                } else {
                    last_end = None;
                }
            }
        }
        flush_run(extract, &mut run, spans, regions);
    }
    line.clear();
}

fn flush_run(
    extract: &PdfExtract,
    run: &mut Vec<&TextItem>,
    spans: &mut Vec<MathSpan>,
    regions: &mut Vec<(u32, Vec<[f32; 4]>)>,
) {
    let math_chars: usize = run
        .iter()
        .filter(|i| is_math_font(&i.font))
        .map(|i| i.text.chars().count())
        .sum();
    if run.len() >= 2 && math_chars >= 2 {
        let items: Vec<&TextItem> = run.clone();
        push_region(extract, items.into_iter(), false, spans, regions);
    }
    run.clear();
}

fn push_region<'a>(
    extract: &PdfExtract,
    items: impl Iterator<Item = &'a TextItem>,
    display: bool,
    spans: &mut Vec<MathSpan>,
    regions: &mut Vec<(u32, Vec<[f32; 4]>)>,
) {
    let items: Vec<&TextItem> = items.collect();
    let Some(first) = items.first() else {
        return;
    };
    let page = first.page;
    let x1 = items.iter().map(|i| i.x).fold(f32::MAX, f32::min);
    let y1 = items.iter().map(|i| i.y).fold(f32::MAX, f32::min);
    let x2 = items.iter().map(|i| i.x + i.width).fold(f32::MIN, f32::max);
    let y2 = items.iter().map(|i| i.y + i.height).fold(f32::MIN, f32::max);
    let height = extract.height(page);
    let rect = [x1 - 1.5, height - y2 - 1.5, x2 + 1.5, height - y1 + 1.5];
    if rect[2] - rect[0] < 2.0 || rect[3] - rect[1] < 2.0 {
        return;
    }
    let raw = items
        .iter()
        .map(|i| i.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    spans.push(MathSpan {
        page,
        rect,
        raw: normalize(&raw),
        latex: String::new(),
        gate: "pending".to_string(),
        display,
        glyphs: items
            .iter()
            .filter(|i| is_math_font(&i.font))
            .map(|i| i.text.chars().count())
            .sum(),
        verdict: SpanVerdict::Unmatched,
        reason: String::new(),
    });
    match regions.last_mut() {
        Some((last_page, rects)) if *last_page == page => rects.push(rect),
        _ => regions.push((page, vec![rect])),
    }
}

/// Put one formula back: inside its own line, and only when the run is most of what that line says.
fn locate(markdown: &str, raw: &str, display: bool) -> Option<(usize, usize)> {
    let tokens = tokens_of(raw);
    if tokens.is_empty() {
        return None;
    }
    let found = find_tokens(markdown, &tokens)
        .or_else(|| find_tokens(markdown, &single_chars(&tokens)));
    if let Some((start, end)) = found
        && one_line(markdown, start, end)
    {
        // A display that mostly fills its line takes the whole line, so no big-delimiter piece is
        // left outside the `$$…$$` (`⎛⎝` before it, `⎞⎠` after).
        if display
            && let Some((line_start, line_end)) = trimmed_line(markdown, start)
            && extends_to_line(markdown, line_start, line_end, start, end)
        {
            return Some((line_start, line_end));
        }
        return Some((start, end));
    }
    if !display {
        return None;
    }
    // A display whose tokens the Markdown split across marks: its own line, when that line is mostly
    // symbols, never a heading, a caption or a table row.
    let mut offset = 0usize;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim();
        let skip = trimmed.starts_with('#')
            || trimmed.starts_with("**Figure")
            || trimmed.starts_with("**Table")
            || trimmed.starts_with('|');
        if !skip
            && !trimmed.is_empty()
            && trimmed.chars().count() <= 160
            && mostly_symbols(trimmed)
            && contains_tokens(trimmed, &tokens)
        {
            let lead = line.len() - line.trim_start().len();
            return Some((offset + lead, offset + lead + trimmed.len()));
        }
        offset += line.len();
    }
    None
}

/// Whether `[start, end)` is inside one line of ordinary text: not a heading, a caption or a table
/// row, and most of that line (a short match inside prose is the cross-line fragment that produced
/// `$n_⎝^⎛$` in a paragraph).
fn one_line(markdown: &str, start: usize, end: usize) -> bool {
    let line = line_at(markdown, start);
    if line.starts_with('#')
        || line.starts_with("**Figure")
        || line.starts_with("**Table")
        || line.starts_with('|')
        || markdown[start..end].contains('\n')
    {
        return false;
    }
    let line_start = markdown[..start].rfind('\n').map_or(0, |at| at + 1);
    share_of_line(markdown, line_start, start, end) >= 0.4
}

/// The byte range of the line around `at`, without its indentation, its trailing space or its break.
fn trimmed_line(markdown: &str, at: usize) -> Option<(usize, usize)> {
    let start = markdown[..at].rfind('\n').map_or(0, |found| found + 1);
    let end = markdown[at..].find('\n').map_or(markdown.len(), |found| at + found);
    let line = &markdown[start..end];
    let lead = line.len() - line.trim_start().len();
    let tail = start + line.trim_end().len();
    (tail > start + lead).then_some((start + lead, tail))
}

/// Whether a display's whole line may replace the matched run: the line is mostly symbols, the run
/// covers most of it, and what is left over is a couple of delimiter pieces.
///
/// The leftover cap is what keeps a run-on line safe. pdf-inspector breaks lines at the PDF's own
/// line ends, and a badly ordered page can hand one "line" of several hundred characters; replacing
/// that whole line with one formula deletes the prose around it (measured: 224 k of 1.39 M characters
/// of a textbook, before this cap).
fn extends_to_line(markdown: &str, line_start: usize, line_end: usize, start: usize, end: usize) -> bool {
    let line = &markdown[line_start..line_end];
    if !mostly_symbols(line) || share_of_line(markdown, line_start, start, end) < 0.4 {
        return false;
    }
    let solid = |text: &str| text.chars().filter(|ch| !ch.is_whitespace()).count();
    solid(line).saturating_sub(solid(&markdown[start..end])) <= 24
}

/// A line whose letters are under 70 % of its non-space characters: an equation set on its own, not
/// a sentence. Markdown's italics markers count as symbols, which is why this is only ever asked
/// together with [`extends_to_line`]'s leftover cap.
fn mostly_symbols(line: &str) -> bool {
    let mut letters = 0usize;
    let mut chars = 0usize;
    for ch in line.chars() {
        if !ch.is_whitespace() {
            chars += 1;
            if ch.is_alphabetic() {
                letters += 1;
            }
        }
    }
    chars > 0 && letters * 100 / chars < 70
}

/// `\$` for every `$` in the page text, so the only `$` left in the Markdown are the delimiters this
/// module inserts. A textbook writes prices ("p = $5 and p = $17"), and one unpaired `$` makes a
/// renderer read the rest of the paragraph as math.
fn escape_dollars(text: &str) -> String {
    if text.contains('$') {
        text.replace('$', "\\$")
    } else {
        text.to_string()
    }
}

/// The tokens split into single characters, at most 32: pdf-inspector's Markdown spaces glyphs apart
/// ("*x* 3") where the raw run is contiguous ("x3"), so a join is only found a character at a time.
fn single_chars(tokens: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in tokens {
        for ch in token.chars() {
            out.push(ch.to_ascii_lowercase().to_string());
            if out.len() >= 32 {
                return out;
            }
        }
    }
    out
}

/// What fraction of a line's non-space characters the byte range `[start, end)` covers.
fn share_of_line(markdown: &str, line_start: usize, start: usize, end: usize) -> f32 {
    let line_end = markdown[start..]
        .find('\n')
        .map_or(markdown.len(), |at| start + at);
    let total = markdown[line_start..line_end]
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .count()
        .max(1);
    let covered = markdown[start..end]
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .count();
    covered as f32 / total as f32
}

fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Alphanumeric runs, lowercased, at most 14 of them.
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
fn find_tokens(haystack: &str, tokens: &[String]) -> Option<(usize, usize)> {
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
    find_tokens(line, tokens).is_some()
}

/// The whole line containing a byte offset, without its line break.
fn line_at(text: &str, index: usize) -> &str {
    let start = text[..index].rfind('\n').map_or(0, |at| at + 1);
    let end = text[index..]
        .find('\n')
        .map_or(text.len(), |at| index + at);
    &text[start..end]
}
