//! `learn_grade`: the one way a graded answer becomes evidence (SOCRATIC.md §3.3). The tool fills in
//! the subskill, the move, the `seq` and the computed `prompted` from the question record, so a model
//! cannot claim its own answer was unprompted.

use larry_library::ask::AskKind;
use larry_library::{EvidenceResult, Grading, can_raise};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool, skill_map_json};
use crate::error::{Error, Result};

pub const TOOL: Tool = Tool {
    name: "learn_grade",
    title: "Grade the answer",
    description: "Grade the answer to the question learn_ask just posed: pass | partial | fail, a \
                  one-line note, and the misconception it exposed if any. A vague or partly-right \
                  answer is `partial`, never `pass`; never credit an insight the learner did not \
                  express. The tool records the evidence with the question's subskill, move and \
                  sequence, computes `prompted` itself, logs the misconception, applies the review \
                  rule (a failed `review` lowers the level by one) and returns the map plus whether \
                  the next level is now earned. Level 5 wants a `teachback` pass and a `challenge` \
                  pass that survived: a challenge pass is tagged `challenge_defended` for you, so \
                  ask one before requesting that last step. Grade every answer before asking the \
                  next question.",
    schema,
    run,
    read_only: false,
};

fn schema() -> Value {
    super::schema_of::<Args>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Args {
    /// The question id learn_ask returned.
    question_id: String,
    /// pass | partial | fail
    result: String,
    /// What the answer showed, in one sentence (the learner's words where they matter).
    note: String,
    /// The wrong idea the answer exposed, in the learner's terms, when it exposed one.
    #[serde(default)]
    misconception: Option<String>,
    /// True when a `challenge` pass specifically held under an edge-case push (Level 5 evidence).
    #[serde(default)]
    edge_case: Option<bool>,
    /// The `question_id` that exposed an open misconception on this subskill that this pass
    /// dissolved; closes that misconception in the skill map.
    #[serde(default)]
    resolve_misconception: Option<String>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_grade";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    let result = match args.result.trim().to_ascii_lowercase().as_str() {
        "pass" | "passed" | "correct" => EvidenceResult::Pass,
        "partial" | "partly" => EvidenceResult::Partial,
        "fail" | "failed" | "wrong" => EvidenceResult::Fail,
        other => {
            return Err(Error::new(format!(
                "learn_grade: `result` is pass, partial or fail (got `{other}`); a vague answer is partial, never pass"
            )));
        }
    };
    let record = ctx.recalled(&args.question_id).ok_or_else(|| {
        Error::new(format!(
            "learn_grade: this server no longer remembers question `{}` (it was posed by another process, cancelled/timed out, or before a restart). Re-ask it, and grade the new answer",
            args.question_id
        ))
    })?;
    let objective_slug = record.objective;
    let question = record.question;
    if question.kind == AskKind::Choice
        && let Some(auto) = record.auto_result
        && result != auto
    {
        return Err(Error::new(format!(
            "learn_grade: choice question `{}` already has committed auto_result `{}` from the learner's selection; grade it as `{}` (cannot override a choice commitment to `{}`)",
            question.question_id,
            auto.as_str(),
            auto.as_str(),
            result.as_str()
        )));
    }
    let objective = ctx.objective(Some(&objective_slug))?;
    let mut map = objective.skill_map().map_err(|e| Error::tool("learn_grade", e))?;
    let already_graded = map
        .subskills
        .iter()
        .flat_map(|s| s.evidence.iter())
        .any(|entry| entry.question_id.as_deref() == Some(question.question_id.as_str()) && entry.result.is_some());
    if already_graded {
        return Err(Error::new(format!(
            "learn_grade: question `{}` was already graded; ask a new question with learn_ask before grading again",
            question.question_id
        )));
    }
    let note = args.note.trim();
    if note.is_empty() {
        return Err(Error::new(
            "learn_grade: `note` is one line on what the answer showed — the learner's words when they matter; the note is the record the next session reads",
        ));
    }
    let now = larry_library::date::now_rfc3339();
    let grading = Grading {
        result,
        note: Some(note),
        misconception: args.misconception.as_deref().map(str::trim).filter(|text| !text.is_empty()),
        edge_case: args.edge_case.unwrap_or(false),
    };
    let outcome = map
        .record_grade_at(&question, &grading, ctx.non_empty_session_id(), &now)
        .map_err(|e| Error::tool("learn_grade", e))?;
    let mut resolved_misconception = None;
    if let Some(exposed_by) = args.resolve_misconception.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        if result != EvidenceResult::Pass {
            return Err(Error::new(
                "learn_grade: `resolve_misconception` requires a `pass` grade demonstrating the misconception is dissolved",
            ));
        }
        map.resolve_misconception(&question.subskill, exposed_by, &question.question_id, &now)
            .map_err(|e| Error::tool("learn_grade", e))?;
        resolved_misconception = Some(exposed_by.to_owned());
    }
    objective.save_skill_map(&map).map_err(|e| Error::tool("learn_grade", e))?;

    let subskill = map.subskill(&question.subskill);
    let (next_level, earned, refusal) = match subskill {
        Some(subskill) if subskill.level < 5 => {
            let next = subskill.level + 1;
            match can_raise(subskill, next) {
                Ok(()) => (Some(next), true, Value::Null),
                Err(refusal) => (Some(next), false, Value::String(refusal.to_string())),
            }
        }
        _ => (None, false, Value::Null),
    };
    let today = ctx.today();
    Ok(Reply::json(json!({
        "question_id": question.question_id,
        "subskill": question.subskill,
        "move": question.r#move.as_str(),
        "seq": question.seq,
        "result": result.as_str(),
        "prompted": outcome.evidence.prompted,
        "spaced": !outcome.evidence.prompted,
        "note": outcome.evidence.note,
        "misconception": args.misconception,
        "resolved_misconception": resolved_misconception,
        "level_before": outcome.level_change.from,
        "level_after": outcome.level_change.to,
        "level_changed": outcome.level_change.changed(),
        "lowered": outcome.level_change.lowered(),
        "misses_in_a_row": map.misses_in_a_row(&question.subskill),
        "next_review": subskill.and_then(|s| s.next_review.clone()),
        "raise": {
            "next_level": next_level,
            "earned": earned,
            "refusal": refusal,
            "hint": if earned {
                "call learn_skillmap_update to raise it one step"
            } else {
                "keep checking: the refusal names what is still missing"
            },
        },
        "skill_map": skill_map_json(&map, &today),
    })))
}
