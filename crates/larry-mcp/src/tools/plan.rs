//! The plan: a dependency DAG from where the learner is to the goal, and advancing it.
//! `larry-library` validates the DAG (cycles are reported with their path), so a broken plan is
//! refused before it reaches disk.

use larry_library::{NodeState, Plan, PlanNode};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};

pub const SET: Tool = Tool {
    name: "learn_plan_set",
    title: "Set the plan",
    description: "Write the learning plan as a dependency DAG: each node has an id, a label, the \
                  subskill it trains, and the ids it depends on. Refused on a cycle or an unknown \
                  dependency, naming the path. Set the states (todo | current | done) or leave them \
                  out and the first ready node becomes current. The learner can see and override this \
                  plan, so keep labels in their words.",
    schema: schema_set,
    run: run_set,
    read_only: false,
};

pub const ADVANCE: Tool = Tool {
    name: "learn_plan_advance",
    title: "Advance the plan",
    description: "Mark a plan node done and move the focus to the next ready node, after the learner \
                  actually reached its outcome. Defaults to the current node. Reports the new current \
                  node and whether the whole plan is complete — then it is time for the final mixed \
                  assessment, not another lesson.",
    schema: schema_advance,
    run: run_advance,
    read_only: false,
};

fn schema_set() -> Value {
    super::schema_of::<SetArgs>()
}

fn schema_advance() -> Value {
    super::schema_of::<AdvanceArgs>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NodeArg {
    /// Stable id inside the plan, unique.
    id: String,
    /// The learner-facing label.
    label: String,
    /// The skill-map subskill this node trains, when it maps to one.
    #[serde(default)]
    subskill: Option<String>,
    /// Ids of nodes that must be done first.
    #[serde(default)]
    deps: Vec<String>,
    /// todo | current | done; defaults to todo.
    #[serde(default)]
    state: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetArgs {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The plan's nodes, in authoring order.
    nodes: Vec<NodeArg>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AdvanceArgs {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The node to mark done (or focus when `focus_only` is true); defaults to the current node.
    #[serde(default)]
    node: Option<String>,
    /// Move focus to `node` without marking any node done (for learner "focus here" requests).
    #[serde(default)]
    focus_only: bool,
}

impl Arguments for SetArgs {
    const TOOL: &'static str = "learn_plan_set";
}
impl Arguments for AdvanceArgs {
    const TOOL: &'static str = "learn_plan_advance";
}

fn run_set(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = SetArgs::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    let map = objective.skill_map().map_err(|e| Error::tool("learn_plan_set", e))?;
    if args.nodes.is_empty() {
        return Err(Error::new("learn_plan_set: `nodes` must not be empty"));
    }
    let mut nodes = Vec::with_capacity(args.nodes.len());
    for arg in &args.nodes {
        let id = arg.id.trim();
        if id.is_empty() {
            return Err(Error::new("learn_plan_set: every node needs a non-empty `id`"));
        }
        if let Some(subskill) = &arg.subskill {
            if map.subskills.is_empty() {
                return Err(Error::new(
                    "learn_plan_set: the objective has no skill map yet — call learn_skillmap_init first, then map nodes to its subskills",
                ));
            }
            if map.subskill(subskill).is_none() {
                return Err(Error::new(format!(
                    "learn_plan_set: node `{id}` trains subskill `{subskill}`, which is not in the skill map ({}). Use one of those ids, or omit `subskill`",
                    map.subskills.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")
                )));
            }
        }
        let mut node = PlanNode::new(id, arg.label.trim());
        node.deps = arg.deps.clone();
        node.subskill = arg.subskill.clone();
        node.state = match arg.state.as_deref() {
            None => NodeState::Todo,
            Some(state) => match state.trim().to_ascii_lowercase().as_str() {
                "todo" => NodeState::Todo,
                "current" => NodeState::Current,
                "done" => NodeState::Done,
                other => {
                    return Err(Error::new(format!(
                        "learn_plan_set: node `{id}` has state `{other}`; use todo, current or done"
                    )));
                }
            },
        };
        nodes.push(node);
    }
    let current_count = nodes.iter().filter(|node| node.state == NodeState::Current).count();
    if current_count > 1 {
        return Err(Error::new(
            "learn_plan_set: more than one node is `current`; a plan has exactly one focus",
        ));
    }
    let mut plan = Plan::new(nodes);
    plan.validate().map_err(|e| Error::tool("learn_plan_set", e))?;
    if current_count == 0
        && !plan.is_complete()
        && let Some(next) = plan.current().map(|node| node.id.clone())
    {
        plan.set_current(&next).map_err(|e| Error::tool("learn_plan_set", e))?;
    }
    objective.save_plan(&plan).map_err(|e| Error::tool("learn_plan_set", e))?;
    Ok(Reply::json(json!({
        "nodes": plan.nodes.len(),
        "current": plan.current().map(|node| node.id.clone()),
        "complete": plan.is_complete(),
        "mermaid": plan.render_mermaid(),
    })))
}

fn run_advance(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = AdvanceArgs::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    let mut plan = objective.plan().map_err(|e| Error::tool("learn_plan_advance", e))?;
    if plan.nodes.is_empty() {
        return Err(Error::new(
            "learn_plan_advance: this objective has no plan yet — call learn_plan_set first",
        ));
    }
    let node_id = match args.node.clone() {
        Some(node) => node,
        None => plan
            .current()
            .map(|node| node.id.clone())
            .ok_or_else(|| Error::new("learn_plan_advance: no node is current and none is ready; check the plan with learn_context"))?,
    };
    if plan.node(&node_id).is_none() {
        return Err(Error::new(format!(
            "learn_plan_advance: no node `{node_id}` in this plan ({}); pass one of those ids",
            plan.nodes.iter().map(|node| node.id.as_str()).collect::<Vec<_>>().join(", ")
        )));
    }
    if args.focus_only {
        plan.set_current(&node_id).map_err(|e| Error::tool("learn_plan_advance", e))?;
        objective.save_plan(&plan).map_err(|e| Error::tool("learn_plan_advance", e))?;
        let remaining = plan.nodes.iter().filter(|node| node.state != NodeState::Done).count();
        return Ok(Reply::json(json!({
            "focused": node_id,
            "current": plan.current().map(|node| node.id.clone()),
            "remaining": remaining,
            "complete": plan.is_complete(),
            "mermaid": plan.render_mermaid(),
            "next": "teach the focused node; ask before you explain",
        })));
    }
    plan.advance(&node_id).map_err(|e| Error::tool("learn_plan_advance", e))?;
    objective.save_plan(&plan).map_err(|e| Error::tool("learn_plan_advance", e))?;
    let current = plan.current().map(|node| node.id.clone());
    let remaining = plan.nodes.iter().filter(|node| node.state != NodeState::Done).count();
    Ok(Reply::json(json!({
        "done": node_id,
        "current": current,
        "remaining": remaining,
        "complete": plan.is_complete(),
        "mermaid": plan.render_mermaid(),
        "next": if plan.is_complete() {
            "the plan is complete: run the final mixed assessment (one question per subskill and one integrative problem) before anything else"
        } else {
            "teach the current node; ask before you explain"
        },
    })))
}
