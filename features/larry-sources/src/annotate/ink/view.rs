//! The layer the page is a canvas on: the ink over a page, the colour of each stroke, the live
//! selection wash, the drag, and the toolbar's tool control.
//!
//! Everything here reads the host and draws; every state is the machine's (`super`). The layer is
//! absolute over the page box at the page's size, so a press is a fraction: `g.x / drawn_w`.

use larry_library::annotations::{InkColor, Stroke};
use opencode_ui::palette::Pal;
use opencode_ui::style::UI_SMALL;
use rune::{Anim, Color, Drag, El, Path, Phase, Shape, Tx, canvas_with, el, row, text};

use crate::annotate::overlay::fraction;
use crate::annotate::state::Event as SelectionEvent;
use crate::annotate::AnnotateHost;
use super::{Event, JOIN, ToolState, covered, erased, lines, outline, same_source, selection};

const INSTANT: Anim = Anim::INSTANT;


/// Every stroke's points, in the element's own points.
fn element_points(points: &[[f32; 3]], drawn: [f32; 2]) -> Vec<[f32; 3]> {
    points.iter().map(|point| [point[0] * drawn[0], point[1] * drawn[1], point[2]]).collect()
}

/// The ink layer over a page: every drawing, the group still being drawn, the live selection, and the
/// drag.
///
/// `drawn_w`/`drawn_h` are the page element's size in points: the layer covers exactly it, and a press
/// is a fraction (`g.x / drawn_w`). Every tool takes the drag, Select first among them: the page is a
/// bitmap, so the layer's own reading of the text layer is how a learner selects a passage at all.
pub fn ink_layer<H: AnnotateHost + 'static>(
    host: &H,
    p: &Pal,
    source: &str,
    page: u32,
    drawn_w: f32,
    drawn_h: f32,
) -> El {
    let drawn = [drawn_w.max(1.0), drawn_h.max(1.0)];
    let mut inked: Vec<(Stroke, Color)> = host
        .annotations()
        .iter()
        .filter(|annotation| annotation.is_ink() && annotation.page == Some(page) && same_source(&annotation.source, source))
        .flat_map(|annotation| annotation.strokes.iter().map(move |stroke| (stroke.clone(), ink_color(p, stroke.color))))
        .collect();
    for stroke in host.ink().state.pending(page) {
        let color = ink_color(p, stroke.color);
        inked.push((stroke, color));
    }
    let canvas = canvas_with(move |[w, h], _scale| {
        let mut shape = Shape::new();
        for (stroke, color) in &inked {
            let points = element_points(&stroke.points, [w, h]);
            let polygon = outline(&points, stroke.width * w);
            // Under the nonzero rule: a freehand outline crosses itself at a sharp turn and at its
            // caps, which `Shape::fill`'s simple-polygon fill paints as a wedge.
            if polygon.len() >= 3 {
                shape = shape.fill_path(&Path::new().polygon(polygon), *color);
            }
        }
        shape
    })
    .key("ink-canvas")
    .absolute(0.0, 0.0)
    .size(drawn[0], drawn[1]);
    let mut layer = el()
        .key("ink-layer")
        .absolute(0.0, 0.0)
        .size(drawn[0], drawn[1])
        .child(canvas)
        .children(wash(host, source, page, drawn));
    let owned = source.to_owned();
    layer = layer.on_drag(move |s: &mut H, g: &mut Drag, tx: &mut Tx| drag(s, g, tx, &owned, page, drawn));
    layer
}

/// The live selection wash: the lines the current highlight drag covers.
fn wash<H: AnnotateHost + 'static>(host: &H, source: &str, page: u32, drawn: [f32; 2]) -> Vec<El> {
    let tint = crate::view::page::wash::selecting();
    wash_rects(host, source, page)
        .into_iter()
        .enumerate()
        .map(|(index, rect)| {
            el().key(format!("ink-wash-{index}"))
                .absolute(rect[0] * drawn[0], rect[1] * drawn[1])
                .size(((rect[2] - rect[0]) * drawn[0]).max(1.0), ((rect[3] - rect[1]) * drawn[1]).max(1.0))
                .radius(2.0)
                .fill(tint)
        })
        .collect()
}

/// The boxes the wash covers on `source`'s `page`, as page fractions: the highlight drag in flight, or
/// the selection the bar is open on once the drag has landed.
///
/// A drag's boxes come from the page's characters, so the wash follows the words rather than the
/// pointer; a landed selection's come from the record's PDF points, divided by the page.
fn wash_rects<H: AnnotateHost + 'static>(host: &H, source: &str, page: u32) -> Vec<[f32; 4]> {
    if let Some((from, to)) = host.ink().state.selecting(page)
        && let Some(boxes) = host.page_text(source, page)
        && let Some((start, end)) = covered(boxes, from, to)
    {
        return lines(&boxes[start..=end].iter().map(|(_, rect)| *rect).collect::<Vec<_>>());
    }
    let Some(selection) = host.annotate().state.selection() else {
        return Vec::new();
    };
    if !same_source(&selection.source, source) || selection.page != Some(page) {
        return Vec::new();
    }
    let points = host.page_points(source);
    selection.rects.iter().map(|rect| fraction(*rect, points)).collect()
}

/// The drag, as the machine's events. The eraser's hits and the selection's characters are read here,
/// because only the host has them; every state stays in [`step`].
fn drag<H: AnnotateHost + 'static>(s: &mut H, g: &mut Drag, tx: &mut Tx, source: &str, page: u32, drawn: [f32; 2]) {
    tx.instant();
    let at = [(g.x / drawn[0]).clamp(0.0, 1.0), (g.y / drawn[1]).clamp(0.0, 1.0)];
    let now = tx.clock();
    let tool = s.ink().tool;
    match g.phase {
        Phase::Down => {
            s.post_ink(source, Event::Down { page, at, pressure: 1.0, now });
            if tool == ToolState::Eraser {
                rub(s, source, page, at);
            }
            if tool.ink().is_some() {
                // The group's deadline, so a stroke is written even if the pointer never moves again.
                tx.wake_at(now + JOIN);
            }
        }
        Phase::Move => {
            s.post_ink(source, Event::Move { at, pressure: 1.0 });
            if tool == ToolState::Eraser {
                rub(s, source, page, at);
            }
        }
        Phase::Up => {
            let from = s.ink().state.selecting(page).map(|(from, _)| from);
            // Select and Highlight both read a range: Select is what the layer is in by default, and
            // dragging a passage is the first thing a reader tries.
            let settled = match (tool, from) {
                (ToolState::Select | ToolState::Highlight, Some(from)) => {
                    let boxes = s.page_text(source, page).map(<[(char, [f32; 4])]>::to_vec);
                    let points = s.page_points(source);
                    boxes.and_then(|boxes| selection(source, page, from, at, &boxes, points, drawn))
                }
                _ => None,
            };
            s.post_ink(source, Event::Up { at, pressure: 1.0, now });
            if let Some(selection) = settled {
                s.post(SelectionEvent::Select(selection));
            }
            if tool.ink().is_some() {
                tx.wake_at(now + JOIN);
            }
        }
    }
}

/// The eraser's hit test, posted as the ids it found.
fn rub<H: AnnotateHost + 'static>(s: &mut H, source: &str, page: u32, at: [f32; 2]) {
    let ids = erased(s.annotations(), source, page, at);
    if !ids.is_empty() {
        s.post_ink(source, Event::Erase { ids });
    }
}

/// The viewer toolbar's tool control: Select · Highlight · Pen · Eraser, and the four inks while the
/// pen is on. The same 25 pt faces the bar's other levers use (`view/toolbar.rs`), with words where a
/// glyph would be, because a mode has to be readable at a glance.
pub fn tools_bar<H: AnnotateHost + 'static>(host: &H, p: &Pal) -> El {
    let tool = host.ink().tool;
    let mut line = row().key("sources-tools").h(28.0).gap(2.0).center_y();
    for (state, label) in [
        (ToolState::Select, "Select"),
        (ToolState::Highlight, "Highlight"),
        (ToolState::Pen { color: tool.ink().unwrap_or_default() }, "Pen"),
        (ToolState::Eraser, "Eraser"),
    ] {
        let on = std::mem::discriminant(&tool) == std::mem::discriminant(&state);
        line = line.child(toggle::<H>(p, label, on, state));
    }
    if let Some(color) = tool.ink() {
        let mut swatches = row().key("sources-inks").gap(2.0).pl(6.0).center_y();
        for ink in InkColor::ALL {
            swatches = swatches.child(swatch::<H>(p, ink, ink == color));
        }
        line = line.child(swatches);
    }
    line
}

/// One tool: a 25 pt face, the row's own fill while it is the tool, the pointer's otherwise.
fn toggle<H: AnnotateHost + 'static>(p: &Pal, label: &'static str, on: bool, tool: ToolState) -> El {
    el().key(format!("sources-tool-{}", label.to_lowercase()))
        .h(25.0)
        .px(8.0)
        .radius(5.0)
        .center_y()
        .fill(if on { p.row_active } else { Color::TRANSPARENT })
        .hover(p.hover)
        .press(p.pressed)
        .hover_motion(INSTANT, INSTANT)
        .role("button")
        .label(label)
        .help(label.to_owned())
        .on_press_tx(move |s: &mut H, tx: &mut Tx| {
            tx.instant();
            s.set_tool(tool);
        })
        .child(text(label).font(UI_SMALL).color(if on { p.text } else { p.faint }))
}

/// One ink: a 12 pt dot in the ink itself, on a 20 pt face ringed while it is the pen's.
fn swatch<H: AnnotateHost + 'static>(p: &Pal, ink: InkColor, on: bool) -> El {
    let color = ink_color(p, ink);
    el().key(format!("sources-ink-{}", ink.as_str()))
        .size(20.0, 20.0)
        .center()
        .radius(4.0)
        .fill(if on { p.row_active } else { Color::TRANSPARENT })
        .hover(p.hover)
        .press(p.pressed)
        .hover_motion(INSTANT, INSTANT)
        .role("button")
        .label(ink.as_str())
        .help(ink.as_str().to_owned())
        .on_press_tx(move |s: &mut H, tx: &mut Tx| {
            tx.instant();
            s.set_tool(ToolState::Pen { color: ink });
        })
        .child(
            el().key("sources-ink-dot")
                .size(12.0, 12.0)
                .radius(6.0)
                .fill(color)
                // Graphite is the page's own ink, so it is near-black: on the dark theme's face it
                // would be a hole. A hairline ring in the border ink keeps every dot a dot.
                .box_shadow(rune::Shadow { spread: 1.0, color: p.border, inset: true, ..rune::Shadow::default() }),
        )
}

/// A named ink as a palette colour: the page's own ink for graphite, and the theme's syntax colours
/// for red and green — hue appears only where the learner put it (DESIGN.md §2).
pub fn ink_color(p: &Pal, ink: InkColor) -> Color {
    // Ink lies on the page, and the page is paper in either theme: the light palette's inks, so a
    // stroke drawn in the dark theme is not white on white.
    let _ = p;
    let p = opencode_ui::palette::pal(false);
    match ink {
        InkColor::Graphite => p.text,
        InkColor::Accent => p.accent,
        InkColor::Red => p.diff_del,
        InkColor::Green => p.diff_add,
    }
}
