//! The plan's dependency graph, laid out in pure Rust: longest-path layers, barycentre ordering
//! inside each layer, and the cubic curves between them.
//!
//! No layout engine and no new dependency: `plan.json` is small (a handful to a few dozen
//! nodes), so the straight-line algorithm is clearer than a general one and its output is stable
//! between frames, which is what a panel that redraws live needs.

use larry_library::{NodeState, Plan, PlanNode};

/// Which way the layers grow. A tall, narrow side panel reads top-to-bottom; a short, wide pane
/// reads left-to-right, like the mermaid `graph LR` in the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    /// Layers as rows, edges flowing down.
    Vertical,
    /// Layers as columns, edges flowing right.
    Horizontal,
}

impl Orientation {
    /// Vertical unless the pane is clearly wider than it is tall.
    pub fn for_pane(width: f32, height: f32) -> Self {
        if width > height * 1.35 && width > MIN_WIDE {
            Self::Horizontal
        } else {
            Self::Vertical
        }
    }
}

/// Below this width a wide pane still stacks its layers.
const MIN_WIDE: f32 = 520.0;

/// A node box and the gaps around it, in graph points before any fit scaling.
#[derive(Clone, Copy, Debug)]
pub struct DagSpec {
    pub node_w: f32,
    pub node_h: f32,
    /// Between layers: the room an edge runs through.
    pub gap_major: f32,
    /// Between nodes of one layer.
    pub gap_minor: f32,
    /// Around the whole graph.
    pub pad: f32,
}

impl Default for DagSpec {
    fn default() -> Self {
        Self {
            node_w: 148.0,
            node_h: 58.0,
            gap_major: 34.0,
            gap_minor: 22.0,
            pad: 10.0,
        }
    }
}

/// One node, placed.
#[derive(Clone, Debug, PartialEq)]
pub struct DagNode {
    /// Index into the plan's nodes.
    pub index: usize,
    pub id: String,
    pub label: String,
    pub state: NodeState,
    /// Which layer it sits in, 0 first.
    pub layer: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// One dependency, as a cubic from the dependency to what needs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DagEdge {
    /// Index into [`DagLayout::nodes`].
    pub from: usize,
    /// Index into [`DagLayout::nodes`].
    pub to: usize,
    pub start: [f32; 2],
    pub c1: [f32; 2],
    pub c2: [f32; 2],
    pub end: [f32; 2],
}

/// A laid-out graph: boxes, curves, and the space they need.
#[derive(Clone, Debug, PartialEq)]
pub struct DagLayout {
    pub nodes: Vec<DagNode>,
    pub edges: Vec<DagEdge>,
    /// The bounds the graph needs, in graph points.
    pub size: (f32, f32),
    pub orientation: Orientation,
    /// The most nodes any one layer holds.
    pub widest_layer: usize,
}

impl DagLayout {
    /// The most the graph can be scaled down to and still read: past this the panel lists the
    /// plan instead of drawing it.
    pub const MIN_SCALE: f32 = 0.62;

    /// The scale that fits the graph inside `avail`, never above 1 (boxes keep their size when
    /// there is room) and never below [`Self::MIN_SCALE`].
    pub fn fit(&self, avail: (f32, f32)) -> f32 {
        let (w, h) = self.size;
        if w <= 0.0 || h <= 0.0 {
            return 1.0;
        }
        (avail.0 / w).min(avail.1 / h).clamp(Self::MIN_SCALE, 1.0)
    }

    /// Whether the graph reads at `scale`, or the panel should list the plan instead.
    pub fn readable(&self, avail: (f32, f32)) -> bool {
        let (w, h) = self.size;
        w > 0.0 && h > 0.0 && avail.0 / w >= Self::MIN_SCALE && avail.1 / h >= Self::MIN_SCALE
    }
}

/// Lay `plan` out for `orientation`.
pub fn layout(plan: &Plan, orientation: Orientation, spec: DagSpec) -> DagLayout {
    let depths = depths(plan);
    let mut layers: Vec<Vec<usize>> =
        vec![Vec::new(); depths.iter().copied().max().map_or(0, |d| d + 1)];
    for (index, depth) in depths.iter().enumerate() {
        if let Some(layer) = layers.get_mut(*depth) {
            layer.push(index);
        }
    }
    order_layers(plan, &mut layers);
    let widest = layers.iter().map(Vec::len).max().unwrap_or(0);
    let size = match orientation {
        Orientation::Vertical => (
            span(widest, spec.node_w, spec.gap_minor) + 2.0 * spec.pad,
            span(layers.len(), spec.node_h, spec.gap_major) + 2.0 * spec.pad,
        ),
        Orientation::Horizontal => (
            span(layers.len(), spec.node_w, spec.gap_major) + 2.0 * spec.pad,
            span(widest, spec.node_h, spec.gap_minor) + 2.0 * spec.pad,
        ),
    };

    // `nodes` stays in plan order so edges can address it by the plan's own indices.
    let mut nodes: Vec<DagNode> = plan
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| DagNode {
            index,
            id: node.id.clone(),
            label: node.label.clone(),
            state: node.state,
            layer: depths.get(index).copied().unwrap_or(0),
            x: spec.pad,
            y: spec.pad,
            w: spec.node_w,
            h: spec.node_h,
        })
        .collect();

    for (layer, members) in layers.iter().enumerate() {
        let width = span(members.len(), spec.node_w, spec.gap_minor);
        let height = span(members.len(), spec.node_h, spec.gap_minor);
        for (position, index) in members.iter().enumerate() {
            let Some(node) = nodes.get_mut(*index) else {
                continue;
            };
            match orientation {
                Orientation::Vertical => {
                    node.x = spec.pad
                        + (size.0 - 2.0 * spec.pad - width) / 2.0
                        + position as f32 * (spec.node_w + spec.gap_minor);
                    node.y = spec.pad + layer as f32 * (spec.node_h + spec.gap_major);
                }
                Orientation::Horizontal => {
                    node.x = spec.pad + layer as f32 * (spec.node_w + spec.gap_major);
                    node.y = spec.pad
                        + (size.1 - 2.0 * spec.pad - height) / 2.0
                        + position as f32 * (spec.node_h + spec.gap_minor);
                }
            }
        }
    }

    let mut edges = Vec::new();
    for node in plan.nodes.iter() {
        for dep in &node.deps {
            let (Some(from_index), Some(to_index)) = (
                plan.nodes.iter().position(|other| &other.id == dep),
                plan.nodes.iter().position(|other| other.id == node.id),
            ) else {
                continue;
            };
            let (Some(from), Some(to)) = (nodes.get(from_index), nodes.get(to_index)) else {
                continue;
            };
            let reach = spec.gap_major * 0.5;
            edges.push(match orientation {
                Orientation::Vertical => {
                    let start = [from.x + from.w / 2.0, from.y + from.h];
                    let end = [to.x + to.w / 2.0, to.y];
                    DagEdge {
                        from: from_index,
                        to: to_index,
                        start,
                        c1: [start[0], start[1] + reach],
                        c2: [end[0], end[1] - reach],
                        end,
                    }
                }
                Orientation::Horizontal => {
                    let start = [from.x + from.w, from.y + from.h / 2.0];
                    let end = [to.x, to.y + to.h / 2.0];
                    DagEdge {
                        from: from_index,
                        to: to_index,
                        start,
                        c1: [start[0] + reach, start[1]],
                        c2: [end[0] - reach, end[1]],
                        end,
                    }
                }
            });
        }
    }

    DagLayout {
        nodes,
        edges,
        size,
        orientation,
        widest_layer: widest,
    }
}

/// The plan's nodes in dependency order (dependencies first), for the compact list and for the
/// DAG's own sanity. A cycle in the file falls back to authoring order; [`Plan::validate`] is the
/// caller's job.
pub fn ordered(plan: &Plan) -> Vec<&PlanNode> {
    match plan.topological_order() {
        Ok(order) => order
            .iter()
            .filter_map(|id| plan.node(id))
            .collect::<Vec<&PlanNode>>(),
        Err(_) => plan.nodes.iter().collect(),
    }
}

/// `n` items of `item` separated by `gap`, empty when there are none.
fn span(n: usize, item: f32, gap: f32) -> f32 {
    if n == 0 {
        return 0.0;
    }
    n as f32 * item + (n as f32 - 1.0) * gap
}

/// Longest-path layer of every node: 0 for a node with no dependencies, else one past the
/// furthest dependency.
///
/// Relaxation rather than recursion, capped at the node count, so a hand-edited file with a cycle
/// lays out instead of hanging the panel.
fn depths(plan: &Plan) -> Vec<usize> {
    let mut depths = vec![0usize; plan.nodes.len()];
    for _ in 0..plan.nodes.len() {
        let mut settled = true;
        for (index, node) in plan.nodes.iter().enumerate() {
            for dep in &node.deps {
                let Some(dep_index) = plan.nodes.iter().position(|other| &other.id == dep) else {
                    continue;
                };
                let Some(dep_depth) = depths.get(dep_index).copied() else {
                    continue;
                };
                let want = dep_depth + 1;
                if depths.get(index).is_some_and(|depth| *depth < want) {
                    depths[index] = want;
                    settled = false;
                }
            }
        }
        if settled {
            break;
        }
    }
    depths
}

/// Reorder each layer by the barycentre of its dependencies in the layer above (two sweeps down),
/// so dependencies sit close to what needs them. Ties keep the authoring order.
fn order_layers(plan: &Plan, layers: &mut [Vec<usize>]) {
    for _ in 0..2 {
        for layer in 1..layers.len() {
            let previous: Vec<usize> = layers[layer - 1].clone();
            let mut keyed: Vec<(f32, usize)> = layers[layer]
                .iter()
                .enumerate()
                .map(|(position, index)| {
                    let anchor = plan
                        .nodes
                        .get(*index)
                        .map(|node| {
                            let slots: Vec<f32> = node
                                .deps
                                .iter()
                                .filter_map(|dep| {
                                    let dep_index =
                                        plan.nodes.iter().position(|other| &other.id == dep)?;
                                    let slot = previous.iter().position(|i| *i == dep_index)?;
                                    Some(slot as f32)
                                })
                                .collect();
                            if slots.is_empty() {
                                position as f32
                            } else {
                                slots.iter().sum::<f32>() / slots.len() as f32
                            }
                        })
                        .unwrap_or(position as f32);
                    (anchor, *index)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
            if let Some(slot) = layers.get_mut(layer) {
                *slot = keyed.into_iter().map(|(_, index)| index).collect();
            }
        }
    }
}
