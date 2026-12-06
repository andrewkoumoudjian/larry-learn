//! `learn_explain`: the gate in front of direct teaching (SOCRATIC.md §3.3). It records `told` — the
//! anchor the spacing rule counts from — and refuses "after attempts" until the learner has actually
//! missed twice in a row. This is elenchus, enforced.

use larry_library::ExplainReason;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};

pub const TOOL: Tool = Tool {
    name: "learn_explain",
    title: "Explain directly",
    description: "Tell the learner something directly, after recording that you did. `reason`: \
                  `underivable` (a fact that could not be derived: give it briefly, then check it), \
                  `after_attempts` (two misses in a row unlocked it — refused before that, so ask a \
                  narrower question instead) or `learner_requested` (they pressed Just tell me). \
                  `summary` is what you are about to say, in a sentence or two. The record anchors \
                  the spacing rule: a pass right after a telling is not unprompted, so re-test from a \
                  new angle at least two questions later. No lecture: a few sentences, then a \
                  question.",
    schema,
    run,
    read_only: false,
};

fn schema() -> Value {
    super::schema_of::<Args>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Args {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The skill-map subskill you are explaining.
    subskill: String,
    /// underivable | after_attempts | learner_requested
    reason: String,
    /// What you are about to say, in a sentence or two (the record of the telling).
    summary: String,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_explain";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    let reason = match args.reason.trim().to_ascii_lowercase().as_str() {
        "underivable" | "new" | "new_material" => ExplainReason::Underivable,
        "after_attempts" | "after_attempt" | "after_misses" => ExplainReason::AfterAttempts,
        "learner_requested" | "just_tell_me" | "requested" => ExplainReason::LearnerRequested,
        other => {
            return Err(Error::new(format!(
                "learn_explain: `reason` is underivable, after_attempts or learner_requested (got `{other}`)"
            )));
        }
    };
    if args.summary.trim().is_empty() {
        return Err(Error::new(
            "learn_explain: `summary` is what you are about to tell them, in a sentence or two",
        ));
    }
    let objective = ctx.objective(args.objective.as_deref())?;
    let mut map = objective.skill_map().map_err(|e| Error::tool("learn_explain", e))?;
    if map.subskill(&args.subskill).is_none() {
        return Err(Error::new(format!(
            "learn_explain: `{}` is not a subskill of this objective ({}); use one of those ids",
            args.subskill,
            map.subskills.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")
        )));
    }
    let misses = map.misses_in_a_row(&args.subskill);
    if reason == ExplainReason::AfterAttempts && misses < larry_library::ask::MAY_EXPLAIN_AFTER {
        return Err(Error::new(format!(
            "learn_explain: refused — the learner has missed {misses} time(s) in a row on `{}`, and a direct explanation after attempts opens at {}. Ask a narrower question that exposes the contradiction in their reasoning; if the material genuinely cannot be derived, use reason `underivable`",
            args.subskill,
            larry_library::ask::MAY_EXPLAIN_AFTER
        )));
    }
    let seq = map.next_seq();
    objective.save_skill_map(&map).map_err(|e| Error::tool("learn_explain", e))?;
    let entry = map
        .record_told(
            &args.subskill,
            reason,
            args.summary.trim(),
            Some(ctx.session_id()),
            seq,
        )
        .map_err(|e| Error::tool("learn_explain", e))?;
    objective.save_skill_map(&map).map_err(|e| Error::tool("learn_explain", e))?;

    let re_test_at = seq.saturating_add(3);
    Ok(Reply::json(json!({
        "subskill": args.subskill,
        "seq": seq,
        "reason": reason.as_str(),
        "summary": entry.note,
        "tags": entry.tags,
        "misses_in_a_row": misses,
        "re_test_after_seq": re_test_at,
        "next": format!(
            "say it briefly, then check it: a pass before question {re_test_at} is not unprompted, so re-test this idea from a new angle at or after that question"
        ),
    })))
}
