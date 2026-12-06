//! `plan.json`: the learning plan as a dependency DAG of nodes.
//!
//! The planner writes nodes; the learner can override them. The DAG is validated on load and before
//! a save, so a cycle is reported with the path that made it instead of hanging a walk.

use serde::{Deserialize, Serialize};

use crate::date;
use crate::error::{Error, Result};

/// A node's state in the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeState {
    /// Not started.
    Todo,
    /// The node to work on now.
    Current,
    /// Finished.
    Done,
}

impl NodeState {
    /// The wire name, as `plan.json` writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Current => "current",
            Self::Done => "done",
        }
    }
}

/// One step of the plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanNode {
    /// Stable id inside the plan.
    pub id: String,
    /// The learner-facing label.
    pub label: String,
    /// The skill-map subskill this node trains, when it maps to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subskill: Option<String>,
    /// Ids that must be done first.
    #[serde(default)]
    pub deps: Vec<String>,
    /// Where the node is.
    #[serde(default = "default_state")]
    pub state: NodeState,
}

fn default_state() -> NodeState {
    NodeState::Todo
}

impl PlanNode {
    /// A `todo` node with no dependencies.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            subskill: None,
            deps: Vec::new(),
            state: NodeState::Todo,
        }
    }

    /// Add a dependency.
    pub fn after(mut self, dep: impl Into<String>) -> Self {
        self.deps.push(dep.into());
        self
    }

    /// Tie the node to a skill-map subskill.
    pub fn for_subskill(mut self, subskill: impl Into<String>) -> Self {
        self.subskill = Some(subskill.into());
        self
    }
}

/// The objective's plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// File format version, always 1 today.
    #[serde(default = "default_version")]
    pub version: u32,
    /// The nodes, in authoring order.
    #[serde(default)]
    pub nodes: Vec<PlanNode>,
    /// Last write, RFC 3339.
    #[serde(default = "date::now_rfc3339")]
    pub updated: String,
}

fn default_version() -> u32 {
    1
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            version: 1,
            nodes: Vec::new(),
            updated: date::now_rfc3339(),
        }
    }
}

impl Plan {
    /// A plan over `nodes`, with the first node marked current.
    pub fn new(nodes: Vec<PlanNode>) -> Self {
        let mut plan = Self {
            nodes,
            ..Self::default()
        };
        plan.normalize_current();
        plan
    }

    /// A node by id.
    pub fn node(&self, id: &str) -> Option<&PlanNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    /// Whether the plan has no nodes.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Whether every node is done.
    pub fn is_complete(&self) -> bool {
        !self.nodes.is_empty() && self.nodes.iter().all(|node| node.state == NodeState::Done)
    }

    /// Check the DAG: unique ids, no unknown dependency, no cycle.
    ///
    /// The cycle error names the loop (`a -> b -> a`), so a broken plan is diagnosable from the
    /// message alone.
    pub fn validate(&self) -> Result<()> {
        for (index, node) in self.nodes.iter().enumerate() {
            if self.nodes[index + 1..]
                .iter()
                .any(|other| other.id == node.id)
            {
                return Err(Error::Invalid(format!(
                    "plan has two nodes with id '{}'",
                    node.id
                )));
            }
        }
        for node in &self.nodes {
            for dep in &node.deps {
                if self.node(dep).is_none() {
                    return Err(Error::Invalid(format!(
                        "node '{}' depends on '{}', which is not in the plan",
                        node.id, dep
                    )));
                }
            }
        }
        self.topological_order().map(|_| ())
    }

    /// The nodes in dependency order (dependencies first). Ties keep authoring order.
    ///
    /// Reports a cycle as `plan has a cycle: a -> b -> a`.
    pub fn topological_order(&self) -> Result<Vec<String>> {
        let mut done: Vec<String> = Vec::with_capacity(self.nodes.len());
        let mut remaining: Vec<&PlanNode> = self.nodes.iter().collect();
        while !remaining.is_empty() {
            let ready = remaining
                .iter()
                .position(|node| node.deps.iter().all(|dep| done.iter().any(|id| id == dep)));
            let Some(index) = ready else {
                let ids: Vec<&str> = remaining.iter().map(|node| node.id.as_str()).collect();
                return Err(Error::Invalid(format!(
                    "plan has a cycle: {}",
                    cycle_path(&self.nodes, &ids)
                )));
            };
            done.push(remaining.remove(index).id.clone());
        }
        Ok(done)
    }

    /// The node to work on now: the one marked `current`, else the first `todo` whose deps are done.
    pub fn current(&self) -> Option<&PlanNode> {
        if let Some(node) = self
            .nodes
            .iter()
            .find(|node| node.state == NodeState::Current)
        {
            return Some(node);
        }
        self.nodes
            .iter()
            .find(|node| node.state == NodeState::Todo && self.deps_done(node))
    }

    /// The next node in dependency order.
    pub fn next_node(&self) -> Option<&PlanNode> {
        let order = self.topological_order().ok()?;
        order
            .iter()
            .filter_map(|id| self.node(id))
            .find(|node| node.state != NodeState::Done)
    }

    /// Mark `node_id` done and move the focus to the next ready node.
    pub fn advance(&mut self, node_id: &str) -> Result<()> {
        let node = self
            .nodes
            .iter_mut()
            .find(|node| node.id == node_id)
            .ok_or_else(|| Error::NotFound(format!("plan node '{node_id}'")))?;
        node.state = NodeState::Done;
        self.normalize_current();
        self.updated = date::now_rfc3339();
        Ok(())
    }

    /// Move `node_id` to `current`, clearing the previous focus.
    pub fn set_current(&mut self, node_id: &str) -> Result<()> {
        if self.node(node_id).is_none() {
            return Err(Error::NotFound(format!("plan node '{node_id}'")));
        }
        for node in &mut self.nodes {
            if node.state == NodeState::Current {
                node.state = NodeState::Todo;
            }
        }
        if let Some(node) = self.nodes.iter_mut().find(|node| node.id == node_id) {
            node.state = NodeState::Current;
        }
        self.updated = date::now_rfc3339();
        Ok(())
    }

    /// The plan as a mermaid graph, for the timeline.
    pub fn render_mermaid(&self) -> String {
        let mut out = String::from("graph LR\n");
        for node in &self.nodes {
            let label = node.label.replace('"', "'");
            out.push_str(&format!("  {}[\"{}\"]\n", mermaid_id(&node.id), label));
        }
        for node in &self.nodes {
            for dep in &node.deps {
                out.push_str(&format!(
                    "  {} --> {}\n",
                    mermaid_id(dep),
                    mermaid_id(&node.id)
                ));
            }
        }
        out
    }

    fn deps_done(&self, node: &PlanNode) -> bool {
        node.deps.iter().all(|dep| {
            self.node(dep)
                .is_some_and(|other| other.state == NodeState::Done)
        })
    }

    /// Exactly one `current`: the first ready `todo` when nothing holds the focus.
    fn normalize_current(&mut self) {
        let has_current = self
            .nodes
            .iter()
            .any(|node| node.state == NodeState::Current);
        if has_current {
            return;
        }
        let candidate = self
            .nodes
            .iter()
            .find(|node| node.state == NodeState::Todo && self.deps_done(node))
            .map(|node| node.id.clone());
        if let Some(id) = candidate
            && let Some(node) = self.nodes.iter_mut().find(|node| node.id == id)
        {
            node.state = NodeState::Current;
        }
    }
}

fn mermaid_id(id: &str) -> String {
    let mut out = String::from("n_");
    for ch in id.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

/// Follow dependencies from `candidates` until an id repeats, for the cycle message.
fn cycle_path(nodes: &[PlanNode], candidates: &[&str]) -> String {
    let first = candidates.first().copied().unwrap_or("?");
    let mut path: Vec<String> = vec![first.to_owned()];
    let mut id = first;
    for _ in 0..nodes.len() + 1 {
        let Some(node) = nodes.iter().find(|node| node.id == id) else {
            break;
        };
        let Some(dep) = node.deps.first() else {
            break;
        };
        path.push(dep.clone());
        if path.iter().filter(|step| step.as_str() == dep).count() > 1 {
            break;
        }
        id = dep;
    }
    path.join(" -> ")
}
