//! The source viewer: a toolbar, then the page column with the outline beside it.
//!
//! The toolbar is the file viewer's bar (`features/files/src/viewer/toolbar.rs`): 25 pt buttons,
//! 5 pt corners, the glyph in `icon-muted` and the fill only while hovered. The page column is the
//! app's scroller (`opencode_ui::scroller`) and the outline is a column of rows on the tree-row
//! rhythm (DESIGN.md §5). One accent, and it belongs to the cited passage: nothing else is tinted.

pub mod outline;
pub mod page;
pub mod toolbar;

use larry_library::SourceTarget;
use opencode_ui::palette::Pal;
use opencode_ui::style::{UI, UI_MED, UI_SMALL};
use opencode_ui::widgets;
use rune::{El, Tx, col, row, rule, text};
use rune_kit::ButtonVariant;

use crate::annotate::AnnotateHost;
use crate::host::{SourceDoc, SourceKind, SourcesHost, dispatch};
use crate::state::{Outline, ViewerEvent, ViewerState};

/// The panel's inset: the panel strip's own 12 (`features/panels/src/view/strip.rs`).
pub const PAD: f32 = 12.0;
/// The outline's column width, in points.
pub const OUTLINE_W: f32 = 150.0;

/// Where the reader is in the source on screen: the four things a page is drawn from, carried
/// together so the page column and the outline agree by construction.
pub struct Reading<'a> {
    /// The source, resolved.
    pub source: &'a SourceDoc,
    /// The 1-based page on screen.
    pub page: u32,
    /// How many times over the page is drawn.
    pub zoom: f32,
    /// The cited chunk's boxes, and the page they are on.
    pub highlight: Option<&'a (u32, Vec<[f32; 4]>)>,
    /// Whether the outline is beside the page.
    pub outline: Outline,
}

/// The whole panel for `tab`, at the pane's size.
pub fn panel<H: SourcesHost + AnnotateHost + 'static>(host: &H, p: &Pal, tab: &str) -> El {
    let state = host.viewer(tab);
    let (title, bar) = match state {
        ViewerState::Ready { source, page, zoom, outline, .. } => (
            source.short.clone(),
            toolbar::bar::<H>(p, tab, *page, source.pages.max(1), *zoom, *outline),
        ),
        ViewerState::Loading { target } => (target.source.clone(), toolbar::bar::<H>(p, tab, 0, 0, 0.0, Outline::Hidden)),
        _ => (String::new(), toolbar::bar::<H>(p, tab, 0, 0, 0.0, Outline::Hidden)),
    };
    let heading = if title.trim().is_empty() { "Source".to_owned() } else { title };
    let mut frame = col()
        .key("sources-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(p.bg_base)
        .child(text(heading).key("sources-title").w_full().px(PAD).pt(12.0).pb(4.0).font(UI_MED).color(p.text).truncate())
        .child(bar)
        // Select · Highlight · Pen · Eraser, and the pen's inks: the page is the canvas.
        .child(row().key("sources-tools-row").w_full().px(PAD).pb(6.0).child(crate::annotate::ink::tools_bar(host, p)))
        .child(rule(0.5, p.border_muted));
    frame = match state {
        ViewerState::Closed => frame.child(note(p, "No source open")),
        ViewerState::Loading { target } => frame.child(note(p, format!("Opening {}…", target.source))),
        ViewerState::Failed { message, target } => {
            frame.child(failed::<H>(p, tab, message, target.as_ref()))
        }
        ViewerState::Ready { source, page, zoom, highlight, outline, .. } => frame.child(body(
            host,
            p,
            tab,
            Reading { source, page: *page, zoom: *zoom, highlight: highlight.as_ref(), outline: *outline },
        )),
    };
    frame
}

/// The page column, and the outline beside it while it is shown.
fn body<H: SourcesHost + AnnotateHost + 'static>(host: &H, p: &Pal, tab: &str, reading: Reading<'_>) -> El {
    // A browser build has no PDFium: it says so, in one line, and offers nothing else.
    if cfg!(target_arch = "wasm32") && reading.source.kind == SourceKind::Pdf {
        return note(p, "Open this source in the desktop app");
    }
    let outlined = reading.outline == Outline::Shown && !reading.source.outline.is_empty();
    // The reader's marks on this source, in the same column under its contents. They outlast the
    // Contents lever: putting the headings away keeps what the learner wrote in view.
    let notes = crate::annotate::notes_section::<H>(host, p, tab, &reading.source.id);
    let side = outlined || notes.is_some();
    let mut pane = row()
        .key("sources-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_stretch();
    if side {
        pane = pane
            .child(outline::column::<H>(p, tab, reading.source, reading.page, outlined, notes))
            .child(rule(0.5, p.border_muted));
    }
    let room = (host.pane().0 - 2.0 * PAD - if side { OUTLINE_W } else { 0.0 }).max(120.0);
    pane.child(page::column::<H>(host, p, tab, &reading, room))
}

/// One sentence, on the panel's left edge: a closed panel, or a source opening.
fn note(p: &Pal, line: impl Into<String>) -> El {
    col()
        .key("sources-note")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAD)
        .pt(16.0)
        .child(text(line.into()).key("sources-note-line").font(UI_SMALL).color(p.faint))
}

/// What went wrong, in the ink the app uses when something failed, and — when the place is still
/// known — the one action that tries it again.
fn failed<H: SourcesHost + AnnotateHost + 'static>(
    p: &Pal,
    tab: &str,
    message: &str,
    target: Option<&SourceTarget>,
) -> El {
    let mut block = col()
        .key("sources-failed")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAD)
        .pt(16.0)
        .gap(4.0)
        .child(text("This source did not open").key("sources-failed-title").font(UI).color(p.text))
        .child(text(message.to_owned()).key("sources-failed-line").font(UI_SMALL).color(p.danger));
    if let Some(target) = target {
        let target = target.clone();
        let tab = tab.to_owned();
        block = block.child(
            row()
                .key("sources-failed-actions")
                .w_full()
                .mt(8.0)
                .child(
                    widgets::button("Try again", ButtonVariant::GhostMuted)
                        .on_press_tx(move |s: &mut H, _tx: &mut Tx| {
                            dispatch(s, &tab, ViewerEvent::Open(target.clone()));
                        })
                        .build(opencode_ui::palette::kit(p))
                        .key("sources-retry"),
                ),
        );
    }
    block
}
