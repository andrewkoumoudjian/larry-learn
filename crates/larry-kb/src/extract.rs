//! PDF extraction: pdf-inspector's per-page Markdown and positioned text, plus the outline and page
//! heights from lopdf (pdf-inspector does not expose `/Outlines` or `/MediaBox`).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use pdf_inspector::types::ItemType;
use pdf_inspector::TextItem;

use crate::error::{Error, Result};
use crate::types::{OutlineEntry, PageText};

/// Everything one PDF pass yields, before structure and chunking.
#[derive(Debug, Default)]
pub struct PdfExtract {
    /// The document's `/Title`, when it has one.
    pub title: Option<String>,
    /// Page count.
    pub pages_count: u32,
    /// `TextBased`, `Scanned`, `ImageBased` or `Mixed`, as pdf-inspector names it.
    pub pdf_type: String,
    /// Detection confidence 0..=1.
    pub confidence: f32,
    /// 1-based pages the extractor says need OCR.
    pub pages_needing_ocr: Vec<u32>,
    /// Per-page Markdown, before formula repair.
    pub pages: Vec<PageText>,
    /// Positioned text runs, in reading order.
    pub items: Vec<TextItem>,
    /// Bookmark outline, flattened, top level first.
    pub outline: Vec<OutlineEntry>,
    /// Page heights in PDF points, by 1-based page.
    pub heights: BTreeMap<u32, f32>,
    /// `folio - pdf_page` for printed page numbers, when they were recovered.
    pub folio_offset: Option<i32>,
    /// The vote that produced it: `(offset, pages agreeing)`, best first. Diagnostic.
    pub folio_votes: Vec<(i32, usize)>,
    /// Milliseconds for the Markdown pass.
    pub ms_markdown: u128,
    /// Milliseconds for the positioned-text pass.
    pub ms_items: u128,
}

impl PdfExtract {
    /// Run every extraction pass over one PDF.
    ///
    /// Fenced against panics: `pdf-inspector` and `lopdf` both panic on malformed real-world files,
    /// and ingestion runs on a worker that must report a bad source, not die with it.
    pub fn run(bytes: &[u8]) -> Result<Self> {
        crate::error::catching("pdf extract", || Self::read(bytes))
    }

    /// [`run`](Self::run) without the panic fence.
    fn read(bytes: &[u8]) -> Result<Self> {
        let head = pdf_inspector::detect_pdf_mem(bytes)?;
        let mut out = Self {
            title: head.title.clone(),
            pages_count: head.page_count,
            pdf_type: format!("{:?}", head.pdf_type),
            confidence: head.confidence,
            pages_needing_ocr: head.pages_needing_ocr.clone(),
            ..Self::default()
        };

        let started = Instant::now();
        let per_page = pdf_inspector::extract_pages_markdown_mem(bytes, None)?;
        out.ms_markdown = started.elapsed().as_millis();
        out.pages = per_page
            .pages
            .iter()
            .map(|p| PageText {
                page: p.page + 1,
                markdown: p.markdown.clone(),
                needs_ocr: p.needs_ocr,
            })
            .collect();

        let started = Instant::now();
        out.items = pdf_inspector::extract_text_with_positions_mem(bytes)?;
        out.ms_items = started.elapsed().as_millis();

        let doc = lopdf::Document::load_mem(bytes)?;
        out.outline = outline_of(&doc);
        out.heights = page_heights(&doc);
        let votes = folio_votes(&out.items, &out.heights);
        out.folio_offset = votes.first().map(|(offset, _)| *offset);
        out.folio_votes = votes;
        Ok(out)
    }

    /// The page height in points, defaulting to US Letter.
    pub fn height(&self, page: u32) -> f32 {
        self.heights.get(&page).copied().unwrap_or(792.0)
    }

    /// The printed folio for a PDF page, when the book numbers its pages.
    ///
    /// The window is the one [`folio_votes`] votes in: a book with 24 pages of front matter prints
    /// page 1 on PDF page 25, and a −20 cap threw that offset away and cited every page of the book
    /// 24 too high.
    pub fn folio(&self, page: u32) -> u32 {
        match self.folio_offset {
            Some(offset) if FOLIO_WINDOW.contains(&offset) => (page as i32 + offset).max(1) as u32,
            _ => page,
        }
    }

    /// The outline entry that starts at or before `page`, if any.
    pub fn chapter_for(&self, page: u32) -> Option<&OutlineEntry> {
        self.outline
            .iter()
            .rev()
            .find(|e| e.level == 1 && e.page.is_some_and(|p| p <= page))
    }

    /// Text runs on a page, in reading order.
    pub fn items_on(&self, page: u32) -> impl Iterator<Item = &TextItem> {
        self.items.iter().filter(move |i| i.page == page)
    }

    /// Image placeholders on a page: page, `[x, y, width, height]` in PDF points.
    pub fn images_on(&self, page: u32) -> Vec<[f32; 4]> {
        self.items_on(page)
            .filter(|i| matches!(i.item_type, ItemType::Image))
            .map(|i| [i.x, i.y, i.width, i.height])
            .collect()
    }
}

/// Flatten a PDF outline into `(level, title, page)`.
pub(crate) fn outline_of(doc: &lopdf::Document) -> Vec<OutlineEntry> {
    let Ok(toc) = doc.get_toc() else {
        return Vec::new();
    };
    let max_page = doc.get_pages().keys().copied().max().unwrap_or(1);
    toc.toc
        .iter()
        .filter(|e| !e.title.trim().is_empty())
        .map(|e| OutlineEntry {
            level: u32::try_from(e.level).unwrap_or(1).max(1),
            title: e.title.trim().to_string(),
            page: (e.page > 0 && e.page as u32 <= max_page).then_some(e.page as u32),
        })
        .collect()
}

/// `/MediaBox` height per 1-based page.
fn page_heights(doc: &lopdf::Document) -> BTreeMap<u32, f32> {
    let mut out = BTreeMap::new();
    for (number, id) in doc.get_pages() {
        let height = doc
            .get_object(id)
            .ok()
            .and_then(|o| o.as_dict().ok())
            .and_then(|d| d.get(b"MediaBox").ok())
            .and_then(|o| o.as_array().ok())
            .and_then(|a| {
                let nums: Vec<f32> = a.iter().filter_map(number_of).collect();
                (nums.len() == 4).then(|| nums[3] - nums[1])
            })
            .unwrap_or(792.0);
        out.insert(number, height);
    }
    out
}

/// One numeric PDF object as `f32`.
fn number_of(value: &lopdf::Object) -> Option<f32> {
    match value {
        lopdf::Object::Integer(i) => Some(*i as f32),
        lopdf::Object::Real(r) => Some(*r),
        _ => None,
    }
}

/// The offsets a folio vote may produce, and [`PdfExtract::folio`] will then use.
///
/// A textbook's front matter is not three pages: OpenStax Calculus prints page 1 on PDF page 25, so
/// a window that stops at −20 loses the vote for the whole book.
const FOLIO_WINDOW: std::ops::RangeInclusive<i32> = -60..=60;

/// `folio - pdf_page`, voted by short numeric runs in the top or bottom margin of the pages.
///
/// A book whose folios start at 1 on PDF page 1 votes 0; OpenStax Calculus prints page 1 on PDF page
/// 25, so the winner is −24. Only a clear winner is used — on a book of any length at least
/// [`MIN_AGREEMENT`] pages must vote for the same offset in agreement — because one stray number in
/// a margin must not shift every citation in the book.
fn folio_votes(items: &[TextItem], heights: &BTreeMap<u32, f32>) -> Vec<(i32, usize)> {
    let mut pages_per_offset: BTreeMap<i32, BTreeSet<u32>> = BTreeMap::new();
    let mut seen: BTreeSet<(u32, String)> = BTreeSet::new();
    for item in items {
        if !matches!(item.item_type, ItemType::Text) {
            continue;
        }
        let text = item.text.trim();
        if text.is_empty() || text.len() > 4 || !text.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let height = heights.get(&item.page).copied().unwrap_or(792.0);
        let in_margin = item.y < height * 0.16 || item.y > height * 0.84;
        if !in_margin || !seen.insert((item.page, text.to_string())) {
            continue;
        }
        let Ok(folio) = text.parse::<i32>() else {
            continue;
        };
        if folio <= 0 {
            continue;
        }
        let offset = folio - item.page as i32;
        if FOLIO_WINDOW.contains(&offset) {
            pages_per_offset
                .entry(offset)
                .or_default()
                .insert(item.page);
        }
    }
    // A three-page handout can only have one agreeing page; anything longer must have more than
    // one, or a single stray number in a single margin decides every citation in the book.
    let minimum = if heights.len() >= 3 {
        MIN_AGREEMENT
    } else {
        1
    };
    let mut votes: Vec<(i32, usize)> = pages_per_offset
        .into_iter()
        .map(|(offset, pages)| (offset, pages.len()))
        .filter(|(_, pages)| *pages >= minimum)
        .collect();
    votes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    votes
}

/// How many pages must vote for one offset before it is used.
const MIN_AGREEMENT: usize = 2;

/// A user-facing error for an encrypted or unreadable PDF.
pub fn load_error(path: &std::path::Path) -> Error {
    Error::Pdf(format!("{}: could not be read as a text PDF", path.display()))
}
