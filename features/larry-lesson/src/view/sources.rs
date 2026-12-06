//! The Sources tab: everything the learner gave this course, what the index made of it, and which
//! part of it teaches a subskill.
//!
//! The list is the file tree's (`opencode_ui::panel_chrome`: 28 pt rows, 21.5 an indent step), the
//! index status is weak words rather than a badge, the outline nests the way the index nested it,
//! and a press opens the place in the source viewer through the host
//! ([`LessonHost::open_source`](crate::host::LessonHost::open_source)). Adding a material is one
//! quiet row that posts [`LessonHost::add_material`](crate::host::LessonHost::add_material): the
//! shell owns the picker and the ingest, the panel only asks.
//!
//! [`step`] is this tab's own machine: which outlines are open is a set of source ids, so nothing
//! can encode the same fact twice.

use larry_library::SourceTarget;
use opencode_ui::palette::Pal;
use opencode_ui::panel_chrome::{INDENT, ROW_H};
use opencode_ui::style::{INSTANT, UI, UI_MED, UI_SMALL};
use rune::{El, Tx, col, row, text};
use rune_theme_opencode::icons as ic;

use crate::host::LessonHost;
use crate::indexing::IndexState;
use crate::knowledge::OutlineNode;
use crate::material::MaterialState;
use crate::sources::{FileKind, RowStage, SourceEntry, SourcesData};
use crate::state::Effects;
use crate::view::{PAD, ROW_INSET, markdown, section};

/// Between the list and the catalog below it.
const SECTION_GAP: f32 = 16.0;
/// Below this pane width a row drops its index words and keeps the title and kind.
const STATUS_W: f32 = 250.0;

/// What the tab is showing: no subject read yet, or the materials with their outlines.
///
/// The empty state is [`SourcesState::Ready`] with nothing in it, because "no materials yet" and
/// "not read yet" are different sentences and only the host knows which one is true.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SourcesState {
    /// The host has not read a subject for this pane yet.
    #[default]
    Unknown,
    /// Read: the materials, and the ids of the sources whose outlines are open.
    Ready(Box<Ready>),
}

/// The tab with materials to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ready {
    /// Everything the tab draws.
    pub data: SourcesData,
    /// The sources whose outlines are open, by id.
    pub open: Vec<String>,
}

impl SourcesState {
    /// The tab with `data` showing.
    pub fn ready(data: SourcesData) -> Self {
        Self::Ready(Box::new(Ready {
            data,
            open: Vec::new(),
        }))
    }

    /// The materials being shown, once a subject has been read.
    pub fn data(&self) -> Option<&SourcesData> {
        match self {
            Self::Unknown => None,
            Self::Ready(ready) => Some(&ready.data),
        }
    }

    /// Whether `source`'s outline is open.
    pub fn is_open(&self, source: &str) -> bool {
        match self {
            Self::Unknown => false,
            Self::Ready(ready) => ready.open.iter().any(|open| open == source),
        }
    }
}

/// What the tab is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourcesEvent {
    /// The subject's materials were read: `None` means no subject is open here.
    DataChanged { data: Option<SourcesData> },
    /// A material's row was pressed: open or close its outline.
    ToggleOutline { source: String },
    /// A material or one of its headings was pressed: open it in the source viewer.
    OpenSource { target: SourceTarget },
    /// *Add material*: the shell opens a picker and indexes what it gets.
    AddMaterial,
}

/// The one transition: `(state, event) -> effects`.
pub fn step(state: &mut SourcesState, event: SourcesEvent) -> Effects {
    match event {
        SourcesEvent::DataChanged { data } => data_changed(state, data),
        SourcesEvent::ToggleOutline { source } => toggle(state, &source),
        // The host's work, run by [`dispatch`]: a transition performs no I/O.
        SourcesEvent::OpenSource { .. } | SourcesEvent::AddMaterial => Effects::redraw(),
    }
}

/// Step the tab for `event`, and hand the presses that are the host's work to the host.
pub fn dispatch<H: LessonHost + ?Sized>(host: &mut H, event: SourcesEvent) -> Effects {
    match &event {
        SourcesEvent::OpenSource { target } => host.open_source(target.clone()),
        SourcesEvent::AddMaterial => host.add_material(),
        SourcesEvent::DataChanged { .. } | SourcesEvent::ToggleOutline { .. } => {}
    }
    step(host.sources_tab_mut(), event)
}

fn data_changed(state: &mut SourcesState, data: Option<SourcesData>) -> Effects {
    let before = state.data().cloned();
    let open = match state {
        SourcesState::Ready(ready) => ready.open.clone(),
        SourcesState::Unknown => Vec::new(),
    };
    *state = match data {
        // The open outlines carry over, as `CurriculumState`'s open objectives do: an index pass
        // that finishes must not fold the tree the learner is reading.
        Some(data) => SourcesState::Ready(Box::new(Ready { data, open })),
        None => SourcesState::Unknown,
    };
    Effects {
        redraw: before != state.data().cloned(),
        ..Effects::NONE
    }
}

fn toggle(state: &mut SourcesState, source: &str) -> Effects {
    let SourcesState::Ready(ready) = state else {
        return Effects::NONE;
    };
    match ready.open.iter().position(|open| open == source) {
        Some(at) => {
            ready.open.remove(at);
        }
        None => ready.open.push(source.to_owned()),
    }
    Effects::redraw()
}

/// The whole tab for `host`.
pub fn view<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let panel = host.panel_width();
    let state = host.sources_tab();
    let material = host.material();
    let index = host.index();
    let frame = col()
        .key("sources-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(p.bg_base)
        .child(header(p, state, material, index));
    let body = match state.data() {
        Some(data) if !data.is_empty() => flow::<H>(host, p, state, data, panel),
        Some(_) => empty::<H>(p, material),
        None => unknown(p),
    };
    frame.child(body)
}

/// `Sources`, and how many the index has read — or what is being added or indexed, while it is.
fn header(p: &Pal, state: &SourcesState, material: &MaterialState, index: &IndexState) -> El {
    let meta = material
        .summary()
        .or_else(|| index.summary())
        .or_else(|| state.data().filter(|data| !data.is_empty()).map(|data| {
            let total = data.all().count();
            match data.indexed() {
                0 => format!("{total} provided · not indexed"),
                indexed if indexed == total => format!("{total} provided · indexed"),
                indexed => format!("{total} provided · {indexed} indexed"),
            }
        }));
    col()
        .key("sources-head")
        .w_full()
        .shrink_by(0.0)
        .px(PAD)
        .pt(12.0)
        .pb(6.0)
        .gap(4.0)
        .child(
            text("Sources".to_owned())
                .key("sources-title")
                .font(UI_MED)
                .color(p.text)
                .truncate(),
        )
        .children(meta.map(|line| {
            text(line)
                .key("sources-meta")
                .font(UI_SMALL)
                .color(p.faint)
                .truncate()
        }))
        .child(rune::rule(0.5, p.border_muted))
}

/// The scrolling list: every material, its outline when open, the catalog, and *Add material*.
fn flow<H: LessonHost + 'static>(
    host: &H,
    p: &Pal,
    state: &SourcesState,
    data: &SourcesData,
    panel: f32,
) -> El {
    let material = host.material();
    let mut content = col().key("sources-flow").w_full().px(ROW_INSET).pt(4.0).pb(20.0);
    let mut list = col().key("sources-list").w_full();
    for entry in data.all() {
        let open = state.is_open(&entry.id);
        // The copy in flight says one thing for every row; the indexer's own words are per file.
        let stage = material_stage(material).or_else(|| host.index_row(&entry.path));
        list = list
            .child(source_row::<H>(p, entry, open, stage, panel))
            .children(open.then(|| outline::<H>(p, entry)));
    }
    content = content
        .child(list)
        .child(add::<H>(p).mt(8.0))
        .children(material.failure().map(|message| failure(p, message)));
    if !data.catalog.trim().is_empty() {
        content = content
            .child(section(p, "sources-catalog-head", "Catalog", None, SECTION_GAP))
            .child(markdown::prose(p, untitled(&data.catalog), text_width(panel)));
    }
    let viewport = col()
        .key("sources-scroll-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll_edge_fade(10.0);
    opencode_ui::scroller::scroller("sources-scroll")
        .bar(opencode_ui::scroller::Bar::Native)
        .build::<H>(p, viewport, content)
}

/// The reading column inside the pane's insets.
fn text_width(panel: f32) -> f32 {
    (panel - 2.0 * (ROW_INSET + 8.0)).max(160.0)
}

/// While the chosen files copy in, every row says so: the copy is the tab's work, not one file's.
fn material_stage(material: &MaterialState) -> Option<RowStage> {
    matches!(material, MaterialState::Copying { .. }).then_some(RowStage::Preparing)
}

/// One material: its file glyph, its title, how much of it there is, and whether it is indexed.
///
/// A row is a door to the document: pressing it opens the file. Its outline is a second door of
/// its own, held by the chevron at the row's start (`panel_chrome::tree_row`'s disclosure), so a
/// textbook can be opened *and* unfolded rather than only one of the two.
fn source_row<H: LessonHost + 'static>(
    p: &Pal,
    entry: &SourceEntry,
    open: bool,
    stage: Option<RowStage>,
    panel: f32,
) -> El {
    let target = entry.target();
    let has_outline = !entry.outline.is_empty();
    let mut line = row()
        .key(format!("source-{}", entry.id))
        .role("button")
        .label(entry.title.clone())
        .help(format!("Open {}", entry.path))
        .w_full()
        .h(ROW_H)
        .pl(8.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .hover(p.hover)
        .hover_motion(INSTANT, INSTANT)
        .on_press_tx(move |s: &mut H, _: &mut Tx| {
            dispatch(
                s,
                SourcesEvent::OpenSource {
                    target: target.clone(),
                },
            );
        });
    if has_outline {
        let id = entry.id.clone();
        let glyph = if open { &ic::CHEVRON_DOWN } else { &ic::CHEVRON_RIGHT };
        line = line.child(
            row()
                .key(format!("source-disclosure-{}", entry.id))
                .role("button")
                .label(if open {
                    "Hide its outline".to_owned()
                } else {
                    "Show its outline".to_owned()
                })
                .size(14.0, 14.0)
                .center()
                // The outline's own row corner, which the headings below this row use.
                .radius(4.0)
                .hover(p.hover)
                .hover_motion(INSTANT, INSTANT)
                .on_press_tx(move |s: &mut H, _: &mut Tx| {
                    dispatch(
                        s,
                        SourcesEvent::ToggleOutline {
                            source: id.clone(),
                        },
                    );
                })
                .child(rune::icon(glyph, 12.0).color(p.icon_muted)),
        );
    }
    line = line
        .child(rune::icon(kind_icon(entry.kind), 16.0).color(p.icon))
        .child(
            text(entry.title.clone())
                .key("name")
                .font(UI)
                .color(p.text)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    if panel >= STATUS_W {
        // While a material is being added its own words replace the kind and page count: it is
        // not indexed yet, and `indexing…` says more than `PDF · not indexed`.
        let (words, ink) = match stage {
            Some(stage) => {
                let (words, danger) = stage.words();
                (words, if danger { p.danger } else { p.faint })
            }
            None => (entry.detail(), p.faint),
        };
        line = line.child(
            text(words)
                .key("detail")
                .font(UI_SMALL)
                .color(ink)
                .truncate()
                .shrink()
                .max_w(160.0),
        );
    }
    line
}

/// A file kind's glyph: the document for prose and textbooks, code lines for the formats that are
/// text, and the folder's own mark for anything else. One ink, so the glyph says the kind and
/// nothing says a colour.
fn kind_icon(kind: FileKind) -> &'static rune::Icon {
    match kind {
        FileKind::Markdown | FileKind::Text | FileKind::Html => &ic::CODE_LINES,
        FileKind::Pdf | FileKind::Epub | FileKind::Other => &ic::FILE_DOCUMENT,
    }
}

/// A source's outline, nested by its heading levels; a press opens that heading's page.
fn outline<H: LessonHost + 'static>(p: &Pal, entry: &SourceEntry) -> El {
    let mut list = col()
        .key(format!("outline-{}", entry.id))
        .w_full()
        .pl(8.0)
        .pb(4.0);
    for node in &entry.outline {
        list = list.children(node_rows::<H>(p, entry, node, 1));
    }
    list
}

/// One heading and its children, each a row that opens the source at that page.
fn node_rows<H: LessonHost + 'static>(
    p: &Pal,
    entry: &SourceEntry,
    node: &OutlineNode,
    depth: u8,
) -> Vec<El> {
    let target = entry.target_at(node);
    let label = node.label();
    let page = node.page;
    let mut rows = vec![
        row()
            .key(format!("outline-{}-{page}-{label}", entry.id))
            .role("button")
            .label(label.clone())
            .help(format!("Open page {page}"))
            .w_full()
            .h(22.0)
            .pl(8.0 + f32::from(depth) * INDENT)
            .pr(8.0)
            .gap(8.0)
            .center_y()
            .radius(4.0)
            .hover(p.hover)
            .hover_motion(INSTANT, INSTANT)
            .on_press_tx(move |s: &mut H, _: &mut Tx| {
                dispatch(
                    s,
                    SourcesEvent::OpenSource {
                        target: target.clone(),
                    },
                );
            })
            .child(
                text(label)
                    .key("label")
                    .font(UI_SMALL)
                    .color(p.muted)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
            .child(
                text(format!("p. {page}"))
                    .key("page")
                    .font(UI_SMALL)
                    .color(p.faint)
                    .shrink_by(0.0),
            ),
    ];
    for child in &node.children {
        rows.extend(node_rows::<H>(p, entry, child, depth + 1));
    }
    rows
}

/// *Add material*: one quiet row, and the shell owns the picker and the ingest.
fn add<H: LessonHost + 'static>(p: &Pal) -> El {
    row()
        .key("sources-add")
        .role("button")
        .label("Add material")
        .w_full()
        .h(ROW_H)
        .pl(8.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .hover(p.hover)
        .hover_motion(INSTANT, INSTANT)
        .on_press_tx(|s: &mut H, _: &mut Tx| {
            dispatch(s, SourcesEvent::AddMaterial);
        })
        .child(rune::icon(&ic::PLUS, 14.0).color(p.icon_muted))
        .child(
            text("Add material")
                .key("label")
                .font(UI)
                .color(p.muted)
                .truncate(),
        )
}

/// A subject with no materials yet: the one sentence, and the same one action.
fn empty<H: LessonHost + 'static>(p: &Pal, material: &MaterialState) -> El {
    col()
        .key("sources-empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAD + 12.0)
        .gap(10.0)
        .items_center()
        .justify_center()
        .child(
            text("No materials yet")
                .key("sources-empty-title")
                .font(UI)
                .color(p.muted),
        )
        .child(
            text("Add the syllabus or a textbook and it is indexed here")
                .key("sources-empty-line")
                .font(UI_SMALL)
                .color(p.faint)
                .align(rune::Align::Center),
        )
        .child(add::<H>(p))
        .children(material.failure().map(|message| failure(p, message)))
}

/// A failure the learner must act on: one line, in the danger ink (DESIGN.md §2 — `danger` appears
/// only where something failed).
fn failure(p: &Pal, message: &str) -> El {
    text(message.to_owned())
        .key("sources-failure")
        .font(UI_SMALL)
        .color(p.danger)
        .w_full()
        .pl(8.0)
        .pr(8.0)
        .pt(2.0)
}

/// No subject read yet: the tab was opened before a session settled on a directory.
fn unknown(p: &Pal) -> El {
    col()
        .key("sources-unknown")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAD + 12.0)
        .items_center()
        .justify_center()
        .child(
            text("Materials appear with a subject")
                .key("sources-unknown-line")
                .font(UI_SMALL)
                .color(p.faint)
                .align(rune::Align::Center),
        )
}

/// The catalog without its own `# Source catalog` title: the section head above it already names
/// it, and a document title inside a panel section reads louder than the panel's own headings.
fn untitled(catalog: &str) -> &str {
    let body = catalog.trim_start();
    match body.strip_prefix("# ") {
        Some(rest) => rest.split_once('\n').map_or("", |(_, after)| after),
        None => body,
    }
}
