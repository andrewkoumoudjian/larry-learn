//! `larry.skillmap.get()`: the map as the library reads it, including the library's own answer to
//! whether the next level is earned.
//!
//! The gate is `larry_library::evidence::can_raise`, called here read-only. This module never moves a
//! level: it reports what the rule says, in the rule's own words (`Refusal`'s `Display`).

use larry_library::{Plan, SkillMap, Subskill};
use psychoscript::HostValue;
use serde_json::{Value, json};

use crate::api::{clock, memory_json, misconception_json, plan_prerequisites};
use crate::host::LarryHost;
use crate::refusal::{Args, Refused};

/// What this API can and cannot do with a level, said once in the map so a script cannot miss it.
pub const LEVEL_NOTE: &str = "levels are earned, never set: this API reads them and reports what the \
                              rule still needs; grading, explaining, raising and phase changes are \
                              direct tools";

/// The objective's map.
pub fn get(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let options = Args::optional_object("skillmap.get", args, 0)?;
    let objective = host.objective(options.get_str("objective").as_deref())?;
    let map = objective.skill_map()?;
    let plan = objective.plan()?;
    let (_, today, now_secs) = clock();
    Ok(map_json(objective.slug(), &map, &plan, &today, now_secs))
}

/// The map as `larry.d.ts` promises it.
pub fn map_json(objective: &str, map: &SkillMap, plan: &Plan, today: &str, now_secs: i64) -> Value {
    let subskills: Vec<Value> = map
        .subskills
        .iter()
        .map(|subskill| subskill_json(subskill, plan, today, now_secs))
        .collect();
    json!({
        "objective": objective,
        "topic": map.topic,
        "targetLevel": map.target_level,
        "percent": map.overall_percent(),
        "mastered": map.is_mastered(),
        "askSeq": map.ask_seq,
        "subskills": subskills,
        "note": LEVEL_NOTE,
    })
}

/// One subskill: the level, what is behind it, and what the next level still needs.
fn subskill_json(subskill: &Subskill, plan: &Plan, today: &str, now_secs: i64) -> Value {
    let passes = larry_library::evidence::since_last_change(subskill)
        .into_iter()
        .filter(|entry| entry.is_countable_pass())
        .count();
    let due = subskill
        .next_review
        .as_deref()
        .is_some_and(|next| next <= today);
    let overdue = subskill
        .next_review
        .as_deref()
        .and_then(|next| larry_library::date::days_between(next, today))
        .map_or(0, |days| days.max(0));
    let next_raise = if subskill.level >= 5 {
        json!({ "allowed": false, "to": 5, "blocker": "already at the highest level" })
    } else {
        match larry_library::evidence::can_raise(subskill, subskill.level + 1) {
            Ok(()) => json!({ "allowed": true, "to": subskill.level + 1 }),
            Err(refusal) => json!({
                "allowed": false,
                "to": subskill.level + 1,
                "blocker": refusal.to_string(),
            }),
        }
    };
    json!({
        "id": subskill.id,
        "name": subskill.name,
        "parent": subskill.parent,
        "level": subskill.level,
        "levelLabel": larry_library::level_label(subskill.level),
        "evidenceCount": subskill.evidence.len(),
        "passesSinceLastChange": passes,
        "prerequisites": plan_prerequisites(plan, &subskill.id),
        "misconceptions": subskill
            .misconceptions
            .iter()
            .map(misconception_json)
            .collect::<Vec<_>>(),
        "lastLevelChange": subskill.last_level_change,
        "lastReviewed": subskill.last_reviewed,
        "nextReview": subskill.next_review,
        "due": due,
        "overdueDays": overdue,
        "memory": subskill
            .memory
            .as_ref()
            .map(|memory| memory_json(memory, now_secs, today)),
        "nextRaise": next_raise,
    })
}
