//! `learn_state_export` and `learn_state_import`: the Socratic save-state block
//! (`LARRY-STATE v1`), so a learner can carry an objective to any chat and back.
//!
//! The block is `larry-library`'s (`state::export_state` / `import_state`): topic, levels, review
//! dates, misconceptions, covered ground and the next focus. Imported levels are a *starting point*
//! like placement, and the evidence behind them is imported evidence, which never earns a raise.

use larry_library::phase::Phase;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};

pub const EXPORT: Tool = Tool {
    name: "learn_state_export",
    title: "Export the save state",
    description: "Print the learner's save-state block (`LARRY-STATE v1`) for this objective: topic, \
                  goal, phase, every subskill with its level and next review, what has been covered, \
                  the misconceptions, and what to work on next. Show it verbatim when the learner says \
                  'save state', so they can paste it into any chat and resume with \
                  learn_state_import.",
    schema: schema_export,
    run: run_export,
    read_only: true,
};

pub const IMPORT: Tool = Tool {
    name: "learn_state_import",
    title: "Import a save state",
    description: "Read a save-state block back into this objective. Levels come in as the starting \
                  point (as placement sets them) and the evidence behind them is imported, so it never \
                  counts toward a raise — the learner earns levels again in this app. Refused when the \
                  objective already has subskills unless `replace: true`, because importing over a \
                  live map would destroy its evidence.",
    schema: schema_import,
    run: run_import,
    read_only: false,
};

fn schema_export() -> Value {
    super::schema_of::<ExportArgs>()
}

fn schema_import() -> Value {
    super::schema_of::<ImportArgs>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExportArgs {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ImportArgs {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The whole block, starting with `LARRY-STATE v1`.
    block: String,
    /// Import over an objective that already has subskills (default false).
    #[serde(default)]
    replace: bool,
}

impl Arguments for ExportArgs {
    const TOOL: &'static str = "learn_state_export";
}
impl Arguments for ImportArgs {
    const TOOL: &'static str = "learn_state_import";
}

fn run_export(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = ExportArgs::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    let block = objective.export_state().map_err(|e| Error::tool("learn_state_export", e))?;
    Ok(Reply::text(
        block.clone(),
        json!({
            "objective": objective.slug(),
            "phase": objective.phase().as_str(),
            "block": block,
        }),
    ))
}

fn run_import(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = ImportArgs::parse(arguments)?;
    let mut objective = ctx.objective(args.objective.as_deref())?;
    let existing = objective.skill_map().map_err(|e| Error::tool("learn_state_import", e))?;
    if !existing.subskills.is_empty() && !args.replace {
        return Err(Error::new(format!(
            "learn_state_import: objective `{}` already has {} subskills; importing would replace them and lose their evidence. Pass `replace: true` only if the learner means to start over from the block",
            objective.slug(),
            existing.subskills.len()
        )));
    }
    let imported = objective
        .import_state(&args.block)
        .map_err(|e| Error::tool("learn_state_import", e))?;
    let map = objective.skill_map().map_err(|e| Error::tool("learn_state_import", e))?;
    let subskills: Vec<Value> = map
        .subskills
        .iter()
        .map(|subskill| json!({ "id": subskill.id, "name": subskill.name, "level": subskill.level }))
        .collect();
    Ok(Reply::json(json!({
        "imported": {
            "topic": imported.topic,
            "target_level": imported.target_level,
            "goal": imported.goal,
            "phase": imported.phase.map(|phase: Phase| phase.as_str().to_owned()),
            "misconceptions": imported.misconceptions,
            "version": imported.version,
        },
        "subskills": subskills,
        "ascii": map.render_ascii(),
        "next": "levels came in as a starting point and their evidence is imported: earn each level again with checked work; nothing imported counts toward a raise",
    })))
}
