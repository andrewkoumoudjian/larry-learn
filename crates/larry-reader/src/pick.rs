//! The passage the learner picked in the reader, and whether Larry's bar is offered over it.

use std::ops::Range;
use std::path::PathBuf;

use reader_core::{Document, Granularity, Selection, TextChar, TextPage, TextPos};
use reader_desktop::tab::Tab;

use crate::jump::Passage;

/// How much text either side of a passage goes with it, to find it again if the page changes.
const CONTEXT: usize = 32;

/// A passage the learner selected.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    /// The document it is in.
    pub path: PathBuf,
    /// The 1-based page it starts on.
    pub page: u32,
    pub text: String,
    /// The text just before it and just after it, on its page.
    pub before: String,
    pub after: String,
    /// Its lines on that page, in PDF points from the top left: `[x0, y0, x1, y1]`.
    pub boxes: Vec<[f32; 4]>,
    /// Where the pointer let it go, in the reader's points: where a bar about it floats.
    pub at: [f32; 2],
}

/// Whether a bar is offered over the selection.
#[derive(Clone, Debug, Default)]
pub(crate) enum Offer {
    /// Nothing is selected.
    #[default]
    Nothing,
    /// The learner selected this.
    Shown { selection: Selection, picked: Picked },
    /// This is selected and no bar goes with it: the page was scrolled from under it, or it is the
    /// passage a citation marked.
    PutAway { selection: Selection },
}

pub(crate) enum Event {
    /// The selection as it is with no button held.
    Settled(Option<Selection>, Option<Picked>),
    /// Larry selected this itself, to show a cited passage.
    Marked(Option<Selection>),
    Scrolled,
}

impl Offer {
    pub fn picked(&self) -> Option<&Picked> {
        match self {
            Offer::Shown { picked, .. } => Some(picked),
            Offer::Nothing | Offer::PutAway { .. } => None,
        }
    }

    /// Whether `now` is another selection than the one this is about.
    pub fn differs(&self, now: Option<Selection>) -> bool {
        match self {
            Offer::Nothing => now.is_some(),
            Offer::Shown { selection, .. } | Offer::PutAway { selection } => now != Some(*selection),
        }
    }

    /// Whether what is offered changed.
    pub fn step(&mut self, event: Event) -> bool {
        let was = self.picked().is_some();
        *self = match (event, std::mem::take(self)) {
            (Event::Settled(Some(selection), Some(picked)), _) => {
                *self = Offer::Shown { selection, picked };
                return true;
            }
            (Event::Settled(Some(selection), None), _) | (Event::Marked(Some(selection)), _) => Offer::PutAway { selection },
            (Event::Settled(None, _) | Event::Marked(None), _) => Offer::Nothing,
            (Event::Scrolled, Offer::Shown { selection, .. }) => Offer::PutAway { selection },
            (Event::Scrolled, other) => other,
        };
        was != self.picked().is_some()
    }
}

/// The selection's words and place, from the document.
pub(crate) fn read(tab: &Tab, selection: &Selection, at: [f32; 2]) -> Option<Picked> {
    let doc = tab.doc.as_ref()?;
    let text = doc.selection_text(selection).ok()?;
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let page = selection.range().0.page;
    let on = doc.text_page(page).ok()?;
    let range = selection.page_range(page, on.chars.len())?;
    let mut boxes = Vec::new();
    for line in &on.lines {
        let (from, to) = (line.chars.start.max(range.start), line.chars.end.min(range.end));
        let chars = if from < to { on.chars.get(from..to).unwrap_or_default() } else { &[] };
        let bounds = chars.iter().map(|c| c.quad.bbox()).reduce(|a, b| a.union(&b));
        boxes.extend(bounds.map(|r| [r.x0, r.y0, r.x1, r.y1]).filter(|r| r.iter().all(|edge| edge.is_finite())));
    }
    Some(Picked {
        path: tab.path.clone(),
        page: page as u32 + 1,
        text: text.to_owned(),
        before: on.text_range(range.start.saturating_sub(CONTEXT)..range.start),
        after: on.text_range(range.end..range.end + CONTEXT),
        boxes,
        at,
    })
}

/// `passage` on `page` as a selection, and how far down the page it starts, in points. `None` when
/// there is no text there to select.
pub(crate) fn passage(doc: &Document, page: usize, passage: &Passage) -> Option<(Selection, f32)> {
    let text = doc.text_page(page).ok()?;
    let range = match passage {
        Passage::Whole => return None,
        Passage::Fractions(boxes) => {
            let size = doc.page_size(page).ok()?;
            inside(&text, boxes, [size.w, size.h])?
        }
        Passage::Points(boxes) => inside(&text, boxes, [1.0, 1.0])?,
        Passage::Words(words) => said(&text, words)?,
    };
    let top = text.chars.get(range.clone())?.iter().map(|c| c.quad.bbox().y0).fold(f32::INFINITY, f32::min);
    let (from, to) = (TextPos::new(page, range.start), TextPos::new(page, range.end));
    Some((Selection { anchor_start: from, anchor_end: from, focus: to, granularity: Granularity::Char }, top))
}

/// The characters whose middles are inside `boxes`, which are in units of `unit` points.
fn inside(text: &TextPage, boxes: &[[f32; 4]], unit: [f32; 2]) -> Option<Range<usize>> {
    let held = |c: &TextChar| {
        let r = c.quad.bbox();
        let (x, y) = ((r.x0 + r.x1) / 2.0 / unit[0], (r.y0 + r.y1) / 2.0 / unit[1]);
        boxes.iter().any(|b| x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3])
    };
    Some(text.chars.iter().position(held)?..text.chars.iter().rposition(held)? + 1)
}

/// The characters that say `words`, or as much of their start as the page says: a quote can have
/// been cut, run over the page's end, or been read from the PDF by another engine. Letters and
/// digits are compared, so spacing, line breaks and punctuation do not matter.
fn said(text: &TextPage, words: &str) -> Option<Range<usize>> {
    /// Fewer letters than this could be anywhere.
    const LEAST: usize = 12;
    let letters = |c: char| c.to_lowercase().filter(|c| c.is_alphanumeric());
    let wanted: Vec<char> = words.chars().flat_map(letters).collect();
    let page: Vec<(char, usize)> = text.chars.iter().enumerate().flat_map(|(i, c)| letters(c.c).map(move |c| (c, i))).collect();
    let mut take = wanted.len();
    while take > 0 {
        let found = page.windows(take).find(|run| run.iter().zip(&wanted).all(|((c, _), w)| c == w));
        if let Some([(_, first), .., (_, last)]) = found {
            return Some(*first..last + 1);
        }
        if take <= LEAST {
            return None;
        }
        take = (take * 3 / 4).max(LEAST);
    }
    None
}
