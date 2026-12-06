//! The viewer's explicit state machine: one enum, one `step`, and effects handed back to the
//! caller (AGENTS.md, "Explicit state machines").
//!
//! Every change to what the viewer shows arrives as a [`ViewerEvent`]. Two of them are the
//! completions of work that runs off the frame thread — the source's metadata read and the page
//! render — so they carry what the worker found, including its failure, and the machine decides
//! what that means for the reader's state. The rects are **fractions of the page box**
//! (`0.0..=1.0`, top-left origin), the unit `larry-kb`'s `chunk_rects` answers in, so nothing here
//! needs a page's point size.

use larry_library::SourceTarget;

use crate::host::SourceDoc;

/// How many times over the page is drawn: the steps the toolbar's zoom moves through.
pub const ZOOMS: [f32; 5] = [0.75, 1.0, 1.25, 1.5, 2.0];

/// The zoom `forward` one step from `zoom`, clamped to [`ZOOMS`]' ends.
pub fn zoom_step(zoom: f32, forward: bool) -> f32 {
    let index = ZOOMS.iter().position(|step| (*step - zoom).abs() < 0.01).unwrap_or(1);
    let next = if forward { index + 1 } else { index.saturating_sub(1) };
    ZOOMS[next.min(ZOOMS.len() - 1)]
}

/// Whether the outline is shown beside the page.
///
/// A mode, not a `bool` field: the outline is either part of the layout or not at all
/// (AGENTS.md, "No encoded state").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outline {
    /// Shown, as it is when a source opens: it is how a reader finds a section.
    #[default]
    Shown,
    /// Put away, so the page has the pane's width.
    Hidden,
}

/// The viewer: nothing open, a source opening, a page on screen, or what went wrong.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ViewerState {
    /// No source: the panel is not on screen, or its last tab was closed.
    #[default]
    Closed,
    /// A target was asked for and its metadata is being read.
    Loading {
        /// Where the reader asked to go.
        target: SourceTarget,
    },
    /// A page of a resolved source.
    Ready {
        /// The source, its outline and how it is read.
        source: SourceDoc,
        /// The 1-based page on screen.
        page: u32,
        /// How many times over the page is drawn.
        zoom: f32,
        /// The boxes the cited chunk inks, and the page they are on, as fractions of the page.
        highlight: Option<(u32, Vec<[f32; 4]>)>,
        /// Whether the outline is beside the page.
        outline: Outline,
    },
    /// The source could not be opened, or a page could not be rendered.
    Failed {
        /// What to say, in one sentence.
        message: String,
    },
}

impl ViewerState {
    /// The source on screen, when there is one.
    pub fn source(&self) -> Option<&SourceDoc> {
        match self {
            Self::Ready { source, .. } => Some(source),
            _ => None,
        }
    }

    /// `(page, zoom)`, when a page is on screen.
    pub fn at(&self) -> Option<(u32, f32)> {
        match self {
            Self::Ready { page, zoom, .. } => Some((*page, *zoom)),
            _ => None,
        }
    }

    /// The pages either side of `page` that a render is worth starting for.
    pub fn neighbours(page: u32, pages: u32) -> Vec<u32> {
        [page.saturating_sub(1).max(1), page + 1]
            .into_iter()
            .filter(|other| *other >= 1 && *other <= pages && *other != page)
            .collect()
    }
}

/// What the viewer can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewerEvent {
    /// The reader asked for a place in a source (a citation press, an outline row, a tab).
    Open(SourceTarget),
    /// The metadata read finished: the source, or the reason it could not be read.
    Loaded(Result<SourceDoc, String>),
    /// A page's bitmap is in the host's cache, or the render failed.
    PageRendered {
        /// The 1-based page.
        page: u32,
        /// The width in pixels the bitmap was drawn at, so a zoom's stale render is ignored.
        width: u32,
        /// The chunk's boxes on this page, as fractions of it.
        highlight: Vec<[f32; 4]>,
        /// Why the render failed, when it did.
        error: Option<String>,
    },
    /// The page column scrolled: the fraction of the page now above the viewport.
    Scroll(f32),
    /// The page is drawn `zoom` times over.
    Zoom(f32),
    /// The next page.
    Next,
    /// The previous page.
    Prev,
    /// An outline row was pressed: open the page its section starts on.
    OutlinePick {
        /// The 1-based page.
        page: u32,
    },
    /// The outline was shown or put away.
    OutlineToggle,
    /// The tab closed, or the source went away.
    Close,
}

/// What the caller does after [`step`]: all of it is I/O, so none of it happens inside the
/// transition.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effects {
    /// Read this target's metadata and outline, then dispatch [`ViewerEvent::Loaded`].
    pub load: Option<SourceTarget>,
    /// Render this 1-based page at the width the pane asks for, then dispatch
    /// [`ViewerEvent::PageRendered`]. The host sizes and caches it.
    pub render: Option<u32>,
    /// Open this source in the files viewer, at `#section` when one is named: a Markdown, text,
    /// HTML or EPUB source has no page to render.
    pub open_in_files: Option<(String, Option<String>)>,
}

impl Effects {
    /// Whether anything at all is asked for.
    pub fn is_empty(&self) -> bool {
        self.load.is_none() && self.render.is_none() && self.open_in_files.is_none()
    }
}

/// The page a target opens at, when it names one (`#page=278`), else the first page.
fn start_page(target: &SourceTarget) -> u32 {
    target.page.unwrap_or(1)
}

/// The chunk's boxes if it is on `page`, so a highlight only ever belongs to the page it is on.
fn highlight_on(chunk: &Option<(u32, Vec<[f32; 4]>)>, page: u32) -> Option<(u32, Vec<[f32; 4]>)> {
    chunk.clone().filter(|(on, _)| *on == page)
}

/// Turn `by` pages, clamped to the source, asking for the one that lands.
fn turn_page(state: &mut ViewerState, effects: &mut Effects, by: i64) {
    if by == 0 {
        return;
    }
    if let ViewerState::Ready { source, page, highlight, .. } = state {
        let pages = source.pages.max(1);
        let next = (i64::from(*page) + by).clamp(1, i64::from(pages)) as u32;
        if next != *page {
            *page = next;
            *highlight = highlight_on(highlight, next);
            effects.render = Some(next);
        }
    }
}

/// One event, and what the caller must do about it.
pub fn step(state: &mut ViewerState, event: ViewerEvent) -> Effects {
    let mut effects = Effects::default();
    match event {
        ViewerEvent::Open(target) => {
            *state = ViewerState::Loading { target: target.clone() };
            effects.load = Some(target);
        }
        ViewerEvent::Loaded(Ok(doc)) => {
            // A text source never comes here: `dispatch` turns it into `open_in_files`.
            let page = start_page(&doc.target).min(doc.pages.max(1));
            let highlight = doc.highlight.clone();
            *state = ViewerState::Ready {
                source: doc,
                page,
                zoom: 1.0,
                highlight: highlight_on(&highlight, page),
                outline: Outline::Shown,
            };
            effects.render = Some(page);
        }
        ViewerEvent::Loaded(Err(message)) => *state = ViewerState::Failed { message },
        ViewerEvent::PageRendered { page, highlight, error, .. } => {
            if let Some(message) = error {
                *state = ViewerState::Failed { message };
                return effects;
            }
            if let ViewerState::Ready {
                page: current,
                highlight: current_highlight,
                ..
            } = state
                && *current == page
                && !highlight.is_empty()
            {
                *current_highlight = Some((page, highlight));
            }
        }
        ViewerEvent::Scroll(fraction) => {
            // Past the end of the page is the next page, and past its start the previous one: the
            // column shows one page at a time, so its overscroll is the gesture a reader makes to
            // turn one. Both pages are a page box tall, so a fraction is the whole geometry.
            let turn = if fraction >= 1.0 { 1 } else if fraction <= -1.0 { -1 } else { 0 };
            turn_page(state, &mut effects, turn);
        }
        ViewerEvent::Zoom(zoom) => {
            if let ViewerState::Ready { page, zoom: current, .. } = state {
                *current = zoom.clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1]);
                // A new width is a new bitmap: the host renders at the zoom's pixels.
                effects.render = Some(*page);
            }
        }
        ViewerEvent::Next => turn_page(state, &mut effects, 1),
        ViewerEvent::Prev => turn_page(state, &mut effects, -1),
        ViewerEvent::OutlinePick { page } => {
            if let ViewerState::Ready { source, page: current, highlight, .. } = state {
                let next = page.clamp(1, source.pages.max(1));
                *current = next;
                *highlight = highlight_on(highlight, next);
                effects.render = Some(next);
            }
        }
        ViewerEvent::OutlineToggle => {
            if let ViewerState::Ready { outline, .. } = state {
                *outline = match outline {
                    Outline::Shown => Outline::Hidden,
                    Outline::Hidden => Outline::Shown,
                };
            }
        }
        ViewerEvent::Close => *state = ViewerState::Closed,
    }
    effects
}
