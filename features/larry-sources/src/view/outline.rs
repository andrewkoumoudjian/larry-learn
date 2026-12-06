//! The outline: the source's headings as a column of rows on the tree-row rhythm (DESIGN.md §5),
//! each 24 pt tall and indented by its level so a chapter, its sections and their subsections read
//! as one tree. A press opens the page the heading starts on.
//!
//! The section being read — the last heading at or before the page on screen — takes the strong
//! ink. Nothing else is marked: the accent belongs to the cited passage on the page.

use opencode_ui::panel_chrome::ROW_H;
use opencode_ui::palette::Pal;
use opencode_ui::scroller::{self, Bar};
use opencode_ui::style::UI_SMALL;
use rune::{Anim, El, Tx, col, row, rule, text};

use crate::host::{SourceDoc, SourcesHost, dispatch};
use crate::state::ViewerEvent;
use crate::view::OUTLINE_W;

const INSTANT: Anim = Anim::INSTANT;
/// A heading's indent per level, under the column's own padding.
const INDENT: f32 = 12.0;

/// The outline column, beside the page.
pub fn column<H: SourcesHost + 'static>(
    p: &Pal,
    tab: &str,
    source: &SourceDoc,
    page: u32,
    headings: bool,
    notes: Option<El>,
) -> El {
    let reading = reading(source, page);
    let mut rows = col().key("sources-outline-rows").w_full().pb(12.0);
    if headings {
        for (index, row_at) in source.outline.iter().enumerate() {
            rows = rows.child(heading::<H>(p, tab, index, &row_at.title, row_at.level, row_at.page, reading));
        }
    }
    // What the reader marked in this source sits under its contents, in the same column and the
    // same scroller, so the two lists scroll together (`annotate::notes_section`).
    if let Some(notes) = notes {
        if headings {
            rows = rows.child(rule(0.5, p.border_muted));
        }
        rows = rows.child(notes);
    }
    let viewport = col().key("sources-outline-viewport").w_full().grow(1.0).min_h(0.0);
    let scroll = scroller::scroller("sources-outline-scroll").bar(Bar::Native).build::<H>(p, viewport, rows);
    // With the headings put away the column is the notes alone, which carry their own title.
    if !headings {
        return col().key("sources-outline").w(OUTLINE_W).shrink_by(0.0).h_full().min_h(0.0).pt(6.0).child(scroll);
    }
    col()
        .key("sources-outline")
        .w(OUTLINE_W)
        .shrink_by(0.0)
        .h_full()
        .min_h(0.0)
        .child(
            row()
                .key("sources-outline-head")
                .w_full()
                .h(24.0)
                .px(10.0)
                .pt(10.0)
                .center_y()
                .child(text("Contents").font(UI_SMALL).color(p.faint)),
        )
        .child(scroll)
}

/// One heading: the press opens its page, and the section being read is the strong ink.
fn heading<H: SourcesHost + 'static>(
    p: &Pal,
    tab: &str,
    index: usize,
    title: &str,
    level: u8,
    at: Option<u32>,
    reading: Option<usize>,
) -> El {
    let reading = reading == Some(index);
    let indent = 10.0 + f32::from(level.saturating_sub(1)) * INDENT;
    let mut line = row()
        .key(format!("sources-outline-row-{index}"))
        .w_full()
        .h(ROW_H)
        .pl(indent)
        .pr(8.0)
        .center_y()
        .radius(6.0)
        .hover(p.hover)
        .hover_motion(INSTANT, INSTANT)
        .role("button")
        .label(title.to_owned())
        .child(
            text(title.to_owned())
                .key("sources-outline-title")
                .font(UI_SMALL)
                .color(if reading { p.text } else { p.muted })
                .truncate(),
        );
    if let Some(page) = at {
        let tab = tab.to_owned();
        line = line.on_press_tx(move |s: &mut H, _: &mut Tx| {
            dispatch(s, &tab, ViewerEvent::OutlinePick { page });
        });
    }
    line
}

/// The index of the heading whose section the page falls in: the last one starting at or before it.
fn reading(source: &SourceDoc, page: u32) -> Option<usize> {
    let mut found = None;
    for (index, row) in source.outline.iter().enumerate() {
        if let Some(at) = row.page
            && at <= page
        {
            found = Some(index);
        }
    }
    found.or_else(|| {
        // A source whose outline carries no pages still names the first heading.
        source.outline.first().map(|_| 0).filter(|_| !source.outline.is_empty())
    })
}
