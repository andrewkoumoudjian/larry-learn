//! `learn_context`: everything the tutor must know before it teaches. Call it first in every
//! session: it is the only tool that shows the subject, the active objective, the skill map, what
//! review is due, the learner's profile and notes, and where the plan stands.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool, cap, objective_json, skill_map_json};
use crate::error::{Error, Result};

pub const TOOL: Tool = Tool {
    name: "learn_context",
    title: "Subject context",
    description: "Start here. Summarizes the subject you are teaching (title, curriculum, learner \
                  notes and profile), the active objective, its skill map with levels and due \
                  reviews, and the current plan node. Read the learner profile's preferences and the \
                  curriculum's evidence rules before the first question. Read-only.",
    schema,
    run,
    read_only: true,
};

fn schema() -> serde_json::Value {
    super::schema_of::<Args>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Args {
    /// Objective slug to summarize instead of the session's or the active one.
    #[serde(default)]
    objective: Option<String>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_context";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    let subject = ctx.subject()?;
    let curriculum = ctx.curriculum()?;
    let library = ctx.library()?;
    let today = ctx.today();

    let objective = ctx.objective(args.objective.as_deref()).ok();
    let skill_map = objective.as_ref().and_then(|objective| objective.skill_map().ok());
    let plan = objective.as_ref().and_then(|objective| objective.plan().ok());

    let due: Vec<serde_json::Value> = match &skill_map {
        Some(map) => map
            .due_reviews(&today)
            .into_iter()
            .map(|subskill| {
                let overdue = subskill
                    .next_review
                    .as_deref()
                    .and_then(|next| larry_library::date::days_between(next, &today))
                    .unwrap_or_default();
                json!({
                    "id": subskill.id,
                    "name": subskill.name,
                    "level": subskill.level,
                    "next_review": subskill.next_review,
                    "overdue_days": overdue.max(0),
                })
            })
            .collect(),
        None => Vec::new(),
    };

    let profile = library.learner_profile().map_err(|e| Error::tool("learner profile", e))?;
    let plan_now = plan.as_ref().and_then(|plan| plan.current()).map(|node| {
        json!({ "id": node.id, "label": node.label, "subskill": node.subskill })
    });

    let reply = json!({
        "subject": {
            "slug": subject.slug(),
            "title": subject.title(),
            "dir": subject.dir().display().to_string(),
            "active_objective": subject.meta().active_objective,
        },
        "objective": objective.as_ref().map(objective_json),
        "skill_map": skill_map.as_ref().map(|map| skill_map_json(map, &today)),
        "due_reviews": due,
        "plan": plan.as_ref().map(|plan| json!({
            "nodes": plan.nodes.len(),
            "complete": plan.is_complete(),
            "current": plan_now,
            "mermaid": plan.render_mermaid(),
        })),
        "learner_profile": cap(&profile, 2400),
        "curriculum": {
            "subject_curriculum": cap(&curriculum.subject, 2400),
            "curriculum_map": cap(&curriculum.map, 2400),
            "learner_notes": cap(&curriculum.learner_notes, 2400),
            "progress": cap(&curriculum.progress, 2400),
        },
    });
    Ok(Reply::json(reply))
}
