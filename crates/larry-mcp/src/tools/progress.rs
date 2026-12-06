//! `learn_progress_render`: the skill map as the learner sees it, in the socratic doctrine's ASCII
//! form. `larry-library` renders it (10-cell bars, `n/5`, `* independent`, `<- current focus`), so the
//! app's skill map and this tool never drift apart.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool, skill_map_json};
use crate::error::{Error, Result};

pub const TOOL: Tool = Tool {
    name: "learn_progress_render",
    title: "Render progress",
    description: "Render the skill map in the format the learner is used to seeing: a topic line with \
                  the overall percentage, one bar per subskill with its level, `* independent` at 4+, \
                  and `<- current focus` on the next subskill to work on. Show it after every level \
                  change and whenever the learner says 'show progress'. Read-only.",
    schema,
    run,
    read_only: true,
};

fn schema() -> serde_json::Value {
    super::schema_of::<Args>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Args {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_progress_render";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    let map = objective.skill_map().map_err(|e| Error::tool("learn_progress_render", e))?;
    if map.subskills.is_empty() {
        return Err(Error::new(
            "learn_progress_render: the objective has no subskills yet — call learn_skillmap_init first",
        ));
    }
    let today = ctx.today();
    let ascii = map.render_ascii();
    Ok(Reply::text(
        ascii.clone(),
        json!({
            "objective": objective.slug(),
            "topic": map.topic,
            "target_level": map.target_level,
            "percent": map.overall_percent(),
            "mastered": map.is_mastered(),
            "ascii": ascii,
            "skill_map": skill_map_json(&map, &today),
        }),
    ))
}
