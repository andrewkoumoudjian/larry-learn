//! The PDF source viewer in the side pane (`features/larry-sources`): one tab per open source, under
//! the provider `larry-sources`, opened at a page, a chunk or a section.
//!
//! The crate owns what is drawn and the reader's place (`ViewerState`, one per tab); this module is
//! its host. It reads the source's metadata and outline on the frame thread (a file read and the
//! PDF's bookmarks), renders pages on a worker thread with `larry_kb::render::render_page`, keeps
//! the bitmaps per tab and page, and hands each landed page back to the machine as
//! `ViewerEvent::PageRendered` from the poll. The knowledge base is only opened for a cited chunk's
//! boxes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use larry_core::SourceTarget;
use larry_sources::{Overlay, Selection, SourceDoc, SourcesHost, ViewerEvent, ViewerState};
use opencode_kernel::Slot;
use opencode_ui::palette::Pal;
use rune::{Pixels, Tx};

use crate::App;

/// The provider's namespace, as the strip keys its tabs (`larry-sources:<source>`).
pub(crate) const PLUGIN: &str = "larry-sources";

/// Pages kept per tab: the one on screen and its neighbours, a zoom or two back.
const KEEP: usize = 6;

/// One open source.
struct Open {
    /// The file on disk.
    path: PathBuf,
    /// Its bytes, shared with the render threads.
    bytes: Arc<Vec<u8>>,
    /// The tab's title in the strip.
    title: String,
    /// The reader's place.
    state: ViewerState,
    /// Rendered pages: page → (width in pixels, bitmap), newest last.
    pages: Vec<(u32, u32, Pixels)>,
    /// The `(page, width)` a worker is rendering, so a frame never starts the same one twice.
    flying: Option<(u32, u32)>,
    /// Each rendered page's characters, boxes as page fractions, and its size in points: what the
    /// highlight drag selects from. Bounded to the pages currently in `pages`.
    text: HashMap<u32, PageText>,
    /// Last frame clock this tab was opened, listed in the strip, or drawn (used to evict closed
    /// PDF tabs and reclaim ~280 MiB of cached bitmaps/bytes).
    seen_at: std::cell::Cell<f64>,
}

/// The viewer's state: every open source, by tab id, and the pane it is drawn in.
#[derive(Default)]
pub struct Surface {
    open: HashMap<String, Open>,
    pane: std::cell::Cell<(f32, f32)>,
    scale: std::cell::Cell<f32>,
}

/// The viewer's state.
pub(crate) static SURFACE: Slot<Surface> = Slot::new();

/// A machine for a tab nobody opened: what a stale strip entry reads.
static CLOSED: ViewerState = ViewerState::Closed;

/// A page's characters as the highlight drag reads them, and its size in points.
type PageText = (Vec<(char, [f32; 4])>, [f32; 2]);

/// A page a worker finished (or a cache hit that skips re-uploading RGBA bytes).
enum Landed {
    Rendered {
        tab: String,
        page: u32,
        width: u32,
        height: u32,
        result: Result<Vec<u8>, String>,
        words: Option<PageText>,
    },
    Cached {
        tab: String,
        page: u32,
        width: u32,
    },
}

/// Pages rendered off the frame thread, until the poll takes them.
fn landed() -> &'static Mutex<Vec<Landed>> {
    static LANDED: OnceLock<Mutex<Vec<Landed>>> = OnceLock::new();
    LANDED.get_or_init(|| Mutex::new(Vec::new()))
}

/// The window's waker, so a landed page draws without waiting for input.
static WAKER: OnceLock<rune::Waker> = OnceLock::new();

/// Keeps the window's waker for the render threads.
pub(crate) fn setup(waker: rune::Waker) {
    WAKER.get_or_init(|| waker);
    kb::library_home();
}

/// Opens `path` at `target` in its own tab; `false` when the viewer cannot take it (a browser
/// build, an unreadable file), and the caller opens the file another way.
pub(crate) fn open(s: &mut App, session: &str, path: &Path, target: &SourceTarget, _tx: &mut Tx) -> bool {
    if cfg!(target_arch = "wasm32") {
        return false;
    }
    let tab = tab_id(&target.source);
    let known = s.kernel.slots.untracked(&SURFACE).open.get(&tab).is_some_and(|open| open.path == path);
    if !known {
        let Ok(bytes) = std::fs::read(path) else { return false };
        let title = path.file_stem().map_or_else(|| target.source.clone(), |stem| stem.to_string_lossy().into_owned());
        let open = Open {
            path: path.to_path_buf(),
            bytes: Arc::new(bytes),
            title,
            state: ViewerState::Closed,
            pages: Vec::new(),
            flying: None,
            text: HashMap::new(),
            seen_at: std::cell::Cell::new(*s.clock),
        };
        s.kernel.slots.get_mut(&SURFACE).open.insert(tab.clone(), open);
    } else if let Some(open) = s.kernel.slots.untracked(&SURFACE).open.get(&tab) {
        open.seen_at.set(*s.clock);
    }
    s.open_side_tab_for_session(session, &crate::panels::panel_key(PLUGIN, &tab), Some(crate::panels::SessionPane::Side), false, false);
    larry_sources::dispatch(s, &tab, ViewerEvent::Open(target.clone()));
    // The strip names the tab after the book once it is read: its short title, not the file name.
    let surface = s.kernel.slots.get_mut(&SURFACE);
    if let Some(open) = surface.open.get_mut(&tab)
        && let ViewerState::Ready { source, .. } = &open.state
    {
        open.title = source.short.clone();
    }
    true
}

/// The open sources' tabs, as the strip lists them.
pub(crate) fn tabs(s: &App, open_ids: &[String]) -> Vec<crate::panels::PanelTabDesc> {
    let surface = s.kernel.slots.get(&SURFACE);
    let now = *s.clock;
    open_ids
        .iter()
        .filter_map(|id| {
            surface.open.get(id).map(|open| {
                open.seen_at.set(now);
                crate::panels::PanelTabDesc::new(id.clone(), open.title.clone())
            })
        })
        .collect()
}

/// A source's tab, drawn at the pane's size.
pub(crate) fn view(s: &App, p: &Pal, ctx: &crate::panels::PanelViewCtx<'_>) -> rune::El {
    let surface = s.kernel.slots.untracked(&SURFACE);
    surface.pane.set(ctx.pane_size);
    surface.scale.set(ctx.env_scale);
    if let Some(open) = surface.open.get(&ctx.tab.id) {
        open.seen_at.set(*s.clock);
    }
    super::annotate::drawing_on(s, source_of(s, &ctx.tab.id));
    larry_sources::panel(s, p, &ctx.tab.id)
}

/// The pages the workers finished, into the cache and the machine.
pub(crate) fn poll(s: &mut App) {
    let done: Vec<Landed> = landed().lock().map(|mut queue| std::mem::take(&mut *queue)).unwrap_or_default();
    for item in done {
        let (tab, page, width, error) = match item {
            Landed::Cached { tab, page, width } => (tab, page, width, None),
            Landed::Rendered { tab, page, width, height, result, words } => {
                if let Some(words) = words
                    && let Some(open) = s.kernel.slots.get_mut(&SURFACE).open.get_mut(&tab)
                {
                    open.text.insert(page, words);
                }
                if let Some(open) = s.kernel.slots.get_mut(&SURFACE).open.get_mut(&tab)
                    && open.flying.is_some_and(|(at, _)| at == page)
                {
                    open.flying = None;
                }
                let error = match result {
                    Ok(rgba) => {
                        let pixels = Pixels::from_rgba(width, height, rgba);
                        let Some(open) = s.kernel.slots.get_mut(&SURFACE).open.get_mut(&tab) else { continue };
                        open.pages.retain(|(at, ..)| *at != page);
                        open.pages.push((page, width, pixels));
                        if open.pages.len() > KEEP {
                            let (evicted, ..) = open.pages.remove(0);
                            open.text.remove(&evicted);
                        }
                        None
                    }
                    Err(message) => Some(message),
                };
                (tab, page, width, error)
            }
        };
        let highlight = match &s.kernel.slots.untracked(&SURFACE).open.get(&tab).map(|open| &open.state) {
            Some(ViewerState::Ready { source, .. }) => {
                source.highlight.as_ref().filter(|(on, _)| *on == page).map(|(_, rects)| rects.clone()).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        larry_sources::dispatch(s, &tab, ViewerEvent::PageRendered { page, width, highlight, error });
    }
    evict_closed(s);
    sharpen(s);
}

/// Reclaims PDF bytes and page bitmaps for tabs that have been closed in the strip.
fn evict_closed(s: &mut App) {
    let now = *s.clock;
    let stale_tabs: Vec<String> = {
        let surface = s.kernel.slots.untracked(&SURFACE);
        if surface.open.len() <= 2 {
            return;
        }
        surface
            .open
            .iter()
            .filter(|(_, open)| open.flying.is_none() && now - open.seen_at.get() > 10.0)
            .map(|(tab, _)| tab.clone())
            .collect()
    };
    if !stale_tabs.is_empty() {
        let surface = s.kernel.slots.get_mut(&SURFACE);
        for tab in stale_tabs {
            surface.open.remove(&tab);
        }
    }
}

/// A page drawn from a bitmap rendered for a narrower pane (the first render runs before the pane
/// has a size, and a resize or a zoom changes it): rendered again at the width it is drawn at.
fn sharpen(s: &mut App) {
    let stale: Vec<(String, u32)> = {
        let surface = s.kernel.slots.untracked(&SURFACE);
        surface
            .open
            .iter()
            .filter_map(|(tab, open)| {
                let ViewerState::Ready { page, .. } = &open.state else { return None };
                if open.flying.is_some() {
                    return None;
                }
                let want = wanted_width(surface, open);
                let have = open.pages.iter().rev().find(|(at, ..)| at == page).map(|(_, width, _)| *width)?;
                (have.abs_diff(want) * 10 > want).then(|| (tab.clone(), *page))
            })
            .collect()
    };
    for (tab, page) in stale {
        s.render(&tab, page);
    }
}

/// The width in pixels a page of `open` is drawn at in this pane, clamped to `larry-kb`'s
/// `MAX_RENDER_WIDTH` (3000 px) so HiDPI / high-zoom panes never trigger an infinite re-render loop.
fn wanted_width(surface: &Surface, open: &Open) -> u32 {
    const OUTLINE_W: f32 = 220.0;
    const MAX_RENDER_WIDTH: f32 = 3000.0;
    let (zoom, outline_w) = match &open.state {
        ViewerState::Ready { zoom, outline, source, .. } => {
            let shown = *outline == larry_sources::Outline::Shown && !source.outline.is_empty();
            (*zoom, if shown { OUTLINE_W } else { 0.0 })
        }
        _ => (1.0, 0.0),
    };
    let (pane_w, _) = surface.pane.get();
    let scale = surface.scale.get().max(1.0);
    let draw_w = (pane_w - outline_w - 32.0).max(240.0);
    (draw_w * scale * zoom).round().clamp(64.0, MAX_RENDER_WIDTH) as u32
}

/// The open tab showing `source` (its id as the knowledge base knows it, or the link's).
fn showing<'a>(surface: &'a Surface, source: &str) -> Option<&'a Open> {
    surface.open.get(&tab_id(source)).or_else(|| {
        surface.open.values().find(|open| matches!(&open.state, ViewerState::Ready { source: doc, .. } if doc.id == source))
    })
}

/// `source`'s `page` characters, boxes as page fractions, once the page has rendered.
pub(crate) fn page_text<'a>(s: &'a App, source: &str, page: u32) -> Option<&'a [(char, [f32; 4])]> {
    showing(s.kernel.slots.untracked(&SURFACE), source)?.text.get(&page).map(|(chars, _)| chars.as_slice())
}

/// `source`'s page size in points, preferring the page currently on screen.
pub(crate) fn page_points(s: &App, source: &str) -> Option<[f32; 2]> {
    let open = showing(s.kernel.slots.untracked(&SURFACE), source)?;
    if let ViewerState::Ready { page, .. } = &open.state
        && let Some((_, size)) = open.text.get(page)
    {
        return Some(*size);
    }
    open.text.values().next().map(|(_, size)| *size)
}

/// `source`'s file and its bytes, for a render that runs off the frame thread: the viewer already
/// holds both while the page is on screen. A browser build has no PDFium and never asks.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn source_pdf(s: &App, source: &str) -> Option<(PathBuf, Arc<Vec<u8>>)> {
    let surface = s.kernel.slots.untracked(&SURFACE);
    let open = showing(surface, source)?;
    (!open.bytes.is_empty()).then(|| (open.path.clone(), open.bytes.clone()))
}

/// The window drawn again once a worker lands something: the waker the render threads use.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn wake() {
    if let Some(wake) = WAKER.get() {
        wake();
    }
}

/// The source the open viewer tab `tab` shows, as its annotations name it.
pub(crate) fn source_of(s: &App, tab: &str) -> Option<String> {
    match &s.kernel.slots.untracked(&SURFACE).open.get(tab)?.state {
        ViewerState::Ready { source, .. } => Some(source.id.clone()),
        _ => None,
    }
}

/// A source id as a strip tab id: the key is `<plugin>:<tab>`, so a `:` would split it.
fn tab_id(source: &str) -> String {
    source.replace(':', "_")
}

impl SourcesHost for App {
    fn viewer(&self, tab: &str) -> &ViewerState {
        self.kernel.slots.get(&SURFACE).open.get(tab).map_or(&CLOSED, |open| &open.state)
    }

    fn viewer_mut(&mut self, tab: &str) -> &mut ViewerState {
        let surface = self.kernel.slots.get_mut(&SURFACE);
        &mut surface
            .open
            .entry(tab.to_owned())
            .or_insert_with(|| Open {
                path: PathBuf::new(),
                bytes: Arc::new(Vec::new()),
                title: tab.to_owned(),
                state: ViewerState::Closed,
                pages: Vec::new(),
                flying: None,
                text: HashMap::new(),
                seen_at: std::cell::Cell::new(0.0),
            })
            .state
    }

    fn load(&mut self, target: &SourceTarget) -> Result<SourceDoc, String> {
        let tab = tab_id(&target.source);
        let (path, bytes) = {
            let surface = self.kernel.slots.untracked(&SURFACE);
            let open = surface.open.get(&tab).ok_or_else(|| format!("{} is not open", target.source))?;
            (open.path.clone(), open.bytes.clone())
        };
        let subject = super::lesson::subject_directory(self);
        kb::describe(&path, &bytes, target, subject.as_deref())
    }

    fn render(&mut self, tab: &str, page: u32) {
        let surface = self.kernel.slots.untracked(&SURFACE);
        let Some(open) = surface.open.get(tab) else { return };
        let width = wanted_width(surface, open);
        if open.flying == Some((page, width)) {
            return;
        }
        if open.pages.iter().any(|(at, w, _)| *at == page && *w == width) {
            landed_now(tab, page, width);
            return;
        }
        let (tab, bytes) = (tab.to_owned(), open.bytes.clone());
        if let Some(open) = self.kernel.slots.get_mut(&SURFACE).open.get_mut(&tab) {
            open.flying = Some((page, width));
        }
        std::thread::spawn(move || {
            let result = kb::render(&bytes, page, width);
            let words = kb::page_text(&bytes, page);
            let (w, h, rgba) = match result {
                Ok((w, h, rgba)) => (w, h, Ok(rgba)),
                Err(message) => (width, 0, Err(message)),
            };
            if let Ok(mut queue) = landed().lock() {
                queue.push(Landed::Rendered { tab, page, width: w, height: h, result: rgba, words });
            }
            if let Some(wake) = WAKER.get() {
                wake();
            }
        });
    }

    fn bitmap(&self, tab: &str, page: u32) -> Option<Pixels> {
        let surface = self.kernel.slots.get(&SURFACE);
        surface.open.get(tab)?.pages.iter().rev().find(|(at, ..)| *at == page).map(|(.., pixels)| pixels.clone())
    }

    fn overlays(&self, source: &str, page: u32) -> Vec<Overlay> {
        super::annotate::overlays(self, source, page)
    }

    fn select(&mut self, source: &str, page: u32, selection: Selection) {
        super::annotate::select(self, source, page, selection);
    }

    fn open_in_files(&mut self, source: &str, section: Option<&str>) {
        let mut target = SourceTarget::source(source);
        target.section = section.map(str::to_owned);
        super::sources::open_source(self, target);
    }

    fn pane(&self) -> (f32, f32) {
        self.kernel.slots.untracked(&SURFACE).pane.get()
    }

    fn scale(&self) -> f32 {
        self.kernel.slots.untracked(&SURFACE).scale.get().max(1.0)
    }
}

/// A page already in the cache at the width asked for: signals the machine without re-copying or
/// re-uploading the RGBA bitmap.
fn landed_now(tab: &str, page: u32, width: u32) {
    if let Ok(mut queue) = landed().lock() {
        queue.push(Landed::Cached { tab: tab.to_owned(), page, width });
    }
}

/// The knowledge-base side: PDFium and the index exist only in a native build.
#[cfg(not(target_arch = "wasm32"))]
mod kb {
    use std::path::Path;

    use larry_core::SourceTarget;
    use larry_sources::{OutlineRow, SourceDoc, SourceKind};

    /// The source's metadata, its outline, and the cited chunk's boxes.
    pub fn describe(path: &Path, bytes: &[u8], target: &SourceTarget, subject: Option<&Path>) -> Result<SourceDoc, String> {
        let is_pdf = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
        let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let index = subject.and_then(|dir| larry_kb::Kb::open_metadata_only(dir).ok().flatten());
        let meta = index.as_ref().and_then(|kb| kb.sources().ok()).and_then(|sources| {
            sources.into_iter().find(|meta| meta.id == target.source || meta.path.file_stem().is_some_and(|s| s.to_string_lossy() == stem))
        });
        let own = if is_pdf { larry_kb::render::title(bytes) } else { None };
        let (title, short) = meta.as_ref().map_or_else(
            || own.clone().map_or_else(|| (stem.clone(), stem.clone()), |title| (title.clone(), title)),
            |meta| (meta.title.clone(), meta.short.clone()),
        );
        if !is_pdf {
            let id = meta.map_or(stem, |meta| meta.id);
            return Ok(SourceDoc { target: target.clone(), id, title, short, kind: SourceKind::Text, pages: 1, outline: Vec::new(), highlight: None });
        }
        let pages = larry_kb::render::page_count(bytes).map_err(|error| error.to_string())?;
        let outline = larry_kb::render::outline(bytes)
            .into_iter()
            .map(|entry| OutlineRow { level: entry.level.clamp(1, 3) as u8, title: entry.title, page: entry.page })
            .collect();
        let highlight = match (&index, &target.chunk) {
            (Some(kb), Some(chunk)) => larry_kb::render::chunk_rects(kb, chunk).ok(),
            _ => None,
        };
        let id = meta.map_or_else(|| target.source.clone(), |meta| meta.id);
        Ok(SourceDoc { target: target.clone(), id, title, short, kind: SourceKind::Pdf, pages, outline, highlight })
    }

    /// PDFium's home: the app's own data folder, where the pinned build is fetched on first render.
    pub fn library_home() {
        if let Some(app) = crate::dirs::app() {
            larry_kb::render::use_library_dir(&app.data().join("pdfium"));
        }
    }

    /// A page's characters, boxes as fractions of the page, and its size in points.
    pub fn page_text(bytes: &[u8], page: u32) -> Option<super::PageText> {
        let chars = larry_kb::render::page_chars(bytes, page).ok()?;
        let (w, h) = (chars.width.max(1.0), chars.height.max(1.0));
        let boxes = chars.chars.into_iter().map(|(c, [x0, y0, x1, y1])| (c, [x0 / w, y0 / h, x1 / w, y1 / h])).collect();
        Some((boxes, [w, h]))
    }

    /// One page as RGBA, `width` pixels wide.
    pub fn render(bytes: &[u8], page: u32, width: u32) -> Result<(u32, u32, Vec<u8>), String> {
        larry_kb::render::render_page(bytes, page, width).map_err(|error| error.to_string())
    }
}

/// A browser build has no PDFium: the viewer never opens there ([`open`] refuses first).
#[cfg(target_arch = "wasm32")]
mod kb {
    use std::path::Path;

    use larry_core::SourceTarget;
    use larry_sources::SourceDoc;

    pub fn describe(_path: &Path, _bytes: &[u8], _target: &SourceTarget, _subject: Option<&Path>) -> Result<SourceDoc, String> {
        Err("Open this source in the desktop app.".to_owned())
    }

    pub fn render(_bytes: &[u8], _page: u32, _width: u32) -> Result<(u32, u32, Vec<u8>), String> {
        Err("Open this source in the desktop app.".to_owned())
    }

    pub fn library_home() {}

    pub fn page_text(_bytes: &[u8], _page: u32) -> Option<super::PageText> {
        None
    }
}
