//! `larry.plan.get()` and `larry.plan.edit()`: reads of the learning plan, and validated DAG edits.
//!
//! The edits are data, not verdicts: adding a node, moving an edge, reordering. Everything is checked
//! before anything is written — unknown node ids and unknown subskill ids are refused with the ids
//! that exist, and a cycle is refused with the loop named and the `remove_edge` op that would break it
//! — and the plan goes through `Objective::save_plan`, which validates a second time. Whether a node
//! is `done` is *not* an edit here: that is `learn_plan_advance`, a decision about the learner's work.

use larry_library::{Plan, PlanNode, SkillMap, paths};
use psychoscript::HostValue;
use serde_json::{Value, json};

use crate::api::known_subskill;
use crate::host::LarryHost;
use crate::refusal::{Args, Refused, field_str, field_strings};

/// The ops `plan.edit` understands, for a refusal's suggestions.
const OPS: [&str; 5] = ["add_node", "remove_node", "add_edge", "remove_edge", "reorder"];

/// The plan, with the dependency order and the mermaid the learner can be shown.
pub fn get(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let objective = host.objective(objective_arg("plan.get", args)?.as_deref())?;
    let plan = objective.plan()?;
    Ok(plan_json(objective.slug(), &plan, &[]))
}

/// The objective selector at argument 0, in the shapes a script may pass it: absent or `null` (the
/// subject's active objective), a bare slug string, or an options object `{ objective }`.
///
/// `larry.d.ts` promises `get(objective?: string)`, so a string is the documented form; the object
/// form is still read because the other option reads take `{ objective }` and a model that carries
/// that habit over should get its objective, not a type error about the shape. An empty or
/// whitespace-only string is the same request as no argument.
pub fn objective_arg(origin: &str, args: &[HostValue]) -> Result<Option<String>, Refused> {
    match args.first() {
        None | Some(HostValue::Null) => Ok(None),
        Some(argument) => match argument.as_str().map(str::trim) {
            Some(slug) if !slug.is_empty() => Ok(Some(slug.to_owned())),
            Some(_) => Ok(None),
            None => Ok(Args::object(origin, args)?.get_str("objective")),
        },
    }
}

/// Applies the ops in order, validates, writes, and returns the new plan.
///
/// The ops are the first argument as the `.d.ts` says, and an options object
/// (`{ ops, objective }`) is accepted too, because a model that reads the two-argument signature
/// backwards should get its edit attempted, not a type error about the shape.
pub fn edit(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let (ops, objective_slug) = match args.first() {
        Some(HostValue::Array(_)) => (
            Args::arg_array("plan.edit", args, 0, "ops")?,
            args.get(1).and_then(HostValue::as_str).map(str::to_owned),
        ),
        _ => {
            let options = Args::object("plan.edit", args)?;
            (
                options.get_objects("ops")?,
                options.get_str("objective"),
            )
        }
    };
    if ops.is_empty() {
        return Err(Refused::rule("plan.edit", "`ops` needs at least one edit").hints(
            OPS.iter().map(|op| format!("op: {op:?}")),
        ));
    }
    let objective = host.objective(objective_slug.as_deref())?;
    let map = objective.skill_map()?;
    let mut plan = objective.plan()?;
    let mut notes: Vec<String> = Vec::new();
    for (index, op) in ops.iter().enumerate() {
        let origin = format!("plan.edit[op {}]", index + 1);
        apply(&mut plan, op, &map, &origin, &mut notes)?;
    }
    if let Some(refusal) = tangled(&plan) {
        return Err(refusal);
    }
    objective.save_plan(&plan)?;
    Ok(plan_json(objective.slug(), &plan, &notes))
}

/// One op. Each returns a refusal naming the op's index, so a batch is debuggable from the message.
fn apply(
    plan: &mut Plan,
    op: &Value,
    map: &SkillMap,
    origin: &str,
    notes: &mut Vec<String>,
) -> Result<(), Refused> {
    let kind = match field_str(op, "op") {
        Some(kind) => kind,
        None => {
            return Err(Refused::rule(origin, "`op` is required").hints(
                OPS.iter().map(|op| format!("op: {op:?}")),
            ));
        }
    };
    match kind.as_str() {
        "add_node" => {
            let label = field_str(op, "label");
            let id = field_str(op, "id")
                .or_else(|| label.as_deref().map(paths::slugify))
                .map(|raw| paths::safe_id(&raw))
                .filter(|id| !id.is_empty())
                .ok_or_else(|| {
                    Refused::rule(origin, "`add_node` needs a `label`, or an `id` to name the node")
                })?;
            if plan.node(&id).is_some() {
                return Err(Refused::rule(
                    origin,
                    format!("the plan already has a node {id:?}"),
                )
                .hints(node_hints(plan))
                .hint("remove_node it first, or pick another id"));
            }
            if let Some(subskill) = field_str(op, "subskill") {
                known_subskill(map, &subskill, origin)?;
            }
            let mut node = PlanNode::new(&id, label.unwrap_or_else(|| id.clone()));
            for dep in field_strings(op, "deps") {
                if plan.node(&dep).is_none() {
                    return Err(Refused::rule(
                        origin,
                        format!("node {id:?} would depend on {dep:?}, which is not in the plan yet"),
                    )
                    .hints(node_hints(plan))
                    .hint("add the node first, or wire the dependency with add_edge once both exist"));
                }
                node.deps.push(dep);
            }
            node.subskill = field_str(op, "subskill");
            match field_index(op, "position") {
                Some(position) if position < plan.nodes.len() => plan.nodes.insert(position, node),
                _ => plan.nodes.push(node),
            }
            Ok(())
        }
        "remove_node" => {
            let id = field_str(op, "id")
                .ok_or_else(|| Refused::rule(origin, "`remove_node` needs an `id`"))?;
            check_node(plan, &id, origin)?;
            plan.nodes.retain(|node| node.id != id);
            let mut dropped = 0;
            for node in &mut plan.nodes {
                let before = node.deps.len();
                node.deps.retain(|dep| dep != &id);
                dropped += before - node.deps.len();
            }
            if dropped > 0 {
                notes.push(format!(
                    "removing {id:?} dropped {dropped} dependency edge(s) that pointed at it"
                ));
            }
            Ok(())
        }
        "add_edge" => {
            let (from, to) = edge(op, origin)?;
            check_node(plan, &from, origin)?;
            check_node(plan, &to, origin)?;
            if from == to {
                return Err(Refused::rule(
                    origin,
                    format!("node {to:?} cannot depend on itself"),
                ));
            }
            let Some(node) = plan.nodes.iter_mut().find(|node| node.id == to) else {
                return Err(Refused::rule(origin, format!("no node {to:?} in the plan")));
            };
            if node.deps.contains(&from) {
                notes.push(format!("{to:?} already depends on {from:?}"));
                return Ok(());
            }
            node.deps.push(from);
            Ok(())
        }
        "remove_edge" => {
            let (from, to) = edge(op, origin)?;
            check_node(plan, &from, origin)?;
            check_node(plan, &to, origin)?;
            let Some(node) = plan.nodes.iter_mut().find(|node| node.id == to) else {
                return Err(Refused::rule(origin, format!("no node {to:?} in the plan")));
            };
            let before = node.deps.len();
            node.deps.retain(|dep| dep != &from);
            if before == node.deps.len() {
                notes.push(format!("{to:?} did not depend on {from:?}"));
            }
            Ok(())
        }
        "reorder" => {
            let id = field_str(op, "id")
                .ok_or_else(|| Refused::rule(origin, "`reorder` needs an `id`"))?;
            check_node(plan, &id, origin)?;
            let position = field_index(op, "position")
                .ok_or_else(|| Refused::rule(origin, "`reorder` needs a `position`"))?;
            let Some(index) = plan.nodes.iter().position(|node| node.id == id) else {
                return Err(Refused::rule(origin, format!("no node {id:?} in the plan")));
            };
            let node = plan.nodes.remove(index);
            let target = position.min(plan.nodes.len());
            plan.nodes.insert(target, node);
            Ok(())
        }
        other => Err(Refused::rule(origin, format!("unknown op {other:?}")).hints(
            OPS.iter().map(|op| format!("op: {op:?}")),
        )),
    }
}

/// The plan as `larry.d.ts` promises it.
fn plan_json(objective: &str, plan: &Plan, notes: &[String]) -> Value {
    let nodes: Vec<Value> = plan
        .nodes
        .iter()
        .map(|node| {
            json!({
                "id": node.id,
                "label": node.label,
                "subskill": node.subskill,
                "deps": node.deps,
                "state": node.state.as_str(),
            })
        })
        .collect();
    json!({
        "objective": objective,
        "nodes": nodes,
        "current": plan.current().map(|node| node.id.clone()),
        "order": plan.topological_order().unwrap_or_default(),
        "mermaid": plan.render_mermaid(),
        "notes": notes,
    })
}

/// Refuses a cycle — with the loop named and the ops that would break it — or any other invalid DAG.
fn tangled(plan: &Plan) -> Option<Refused> {
    let error = plan.validate().err()?;
    let message = error.to_string();
    let mut refused = Refused::rule("plan.edit", format!("the edit was refused: {message}"));
    if let Some((_, path)) = message.split_once("cycle: ") {
        let steps: Vec<&str> = path.split(" -> ").map(str::trim).collect();
        for pair in steps.windows(2) {
            if let [node, dep] = pair {
                refused = refused.hint(format!(
                    "break it with remove_edge: {{ from: {dep:?}, to: {node:?} }}"
                ));
            }
        }
    } else {
        refused = refused.hint("a second pass, with the ids the plan actually has, builds the DAG");
    }
    Some(refused)
}

/// The two node ids an edge op names: `from` is the prerequisite, `to` is the dependent.
fn edge(op: &Value, origin: &str) -> Result<(String, String), Refused> {
    match (field_str(op, "from"), field_str(op, "to")) {
        (Some(from), Some(to)) => Ok((from, to)),
        _ => Err(Refused::rule(
            origin,
            "an edge op needs `from` (the prerequisite) and `to` (the node that needs it)",
        )),
    }
}

/// Refuses a node id the plan does not have, listing the ones it does.
fn check_node(plan: &Plan, id: &str, origin: &str) -> Result<(), Refused> {
    if plan.node(id).is_some() {
        return Ok(());
    }
    Err(Refused::rule(origin, format!("no plan node {id:?}")).hints(node_hints(plan)))
}

fn node_hints(plan: &Plan) -> Vec<String> {
    plan.nodes
        .iter()
        .map(|node| format!("node: {:?}", node.id))
        .collect()
}

/// A non-negative integer field, as an index.
fn field_index(value: &Value, key: &str) -> Option<usize> {
    value.get(key).and_then(Value::as_f64).and_then(|number| {
        if number.is_finite() && number >= 0.0 {
            Some(number as usize)
        } else {
            None
        }
    })
}
