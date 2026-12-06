//! The plan, drawn as the agent todo list draws it (`features/timeline-extras/src/todos.rs`,
//! `opencode_ui::plan_list`): a mark and a line per step, in dependency order.
//!
//! The dependency graph survives as one weak second line: a step whose prerequisite is not the
//! row directly above it says `after Lifetime elision`, so reading down the list is still reading
//! the plan in an order that works.

use larry_library::{NodeState, Plan};
use opencode_ui::palette::Pal;
use opencode_ui::plan_list::{self, Step};
use opencode_ui::style::UI_SMALL;
use rune::{El, ScrollSpec, col, row, text};

use crate::host::LessonHost;
use crate::view::ROW_INSET;

/// The plan tab: how much of it is done, then its steps.
pub fn view<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let Some(ready) = host.lesson().ready_state() else {
        return col();
    };
    let Some(plan) = ready.data.plan() else {
        return empty(p);
    };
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
        .px(ROW_INSET)
        .pt(10.0)
        .pb(16.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(10.0)
        .child(caption(p, done, plan.nodes.len()));
    for step in ordered(plan) {
        body = body.child(step_row(p, &step));
    }
    body
}

/// `2 of 8 done`, on the labels' edge: the todo list's own accounting.
fn caption(p: &Pal, done: usize, steps: usize) -> El {
    row()
        .key("lesson-plan-caption")
        .w_full()
        .pl(30.0)
        .pb(6.0)
        .child(
            text(format!("{done} of {steps} done"))
                .font(UI_SMALL)
                .color(p.faint),
        )
}

/// One step: the todo mark, the words, and the prerequisite when it is not the row above.
fn step_row(p: &Pal, step: &PlanStep) -> El {
    let state = match step.node.state {
        NodeState::Done => Step::Done,
        NodeState::Current => Step::Current,
        NodeState::Todo => Step::Todo,
    };
    let words = col()
        .key("words")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            text(step.node.label.clone())
                .key("label")
                .font(plan_list::LABEL)
                .color(plan_list::ink(p, state))
                .truncate()
                .w_full(),
        )
        .children(step.after.clone().map(|after| {
            text(format!("after {after}"))
                .key("after")
                .font(UI_SMALL)
                .color(p.faint)
                .truncate()
                .w_full()
        }));
    // The tree row's corners (`opencode_ui::panel_chrome::tree_row`), so a plan step and a
    // subskill row read as the same kind of row.
    plan_list::row(
        format!("lesson-step-{}", step.node.id),
        plan_list::mark(p, state),
        words,
    )
    .hover(p.hover)
    .radius(6.0)
}

/// A step as the list shows it: `after` names the prerequisite that keeps it off the row above.
struct PlanStep<'a> {
    node: &'a larry_library::PlanNode,
    after: Option<String>,
}

/// The plan's steps in dependency order, each with the prerequisite that earns a second line.
fn ordered(plan: &Plan) -> Vec<PlanStep<'_>> {
    let order = topo(plan);
    let at = |id: &str| order.iter().position(|index| plan.nodes[*index].id == id);
    order
        .iter()
        .enumerate()
        .map(|(row, index)| {
            let node = &plan.nodes[*index];
            // The prerequisite nearest above: if it is the row directly over this one, the list
            // already says it and no second line is needed.
            let nearest = node.deps.iter().filter_map(|dep| at(dep)).max();
            let after = nearest
                .filter(|above| *above + 1 != row)
                .map(|above| plan.nodes[order[above]].label.clone());
            PlanStep { node, after }
        })
        .collect()
}

/// A stable topological order: the plan's own order within each layer, so the list never
/// reshuffles for no reason.
fn topo(plan: &Plan) -> Vec<usize> {
    let n = plan.nodes.len();
    let position = |id: &str| plan.nodes.iter().position(|node| node.id == id);
    let mut placed = vec![false; n];
    let mut order = Vec::with_capacity(n);
    while order.len() < n {
        let mut moved = false;
        for index in 0..n {
            if placed[index] {
                continue;
            }
            let ready = plan.nodes[index]
                .deps
                .iter()
                .all(|dep| position(dep).is_none_or(|dep| placed[dep]));
            if ready {
                placed[index] = true;
                order.push(index);
                moved = true;
            }
        }
        // A cycle (plan.json should never hold one): the rest in the file's own order.
        if !moved {
            order.extend((0..n).filter(|index| !placed[*index]));
            break;
        }
    }
    order
}

fn empty(p: &Pal) -> El {
    col()
        .key("lesson-plan-empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(ROW_INSET + 20.0)
        .items_center()
        .justify_center()
        .child(
            text("The plan is written once placement places every subskill")
                .key("lesson-plan-empty-line")
                .font(UI_SMALL)
                .color(p.muted)
                .align(rune::Align::Center)
                .wrap()
                .max_w(260.0),
        )
}
