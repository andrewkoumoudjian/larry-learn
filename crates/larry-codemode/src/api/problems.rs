//! `larry.problems.*`: the practice-problem bank.
//!
//! The order is the doctrine: `add` commits the worked solution in the same write, before the learner
//! sees the statement, and both reads withhold it while the problem is pending. Concluding a problem —
//! recording how the attempt went and revealing the solution — is `learn_conclude`, a direct tool,
//! because it is a graded verdict on the learner's work.

use larry_library::{Problem, paths};
use psychoscript::HostValue;
use serde_json::{Value, json};

use crate::api::known_subskill;
use crate::host::LarryHost;
use crate::refusal::{Args, Refused};

/// The problems set for this objective, newest first, solutions hidden.
pub fn list(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let options = Args::optional_object("problems.list", args, 0)?;
    let objective = host.objective(options.get_str("objective").as_deref())?;
    let only = options.get_str("subskill");
    let limit = options.get_uint("limit", 20, (1, 100));
    let rows: Vec<Value> = objective
        .problems()?
        .iter()
        .filter(|problem| {
            only.as_deref()
                .is_none_or(|id| problem.subskill.as_deref() == Some(id))
        })
        .take(limit)
        .map(summary_json)
        .collect();
    Ok(Value::Array(rows))
}

/// One problem, with its solution only once it is concluded.
pub fn get(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let id = Args::arg_str("problems.get", args, 0, "id")?;
    let options = Args::optional_object("problems.get", args, 1)?;
    let objective = host.objective(options.get_str("objective").as_deref())?;
    let problems = objective.problems()?;
    let Some(problem) = problems.iter().find(|problem| problem.id == id) else {
        return Err(Refused::rule("problems.get", format!("no problem {id:?}"))
            .hints(problems.iter().map(|problem| format!("problem: {:?}", problem.id)))
            .hint("problems.list shows them all"));
    };
    Ok(full_json(problem))
}

/// Sets a problem, committing its solution before the learner sees the statement.
pub fn add(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let draft = Args::object("problems.add", args)?;
    let options = Args::optional_object("problems.add", args, 1)?;
    let statement = draft.need_str("statement")?;
    let solution = draft.need_str("solution")?;
    let subskill = draft.get_str("subskill");
    let objective = host.objective(options.get_str("objective").as_deref())?;
    if let Some(subskill) = subskill.as_deref() {
        known_subskill(&objective.skill_map()?, subskill, "problems.add")?;
    }
    let id = draft
        .get_str("id")
        .map(|raw| paths::safe_id(&raw))
        .unwrap_or_else(|| format!("prob-{}", paths::slugify(&statement)));
    let problems = objective.problems()?;
    if problems.iter().any(|problem| problem.id == id) {
        return Err(Refused::rule("problems.add", format!("problem {id:?} already exists"))
            .hints(problems.iter().map(|problem| format!("problem: {:?}", problem.id)))
            .hint("pass an `id` of your own, or pick another statement"));
    }
    let mut problem = Problem::new(&id, &statement, &solution);
    problem.subskill = subskill;
    objective.save_problem(&problem)?;
    Ok(summary_json(&problem))
}

/// A problem as shown while it is open: never the solution.
fn summary_json(problem: &Problem) -> Value {
    json!({
        "id": problem.id,
        "statement": problem.statement,
        "subskill": problem.subskill,
        "outcome": problem.outcome.as_str(),
        "created": problem.created,
        "concluded": problem.concluded,
        "solutionHidden": problem.is_pending(),
    })
}

/// A problem in full. The solution key is absent while it is pending, exactly as `larry.d.ts` says,
/// so `read.solution === undefined` is the test a script writes: that is what makes it practice.
fn full_json(problem: &Problem) -> Value {
    let mut body = json!({
        "id": problem.id,
        "statement": problem.statement,
        "subskill": problem.subskill,
        "outcome": problem.outcome.as_str(),
        "created": problem.created,
        "concluded": problem.concluded,
        "notes": problem.notes,
        "solutionHidden": problem.is_pending(),
    });
    if !problem.is_pending()
        && let Some(fields) = body.as_object_mut()
    {
        fields.insert("solution".to_owned(), json!(problem.solution));
    }
    body
}
