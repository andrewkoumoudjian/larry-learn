//! `larry.evidence.*`: what the direct tools already recorded, read-only.
//!
//! There is no `evidence.add` and no `evidence.grade`: writing evidence is `learn_grade` /
//! `learn_explain` (CODEMODE.md §11.2–§11.3), because a grade is a verdict and a telling is the
//! elenchus gate. `spaced` and `countable` here are `larry_library::evidence`'s own predicates, so the
//! view of an entry and the rule that judges it can never disagree.

use larry_library::evidence::Evidence;
use psychoscript::HostValue;
use serde_json::{Value, json};

use crate::api::misconception_json;
use crate::host::LarryHost;
use crate::refusal::{Args, Refused};

/// The trail for one subskill, or for all of them, newest first.
pub fn list(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let options = Args::optional_object("evidence.list", args, 0)?;
    let objective = host.objective(options.get_str("objective").as_deref())?;
    let map = objective.skill_map()?;
    let only = options.get_str("subskill");
    let since_last_change = options.get_flag("sinceLastChange", false);
    let limit = options.get_uint("limit", 50, (1, 200));

    let mut rows: Vec<Value> = Vec::new();
    for subskill in &map.subskills {
        if only.as_deref().is_some_and(|id| id != subskill.id) {
            continue;
        }
        let entries: Vec<&Evidence> = if since_last_change {
            larry_library::evidence::since_last_change(subskill)
        } else {
            subskill.evidence.iter().collect()
        };
        for entry in entries {
            rows.push(entry_json(&subskill.id, subskill, entry));
        }
    }
    rows.reverse();
    rows.truncate(limit);
    Ok(Value::Array(rows))
}

/// One recorded entry, with what the rules make of it.
fn entry_json(subskill_id: &str, subskill: &larry_library::Subskill, entry: &Evidence) -> Value {
    json!({
        "subskill": subskill_id,
        "at": entry.at,
        "kind": entry.kind.as_str(),
        "result": entry.result.map(|result| result.as_str()),
        "prompted": entry.prompted,
        "spaced": larry_library::evidence::is_spaced(subskill, entry),
        "countable": entry.is_countable_pass(),
        "note": entry.note,
        "tags": entry.tags,
        "questionId": entry.question_id,
        "seq": entry.seq,
        "move": entry.r#move.map(|r#move| r#move.as_str()),
        "reason": entry.reason.map(|reason| reason.as_str()),
        "session": entry.session,
    })
}

/// The misconceptions, open ones by default.
pub fn misconceptions(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let options = Args::optional_object("evidence.misconceptions", args, 0)?;
    let objective = host.objective(options.get_str("objective").as_deref())?;
    let map = objective.skill_map()?;
    let only = options.get_str("subskill");
    let open_only = options.get_flag("openOnly", true);
    let mut rows: Vec<Value> = Vec::new();
    for subskill in &map.subskills {
        if only.as_deref().is_some_and(|id| id != subskill.id) {
            continue;
        }
        for misconception in &subskill.misconceptions {
            if open_only && !misconception.is_open() {
                continue;
            }
            let mut row = misconception_json(misconception);
            if let Some(fields) = row.as_object_mut() {
                fields.insert("subskill".to_owned(), json!(subskill.id));
            }
            rows.push(row);
        }
    }
    Ok(Value::Array(rows))
}
