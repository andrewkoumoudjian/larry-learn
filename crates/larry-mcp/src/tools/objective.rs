//! `learn_objective_create`: one learning objective inside a subject, as `objectives/<slug>/`.

use larry_library::{Objective, paths};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool, objective_json};
use crate::error::{Error, Result};

pub const TOOL: Tool = Tool {
    name: "learn_objective_create",
    title: "Create an objective",
    description: "Create a learning objective in this subject: a title, the learner's goal in their \
                  words, and the level they are aiming for (default 4). This makes \
                  objectives/<slug>/ with objective.json, an empty skill map and an empty plan. \
                  Create one only when the learner has agreed what they want to be able to do; then \
                  call learn_skillmap_init.",
    schema,
    run,
    read_only: false,
};

fn schema() -> serde_json::Value {
    super::schema_of::<Args>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Args {
    /// The objective's title, as the learner would say it: "Rust ownership".
    title: String,
    /// What the learner wants to be able to do, in their words.
    goal: String,
    /// The level every subskill must reach: 0-5, default 4.
    #[serde(default)]
    target_level: Option<u8>,
    /// The directory name; defaults to a slug of the title.
    #[serde(default)]
    slug: Option<String>,
    /// Make it the subject's active objective; default true.
    #[serde(default)]
    set_active: Option<bool>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_objective_create";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    let title = args.title.trim();
    if title.is_empty() {
        return Err(Error::new("learn_objective_create: `title` must not be empty"));
    }
    if args.goal.trim().is_empty() {
        return Err(Error::new(
            "learn_objective_create: `goal` must be the learner's own words about what they want to be able to do",
        ));
    }
    let mut subject = ctx.subject()?;
    let slug = match &args.slug {
        Some(slug) => paths::safe_id(slug),
        None => paths::slugify(title),
    };
    let dir = subject.objectives_dir().join(&slug);
    if dir.join("objective.json").exists() {
        return Err(Error::new(format!(
            "learn_objective_create: objective `{slug}` already exists at {}. Use it (call learn_context with objective: \"{slug}\"), or pass another `slug`",
            dir.display()
        )));
    }
    let target = args.target_level.unwrap_or(4);
    if target > 5 {
        return Err(Error::new("learn_objective_create: `target_level` is 0-5"));
    }
    let objective =
        Objective::create(&dir, title, args.goal.trim(), target).map_err(|e| Error::tool("learn_objective_create", e))?;
    let active = args.set_active.unwrap_or(true);
    if active {
        subject
            .set_active_objective(&slug)
            .map_err(|e| Error::tool("learn_objective_create", e))?;
    }
    Ok(Reply::json(serde_json::json!({
        "objective": objective_json(&objective),
        "active": active,
        "next": "call learn_skillmap_init with 4-10 subskills, then learn_plan_set",
    })))
}
