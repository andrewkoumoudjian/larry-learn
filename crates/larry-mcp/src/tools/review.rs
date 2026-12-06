//! `learn_review_due`: spaced review, from the `next_review` dates the skill map keeps.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};

pub const TOOL: Tool = Tool {
    name: "learn_review_due",
    title: "Due reviews",
    description: "List the subskills whose spaced review is due, oldest first, with how overdue they \
                  are. Re-test them unannounced with learn_ask, starting with the oldest; a failed \
                  review lowers the level, so do not warn the learner it is a review. Empty when \
                  nothing is due — then teach, or look ahead with within_days.",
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
    /// Also list reviews falling due within this many days (default 0: due today or overdue).
    #[serde(default)]
    within_days: Option<i64>,
    /// At most this many entries (default 10).
    #[serde(default)]
    limit: Option<usize>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_review_due";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    let map = objective.skill_map().map_err(|e| Error::tool("learn_review_due", e))?;
    let today = ctx.today();
    let within = args.within_days.unwrap_or(0).clamp(0, 365);
    let horizon = larry_library::date::add_days(&today, within)
        .ok_or_else(|| Error::new("learn_review_due: could not work out the horizon date"))?;
    let limit = args.limit.unwrap_or(10).max(1);

    let mut due: Vec<&larry_library::Subskill> = map
        .subskills
        .iter()
        .filter(|subskill| {
            subskill
                .next_review
                .as_deref()
                .is_some_and(|next| next <= horizon.as_str())
        })
        .collect();
    due.sort_by(|a, b| a.next_review.cmp(&b.next_review));
    let total = due.len();
    let entries: Vec<serde_json::Value> = due
        .into_iter()
        .take(limit)
        .map(|subskill| {
            let next = subskill.next_review.clone().unwrap_or_default();
            let overdue = larry_library::date::days_between(&next, &today).unwrap_or_default();
            json!({
                "id": subskill.id,
                "name": subskill.name,
                "level": subskill.level,
                "level_label": larry_library::level_label(subskill.level),
                "next_review": next,
                "overdue_days": overdue.max(0),
                "last_reviewed": subskill.last_reviewed,
            })
        })
        .collect();

    Ok(Reply::json(json!({
        "as_of": today,
        "horizon": horizon,
        "total": total,
        "due": entries,
        "message": if total == 0 {
            "nothing is due: teach the current plan node, or ask an unprompted recall question about an earlier subskill"
        } else {
            "re-test these without warning; record each with learn_evidence_add kind review"
        },
        "mastered": map.is_mastered(),
    })))
}
