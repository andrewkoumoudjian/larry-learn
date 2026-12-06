//! The plan as a dependency graph: layered in pure Rust ([`crate::dag`]), edges as cubic curves,
//! nodes coloured by whether they are done, the one in hand, or still to come.
//!
//! A side panel is tall and narrow, so layers stack vertically and the graph is fitted to the
//! pane's width; a pane wider than it is tall flows left to right instead. When even the fitted
//! graph would be unreadable, the plan is listed in dependency order instead of drawn.

use opencode_ui::palette::Pal;
use opencode_ui::style::UI_SMALL;
use rune::tok::motion;
use rune::{Color, El, LineCap, Path, ScrollSpec, Shape, TextStyle, col, el, row, text};

use larry_library::NodeState;

use crate::dag::{self, DagLayout, DagNode, DagSpec, Orientation};
use crate::host::LessonHost;
use crate::view::{PAD, TINY};

/// Below this pane width the graph lists instead.
const COMPACT_W: f32 = 276.0;
/// The label's size, by how far the graph had to shrink.
const LABEL: TextStyle = TextStyle::new(11.0, 440.0).lh(14.0).tracking(-0.02);
const LABEL_SMALL: TextStyle = TextStyle::new(10.0, 440.0).lh(12.5).tracking(-0.01);
const NOW: TextStyle = TextStyle::new(9.5, 530.0).lh(11.0).tracking(0.05);

/// The plan tab's body.
pub fn view<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let Some(ready) = host.lesson().ready_state() else {
        return col();
    };
    let Some(plan) = ready.data.plan() else {
        return empty(p);
    };
    let width = host.panel_width();
    let orientation = Orientation::for_pane(width, 760.0);
    let layout = dag::layout(plan, orientation, DagSpec::default());
    let avail = ((width - 2.0 * PAD).max(120.0), 900.0);
    let compact = width < COMPACT_W || !layout.readable(avail);
    let done = plan
        .nodes
        .iter()
        .filter(|node| node.state == NodeState::Done)
        .count();
    let mut body = col()
        .key("lesson-plan")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAD)
        .pt(8.0)
        .pb(14.0)
        .gap(7.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(10.0)
        .child(caption_row(p, plan.nodes.len(), done));
    body = if compact {
        body.child(compact_list(p, plan))
    } else {
        body.child(graph(p, &layout, avail))
    };
    body
}

fn caption_row(p: &Pal, steps: usize, done: usize) -> El {
    row()
        .key("lesson-plan-caption")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(format!("{steps} steps · {done} done"))
                .font(TINY)
                .color(p.muted),
        )
        .child(el().grow(1.0))
}

/// The graph, fitted to `avail` and centred in the pane.
fn graph(p: &Pal, layout: &DagLayout, avail: (f32, f32)) -> El {
    let scale = layout.fit(avail);
    let (w, h) = layout.size;
    let mut stage = el()
        .key("lesson-dag")
        .w(w * scale)
        .h(h * scale)
        .shrink_by(0.0)
        .child(
            rune::canvas(edges(layout, p, scale))
                .key("lesson-dag-edges")
                .absolute(0.0, 0.0)
                .size(w * scale, h * scale),
        );
    for node in &layout.nodes {
        stage = stage.child(
            node_box(p, layout, node, scale)
                .absolute(node.x * scale, node.y * scale)
                .size(node.w * scale, node.h * scale),
        );
    }
    col()
        .key("lesson-dag-stage")
        .w_full()
        .items_center()
        .child(stage)
}

/// Every dependency as one cubic curve plus its arrow head, in scaled points.
fn edges(layout: &DagLayout, p: &Pal, scale: f32) -> Shape {
    let at = |point: [f32; 2]| [point[0] * scale, point[1] * scale];
    let mut shape = Shape::new();
    for edge in &layout.edges {
        let source = layout
            .nodes
            .get(edge.from)
            .map_or(NodeState::Todo, |node| node.state);
        let ink = match source {
            NodeState::Done => p.success.alpha(0.42),
            _ => p.border,
        };
        let path =
            Path::new()
                .move_to(at(edge.start))
                .cubic_to(at(edge.c1), at(edge.c2), at(edge.end));
        shape = shape.stroke_path(&path, 1.2, LineCap::Round, ink);
        let end = at(edge.end);
        let toward = at(edge.c2);
        let (dx, dy) = (end[0] - toward[0], end[1] - toward[1]);
        let len = (dx * dx + dy * dy).sqrt().max(0.01);
        let (ux, uy) = (dx / len, dy / len);
        let (px, py) = (-uy, ux);
        shape = shape.fill(
            vec![
                end,
                [end[0] - ux * 5.5 + px * 2.8, end[1] - uy * 5.5 + py * 2.8],
                [end[0] - ux * 5.5 - px * 2.8, end[1] - uy * 5.5 - py * 2.8],
            ],
            ink,
        );
    }
    shape
}

fn node_box(p: &Pal, layout: &DagLayout, node: &DagNode, scale: f32) -> El {
    let current = node.state == NodeState::Current;
    let (fill, border, ink) = match node.state {
        NodeState::Done => (p.layer2, Color::TRANSPARENT, p.muted),
        NodeState::Current => (p.layer1, p.accent, p.text),
        NodeState::Todo => (Color::TRANSPARENT, p.border, p.muted),
    };
    let font = if scale >= 0.86 { LABEL } else { LABEL_SMALL };
    let pad = if scale >= 0.86 { 8.0 } else { 6.0 };
    let mut box_el = row()
        .key(format!("lesson-dag-{}", node.id))
        .role("listitem")
        .label(format!("{} ({})", node.label, node.state.as_str()))
        .padding(pad)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .fill(fill)
        .border(1.0, border)
        .clip_soft(0.0)
        .motion(motion::SETTLE)
        .child(
            col()
                .key("mark")
                .shrink_by(0.0)
                .child(crate::view::skillmap::state_dot(p, node.state)),
        )
        .child(
            col()
                .key("words")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.0)
                .children(
                    current.then(|| text("now".to_owned()).key("now").font(NOW).color(p.accent)),
                )
                .child(
                    text(node.label.clone())
                        .key("label")
                        .font(font)
                        .color(ink)
                        .wrap()
                        .max_lines(2)
                        .w_full(),
                ),
        );
    if current {
        box_el = box_el.box_shadow(rune::Shadow {
            blur: 10.0,
            spread: 0.0,
            color: p.accent.alpha(0.18),
            ..rune::Shadow::default()
        });
    }
    let _ = layout;
    box_el
}

/// The narrow fallback: the plan in dependency order, one row per step, no edges.
fn compact_list(p: &Pal, plan: &larry_library::Plan) -> El {
    let mut list = col().key("lesson-plan-list").w_full().gap(1.0);
    for node in dag::ordered(plan) {
        let current = node.state == NodeState::Current;
        let ink = match node.state {
            NodeState::Done => p.faint,
            NodeState::Current => p.text,
            NodeState::Todo => p.muted,
        };
        list = list.child(
            row()
                .key(format!("lesson-plan-row-{}", node.id))
                .w_full()
                .h(28.0)
                .px(6.0)
                .gap(7.0)
                .center_y()
                .radius(6.0)
                .hover(p.hover)
                .child(crate::view::skillmap::state_dot(p, node.state))
                .child(
                    text(node.label.clone())
                        .font(UI_SMALL)
                        .color(ink)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(match node.state {
                        NodeState::Done => "done",
                        NodeState::Current => "now",
                        NodeState::Todo => "todo",
                    })
                    .font(TINY)
                    .color(if current { p.accent } else { p.faint }),
                ),
        );
    }
    list
}

fn empty(p: &Pal) -> El {
    col()
        .key("lesson-plan-empty")
        .w_full()
        .px(PAD + 6.0)
        .pt(22.0)
        .gap(6.0)
        .child(text("No plan yet").font(UI_SMALL).color(p.text))
        .child(
            text("The plan is written once the diagnostic places every subskill.")
                .font(TINY)
                .color(p.muted)
                .wrap()
                .w_full(),
        )
}
