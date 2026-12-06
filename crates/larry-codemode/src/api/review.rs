//! `larry.review.due()`: the FSRS queue, most overdue first.
//!
//! The order and the queue come from `SkillMap::due`, which is the memory model's own answer: a
//! subskill falls due when its memory does, and one with no graded evidence is new rather than late,
//! so it is never listed. A map written before the memory model falls back to its `next_review` days
//! inside that same call. The overdue count is `Memory::overdue_days`'s, not a second opinion.

use larry_library::Subskill;
use psychoscript::HostValue;
use serde_json::{Value, json};

use crate::api::clock;
use crate::host::LarryHost;
use crate::refusal::{Args, Refused};

/// The due subskills, most overdue first.
pub fn due(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let options = Args::optional_object("review.due", args, 0)?;
    let objective = host.objective(options.get_str("objective").as_deref())?;
    let map = objective.skill_map()?;
    let limit = options.get_uint("limit", 10, (1, 100));
    let (now, today, now_secs) = clock();
    let rows: Vec<Value> = map
        .due(&now)
        .into_iter()
        .take(limit)
        .map(|subskill| row_json(subskill, &today, now_secs))
        .collect();
    Ok(Value::Array(rows))
}

/// One due subskill: what it is, how late it is, and when it was last tested.
fn row_json(subskill: &Subskill, today: &str, now_secs: i64) -> Value {
    let overdue = match &subskill.memory {
        Some(memory) => memory.overdue_days(now_secs),
        None => subskill
            .next_review
            .as_deref()
            .and_then(|next| larry_library::date::days_between(next, today)),
    }
    .map_or(0, |days| days.max(0));
    json!({
        "id": subskill.id,
        "name": subskill.name,
        "level": subskill.level,
        "overdueDays": overdue,
        "lastReviewed": subskill.last_reviewed,
        "nextReview": subskill.next_review,
    })
}
