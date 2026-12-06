//! Practice problems: `learn_problem` commits the solution and shows only the statement;
//! `learn_conclude` records the outcome, reveals the solution and records the evidence.

use larry_library::{Evidence, EvidenceKind, EvidenceResult, Problem, ProblemOutcome, paths};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};

pub const ASK: Tool = Tool {
    name: "learn_problem",
    title: "Pose a practice problem",
    description: "Set a practice problem whose needed idea you do NOT name first, and commit its \
                  solution now: the learner sees only the statement, the committed solution is \
                  revealed by learn_conclude. Write the solution as the full worked answer with \
                  reasoning, because it is what you will reveal and what the evidence is judged \
                  against. Then wait: do not solve it for them.",
    schema: schema_ask,
    run: run_ask,
    read_only: false,
};

pub const CONCLUDE: Tool = Tool {
    name: "learn_conclude",
    title: "Conclude a problem",
    description: "Record how a practice problem ended (pass: solved unaided, partial: solved with \
                  help, fail: not solved), reveal the committed solution, and record the attempt as \
                  `practice` evidence against the problem's subskill. Do this before you discuss the \
                  solution, so the record cannot bend toward a generous reading.",
    schema: schema_conclude,
    run: run_conclude,
    read_only: false,
};

fn schema_ask() -> Value {
    super::schema_of::<AskArgs>()
}

fn schema_conclude() -> Value {
    super::schema_of::<ConcludeArgs>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AskArgs {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The problem as the learner sees it. Name the constraints, never the idea needed.
    statement: String,
    /// The full worked solution, committed before the attempt.
    solution: String,
    /// The skill-map subskill the problem trains.
    #[serde(default)]
    subskill: Option<String>,
    /// File-name id; defaults to a slug of the statement.
    #[serde(default)]
    id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConcludeArgs {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The problem's id, as returned by learn_problem.
    id: String,
    /// pass | partial | fail
    outcome: String,
    /// What the attempt showed, in a sentence.
    #[serde(default)]
    notes: Option<String>,
}

impl Arguments for AskArgs {
    const TOOL: &'static str = "learn_problem";
}
impl Arguments for ConcludeArgs {
    const TOOL: &'static str = "learn_conclude";
}

fn run_ask(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = AskArgs::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    if args.statement.trim().is_empty() {
        return Err(Error::new("learn_problem: `statement` must not be empty"));
    }
    if args.solution.trim().is_empty() {
        return Err(Error::new(
            "learn_problem: `solution` must be the committed worked answer, written before the learner attempts it",
        ));
    }
    if let Some(subskill) = &args.subskill {
        let map = objective.skill_map().map_err(|e| Error::tool("learn_problem", e))?;
        if map.subskill(subskill).is_none() {
            return Err(Error::new(format!(
                "learn_problem: `{subskill}` is not a subskill of this objective ({}); use one of those ids or omit `subskill`",
                map.subskills.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")
            )));
        }
    }
    let id = match &args.id {
        Some(id) => paths::safe_id(id),
        None => {
            let slug = paths::slugify(args.statement.trim());
            slug.chars().take(48).collect::<String>()
        }
    };
    if objective.problems().map_err(|e| Error::tool("learn_problem", e))?.iter().any(|problem| problem.id == id) {
        return Err(Error::new(format!(
            "learn_problem: problem `{id}` already exists — pass another `id` (it names the file problems/{id}.json)"
        )));
    }
    let mut problem = Problem::new(&id, args.statement.trim(), args.solution.trim());
    problem.subskill = args.subskill.clone();
    objective.save_problem(&problem).map_err(|e| Error::tool("learn_problem", e))?;
    Ok(Reply::json(json!({
        "id": id,
        "statement": problem.statement,
        "subskill": problem.subskill,
        "next": "hand the statement to the learner and wait; conclude with learn_conclude when they answer",
    })))
}

fn run_conclude(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = ConcludeArgs::parse(arguments)?;
    let outcome = match args.outcome.trim().to_ascii_lowercase().as_str() {
        "pass" | "passed" | "solved" => ProblemOutcome::Passed,
        "partial" | "partly" => ProblemOutcome::Partial,
        "fail" | "failed" | "unsolved" => ProblemOutcome::Failed,
        other => {
            return Err(Error::new(format!(
                "learn_conclude: `outcome` is pass | partial | fail (got `{other}`)"
            )));
        }
    };
    let objective = ctx.objective(args.objective.as_deref())?;
    let problems = objective.problems().map_err(|e| Error::tool("learn_conclude", e))?;
    let existing = problems.iter().find(|problem| problem.id == args.id).ok_or_else(|| {
        Error::new(format!(
            "learn_conclude: no problem `{}` in this objective (open: {})",
            args.id,
            problems
                .iter()
                .filter(|problem| problem.is_pending())
                .map(|problem| problem.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })?;
    if !existing.is_pending() {
        return Err(Error::new(format!(
            "learn_conclude: problem `{}` is already concluded as {}",
            args.id,
            existing.outcome.as_str()
        )));
    }
    let subskill = existing.subskill.clone();
    let problem = objective
        .conclude_problem(&args.id, outcome, args.notes.as_deref())
        .map_err(|e| Error::tool("learn_conclude", e))?;

    let evidence = match &subskill {
        Some(subskill) => {
            let mut map = objective.skill_map().map_err(|e| Error::tool("learn_conclude", e))?;
            let result = match outcome {
                ProblemOutcome::Passed => EvidenceResult::Pass,
                ProblemOutcome::Partial => EvidenceResult::Partial,
                _ => EvidenceResult::Fail,
            };
            let seq = map.next_seq();
            let session = ctx.non_empty_session_id();
            let mut entry = Evidence::new(EvidenceKind::Practice, result, false)
                .with_question(format!("prob_{}", problem.id), seq, larry_library::ask::Move::Apply);
            if let Some(session_id) = session {
                entry = entry.with_session(session_id.to_owned());
            }
            let prompted = map
                .subskill(subskill)
                .is_some_and(|s| !larry_library::evidence::is_spaced(s, &entry));
            entry.prompted = prompted;
            if let Some(notes) = &args.notes {
                entry = entry.with_note(notes.clone());
            }
            let recorded = if map.subskill(subskill).is_some() {
                let change = map
                    .apply_evidence(subskill, entry)
                    .map_err(|e| Error::tool("learn_conclude", e))?;
                objective.save_skill_map(&map).map_err(|e| Error::tool("learn_conclude", e))?;
                Some((change, map.subskill(subskill).cloned()))
            } else {
                None
            };
            recorded.map(|(change, subskill)| {
                json!({
                    "subskill": subskill.as_ref().map(|s| s.id.clone()),
                    "kind": "practice",
                    "result": result.as_str(),
                    "prompted": prompted,
                    "spaced": !prompted,
                    "seq": seq,
                    "level_before": change.from,
                    "level_after": change.to,
                    "lowered": change.lowered(),
                    "next_review": subskill.and_then(|s| s.next_review),
                })
            })
        }
        None => None,
    };

    Ok(Reply::json(json!({
        "id": problem.id,
        "outcome": problem.outcome.as_str(),
        "statement": problem.statement,
        "solution": problem.solution,
        "subskill": subskill,
        "evidence": evidence,
    })))
}
