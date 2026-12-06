//! `learn_phase`: the objective's lifecycle (SOCRATIC.md §3.1). The transitions and their refusals are
//! `larry-library`'s `phase::step`; this tool applies the effects it returns (persist the phase, mark
//! mastery, skip the diagnostic, lower the subskills a failed assessment exposed).

use larry_library::phase::{self, PhaseEffect, PhaseEvent, PhaseRefusal};
use larry_library::{ObjectiveStatus, Phase};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool, skill_map_json};
use crate::error::{Error, Result};
use crate::session::random_token;

pub const TOOL: Tool = Tool {
    name: "learn_phase",
    title: "Move the objective's phase",
    description: "Drive the objective's lifecycle: Diagnosing → Learning ⇄ Reviewing → Assessing → \
                  Mastered, plus Paused. Events: finish_diagnostic (needs 3 graded diagnostic \
                  questions), skip_diagnostic (the learner chose to start at the beginning), \
                  start_assessment (only when every subskill is at target; refused with the gaps \
                  listed), finish_assessment, review_started, review_failed, reviews_settled, pause, \
                  resume. Refusals say exactly what is missing; a failed assessment lowers the \
                  subskills it exposed and returns to Learning. Call it when the sitting changes, not \
                  per question.",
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
    /// finish_diagnostic | skip_diagnostic | start_assessment | finish_assessment | review_started | \
    /// review_failed | reviews_settled | pause | resume
    event: String,
    /// start_assessment only: the run id its answers are counted under; generated when omitted.
    #[serde(default)]
    run_id: Option<String>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_phase";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    let mut objective = ctx.objective(args.objective.as_deref())?;
    let mut map = objective.skill_map().map_err(|e| Error::tool("learn_phase", e))?;
    let event = match args.event.trim().to_ascii_lowercase().as_str() {
        "finish_diagnostic" | "diagnostic_done" => PhaseEvent::FinishDiagnostic,
        "skip_diagnostic" => PhaseEvent::SkipDiagnostic,
        "start_assessment" => PhaseEvent::StartAssessment {
            run_id: args
                .run_id
                .clone()
                .unwrap_or_else(|| format!("run_{}", random_token())),
        },
        "finish_assessment" => PhaseEvent::FinishAssessment,
        "review_started" => PhaseEvent::ReviewStarted,
        "review_failed" => PhaseEvent::ReviewFailed,
        "reviews_settled" => PhaseEvent::ReviewsSettled,
        "pause" => PhaseEvent::Pause,
        "resume" => PhaseEvent::Resume,
        other => {
            return Err(Error::new(format!(
                "learn_phase: `event` is finish_diagnostic, skip_diagnostic, start_assessment, finish_assessment, review_started, review_failed, reviews_settled, pause or resume (got `{other}`)"
            )));
        }
    };

    let before = objective.phase();
    let mut phase = before.clone();
    let effects = phase::step(&mut phase, event.clone(), &map)
        .map_err(|refusal| refusal_error("learn_phase", &refusal))?;
    let mut applied: Vec<Value> = Vec::new();
    let mut lowered: Vec<(String, u8, u8)> = Vec::new();
    let today = ctx.today();
    for effect in &effects {
        match effect {
            PhaseEffect::SavePhase => {
                objective.set_phase(phase.clone()).map_err(|e| Error::tool("learn_phase", e))?;
                applied.push(json!({ "effect": "save_phase", "phase": phase.as_str() }));
            }
            PhaseEffect::Enter { phase } => {
                applied.push(json!({ "effect": "enter", "phase": phase }));
            }
            PhaseEffect::MarkMastered => {
                objective
                    .set_status(ObjectiveStatus::Mastered)
                    .map_err(|e| Error::tool("learn_phase", e))?;
                applied.push(json!({ "effect": "mark_mastered" }));
            }
            PhaseEffect::MarkDiagnosticSkipped => {
                objective.skip_diagnostic().map_err(|e| Error::tool("learn_phase", e))?;
                applied.push(json!({ "effect": "mark_diagnostic_skipped" }));
            }
            PhaseEffect::AssessmentFailed { missing, integrative } => {
                applied.push(json!({
                    "effect": "assessment_failed",
                    "missing": missing,
                    "integrative": integrative,
                }));
            }
            PhaseEffect::LowerLevel { subskill, from, to } => {
                // A lowering is a level change like any other: it moves the window edge, seq included,
                // so the answers that failed the run cannot earn the level back.
                let ask_seq = map.ask_seq;
                if let Some(entry) = map.subskill_mut(subskill) {
                    entry.level = *to;
                    entry.last_level_change = Some(larry_library::date::now_rfc3339());
                    entry.last_level_change_seq = Some(ask_seq);
                    entry.next_review = larry_library::evidence::next_review_date(*to, &today);
                    lowered.push((subskill.clone(), *from, *to));
                    applied.push(json!({
                        "effect": "lower_level",
                        "subskill": subskill,
                        "from": from,
                        "to": to,
                    }));
                }
            }
        }
    }
    if !lowered.is_empty() {
        objective.save_skill_map(&map).map_err(|e| Error::tool("learn_phase", e))?;
    }

    Ok(Reply::json(json!({
        "phase_before": before.as_str(),
        "phase_after": phase.as_str(),
        "badge": phase.badge(),
        "event": args.event,
        "effects": applied,
        "lowered": lowered,
        "skill_map": skill_map_json(&map, &today),
        "next": next_hint(&phase),
    })))
}

fn refusal_error(tool: &str, refusal: &PhaseRefusal) -> Error {
    Error::new(format!("{tool}: {refusal}"))
}

fn next_hint(phase: &Phase) -> &'static str {
    match phase {
        Phase::Diagnosing => "place every subskill with diagnostic questions (three graded ones), then finish_diagnostic — teach nothing yet",
        Phase::Learning => "run the Socratic loop: pick the weakest or due subskill, ask one question, grade it",
        Phase::Reviewing => "re-test the due subskills unannounced; call reviews_settled when nothing is due",
        Phase::Assessing { .. } => "one question per subskill plus the integrative problem, each graded; then finish_assessment",
        Phase::Mastered => "the objective is mastered: show the final map and the weakest areas, and keep the review dates alive",
        Phase::Paused { .. } => "the objective is paused; resume when the learner comes back to it",
    }
}
