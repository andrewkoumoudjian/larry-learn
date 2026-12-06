//! The skill map: placement (`learn_skillmap_init`), the explicit one-step raise
//! (`learn_skillmap_update`) and the two kinds of raw evidence that remain
//! (`learn_evidence_add`: told and imported). Graded evidence goes through `learn_grade`, and a
//! telling through `learn_explain` (SOCRATIC.md §3.3).

use larry_library::evidence::since_last_change;
use larry_library::{Evidence, EvidenceKind, EvidenceResult, ExplainReason, Refusal, paths};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool, skill_map_json};
use crate::error::{Error, Result};

pub const INIT: Tool = Tool {
    name: "learn_skillmap_init",
    title: "Place the learner",
    description: "Place the learner: break the objective into 2-10 concrete subskills and record each \
                  one's starting level from the placement diagnostic you just ran (0 unaware, 1 heard \
                  of it, 2 can follow along, 3 can do with help, 4 can do independently, 5 can teach \
                  it). This is the ONLY way a level starts above 0 — a starting level must be backed \
                  by the diagnostic questions, and each one is recorded as diagnostic evidence. After \
                  this, every level is earned with learn_skillmap_update. Use parents for a two-level \
                  tree on a broad objective.",
    schema: schema_init,
    run: run_init,
    read_only: false,
};

pub const UPDATE: Tool = Tool {
    name: "learn_skillmap_update",
    title: "Request a level raise",
    description: "Request ONE level of raise for ONE subskill (one step per call; placement covers a \
                  start above 0). Refused, with the exact gap named, unless the evidence earns it: at \
                  least two passes since the last level change with distinct question ids, one of them \
                  answered cold (the tool computes that from the telling record, so a pass right after \
                  an explanation does not count), and for level 5 a `teachback` pass plus a \
                  `challenge` pass that survived. Raises never lower a level: a failed review recorded \
                  with learn_grade lowers it automatically.",
    schema: schema_update,
    run: run_update,
    read_only: false,
};

pub const EVIDENCE: Tool = Tool {
    name: "learn_evidence_add",
    title: "Record a telling or imported evidence",
    description: "The narrow evidence door: record a `told` entry (the tutor asserted something, or \
                  the learner asked to be told — prefer learn_explain, which is the same record with \
                  the gate) or an `imported` entry carried in from a save-state block, which never \
                  counts toward a raise. Graded answers do NOT go here: grade them with learn_grade, \
                  which fills in the subskill, move and computed prompting itself.",
    schema: schema_evidence,
    run: run_evidence,
    read_only: false,
};

fn schema_init() -> Value {
    super::schema_of::<InitArgs>()
}

fn schema_update() -> Value {
    super::schema_of::<UpdateArgs>()
}

fn schema_evidence() -> Value {
    super::schema_of::<EvidenceArgs>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SubskillInit {
    /// Stable id; defaults to a slug of `name`.
    #[serde(default)]
    id: Option<String>,
    /// The learner-facing name of the subskill.
    name: String,
    /// The parent subskill's id, for a two-level tree.
    #[serde(default)]
    parent: Option<String>,
    /// The level the placement diagnostic showed: 0-5. Above 0, the diagnostic evidence for it is \
    /// recorded with this call.
    #[serde(default)]
    initial_level: Option<u8>,
    /// What the diagnostic showed, in a sentence: "read the error message but not the borrow rules".
    #[serde(default)]
    placement_note: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct InitArgs {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The topic shown in the skill map's header; defaults to the objective's title.
    #[serde(default)]
    topic: Option<String>,
    /// The level every subskill must reach; defaults to the objective's target (usually 4).
    #[serde(default)]
    target_level: Option<u8>,
    /// 2-10 subskills, broad ones first; parents must be listed too.
    subskills: Vec<SubskillInit>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateArgs {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The subskill's id.
    subskill: String,
    /// The level to raise to: exactly the current level + 1.
    level: u8,
    /// Why the evidence earns it, in a sentence (for the transcript; the rule checks the recorded
    /// evidence, not this note).
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EvidenceArgs {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The subskill's id.
    subskill: String,
    /// told | imported
    kind: String,
    /// told only: underivable | after_attempts | learner_requested.
    #[serde(default)]
    reason: Option<String>,
    /// What was said (told) or where the evidence came from (imported).
    summary: String,
}

impl Arguments for InitArgs {
    const TOOL: &'static str = "learn_skillmap_init";
}
impl Arguments for UpdateArgs {
    const TOOL: &'static str = "learn_skillmap_update";
}
impl Arguments for EvidenceArgs {
    const TOOL: &'static str = "learn_evidence_add";
}

fn run_init(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = InitArgs::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    let mut map = objective.skill_map().map_err(|e| Error::tool("learn_skillmap_init", e))?;
    if !map.subskills.is_empty() {
        return Err(Error::new(format!(
            "learn_skillmap_init: the skill map already has {} subskills ({}) — the diagnostic runs once; record checks with learn_grade and raise levels with learn_skillmap_update",
            map.subskills.len(),
            map.subskills.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")
        )));
    }
    if !(2..=12).contains(&args.subskills.len()) {
        return Err(Error::new(format!(
            "learn_skillmap_init: 2 to 12 subskills (4-10 is the usual range); got {}",
            args.subskills.len()
        )));
    }
    let today = ctx.today();
    let session = ctx.session_id().to_owned();
    map.topic = args.topic.clone().unwrap_or_else(|| objective.title().to_owned());
    map.target_level = args.target_level.unwrap_or(objective.target_level()).min(5);

    for init in &args.subskills {
        let name = init.name.trim();
        if name.is_empty() {
            return Err(Error::new("learn_skillmap_init: every subskill needs a `name`"));
        }
        let id = init.id.as_deref().map(paths::safe_id).unwrap_or_else(|| paths::slugify(name));
        if map.subskill(&id).is_some() {
            return Err(Error::new(format!(
                "learn_skillmap_init: two subskills share the id `{id}`; give each a distinct `id` or `name`"
            )));
        }
        let level = init.initial_level.unwrap_or(0);
        if level > 5 {
            return Err(Error::new(format!(
                "learn_skillmap_init: `initial_level` for `{id}` is 0-5 (was {level})"
            )));
        }
        if let Some(parent) = &init.parent
            && map.subskill(parent).is_none()
        {
            return Err(Error::new(format!(
                "learn_skillmap_init: `{id}` names parent `{parent}`, which is not in this call's subskills; list the parent too"
            )));
        }
        let subskill = map.add_subskill(&id, name, None).map_err(|e| Error::tool("learn_skillmap_init", e))?;
        if let Some(parent) = &init.parent {
            subskill.parent = Some(parent.clone());
        }
        if level > 0 {
            subskill.level = level;
            subskill.last_level_change = Some(larry_library::date::now_rfc3339());
            let note = init
                .placement_note
                .clone()
                .unwrap_or_else(|| format!("placement: started at level {level}"));
            subskill
                .evidence
                .push(Evidence::new(EvidenceKind::Diagnostic, EvidenceResult::Pass, false)
                    .with_note(note)
                    .with_session(session.clone()));
            // The review day is a projection of the memory model, so let the library derive it from
            // the placement's own diagnostic record rather than guessing a schedule here.
            larry_library::memory::refresh(subskill);
        }
    }

    objective.save_skill_map(&map).map_err(|e| Error::tool("learn_skillmap_init", e))?;
    let placed: Vec<Value> = map
        .subskills
        .iter()
        .map(|subskill| {
            json!({
                "id": subskill.id,
                "name": subskill.name,
                "level": subskill.level,
                "next_review": subskill.next_review,
            })
        })
        .collect();
    Ok(Reply::json(json!({
        "placed": placed,
        "skill_map": skill_map_json(&map, &today),
        "ascii": map.render_ascii(),
        "next": "the diagnostic is done: finish the Diagnosing phase with learn_phase, then plan with learn_plan_set",
    })))
}

fn run_update(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = UpdateArgs::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    let mut map = objective.skill_map().map_err(|e| Error::tool("learn_skillmap_update", e))?;
    let current = map
        .subskill(&args.subskill)
        .map(|subskill| subskill.level)
        .ok_or_else(|| {
            Error::new(format!(
                "learn_skillmap_update: {} — this objective's subskills are: {}",
                Refusal::UnknownSubskill(args.subskill.clone()),
                map.subskills.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")
            ))
        })?;
    if args.level <= current {
        return Err(Error::new(format!(
            "learn_skillmap_update: {}. A raise request never lowers a level: record the failed check with learn_grade (a failed `review` lowers it automatically)",
            Refusal::NotHigher { from: current, to: args.level }
        )));
    }
    if args.level != current + 1 {
        return Err(Error::new(format!(
            "learn_skillmap_update: {}. Earn level {} first, with fresh evidence for that step",
            Refusal::OneStepAtATime { from: current, to: args.level },
            current + 1
        )));
    }
    map.raise(&args.subskill, args.level).map_err(|refusal| {
        Error::new(format!(
            "learn_skillmap_update: {refusal}. Keep checking with learn_grade — a pass needs a distinct question id and one answered cold (not right after an explanation) — then retry"
        ))
    })?;
    objective.save_skill_map(&map).map_err(|e| Error::tool("learn_skillmap_update", e))?;
    let subskill = map.subskill(&args.subskill);
    let today = ctx.today();
    Ok(Reply::json(json!({
        "subskill": args.subskill,
        "from": current,
        "to": args.level,
        "note": args.note,
        "level_label": larry_library::level_label(args.level),
        "next_review": subskill.and_then(|s| s.next_review.clone()),
        "passes_since_last_change": subskill.map(count_passes).unwrap_or_default(),
        "skill_map": skill_map_json(&map, &today),
        "ascii": map.render_ascii(),
    })))
}

fn run_evidence(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = EvidenceArgs::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    let mut map = objective.skill_map().map_err(|e| Error::tool("learn_evidence_add", e))?;
    if map.subskill(&args.subskill).is_none() {
        return Err(Error::new(format!(
            "learn_evidence_add: {} — this objective's subskills are: {}",
            Refusal::UnknownSubskill(args.subskill.clone()),
            map.subskills.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")
        )));
    }
    match args.kind.trim().to_ascii_lowercase().as_str() {
        "told" => {
            let reason = match args.reason.as_deref().map(|reason| reason.trim().to_ascii_lowercase()).as_deref() {
                Some("underivable") => ExplainReason::Underivable,
                Some("after_attempts") => ExplainReason::AfterAttempts,
                Some("learner_requested") => ExplainReason::LearnerRequested,
                _ => {
                    return Err(Error::new(
                        "learn_evidence_add: a `told` entry needs `reason`: underivable, after_attempts or learner_requested (learn_explain is the gated form of this call)",
                    ));
                }
            };
            if reason == ExplainReason::AfterAttempts && map.misses_in_a_row(&args.subskill) < larry_library::ask::MAY_EXPLAIN_AFTER {
                return Err(Error::new(
                    "learn_evidence_add: refused — `after_attempts` needs two misses in a row on that subskill; ask a narrower question first",
                ));
            }
            let seq = map.next_seq();
            objective.save_skill_map(&map).map_err(|e| Error::tool("learn_evidence_add", e))?;
            let entry = map
                .record_told(&args.subskill, reason, args.summary.trim(), Some(ctx.session_id()), seq)
                .map_err(|e| Error::tool("learn_evidence_add", e))?;
            objective.save_skill_map(&map).map_err(|e| Error::tool("learn_evidence_add", e))?;
            Ok(Reply::json(json!({
                "recorded": "told",
                "subskill": args.subskill,
                "seq": seq,
                "reason": reason.as_str(),
                "summary": entry.note,
                "counts_toward_raise": false,
            })))
        }
        "imported" => {
            if args.summary.trim().is_empty() {
                return Err(Error::new(
                    "learn_evidence_add: an `imported` entry needs `summary`: where the evidence came from",
                ));
            }
            let change = map
                .apply_evidence(&args.subskill, Evidence::imported(args.summary.trim()))
                .map_err(|e| Error::tool("learn_evidence_add", e))?;
            objective.save_skill_map(&map).map_err(|e| Error::tool("learn_evidence_add", e))?;
            Ok(Reply::json(json!({
                "recorded": "imported",
                "subskill": args.subskill,
                "level_before": change.from,
                "level_after": change.to,
                "counts_toward_raise": false,
                "next": "imported evidence never counts toward a raise; earn the level with checked work in this app",
            })))
        }
        other => Err(Error::new(format!(
            "learn_evidence_add: `kind` is told or imported (got `{other}`). Graded answers go through learn_grade, which fills in the question's subskill, move and computed prompting"
        ))),
    }
}

fn count_passes(subskill: &larry_library::Subskill) -> usize {
    since_last_change(subskill)
        .into_iter()
        .filter(|entry| entry.is_countable_pass())
        .count()
}


