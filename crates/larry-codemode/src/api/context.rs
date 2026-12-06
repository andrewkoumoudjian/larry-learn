//! `larry.context()`: the one read a session starts with.

use psychoscript::HostValue;
use serde_json::{Value, json};

use crate::api::{clock, objective_json};
use crate::host::LarryHost;
use crate::refusal::Refused;

/// The subject, the active objective, its phase and target level, the last recorded sitting, and
/// whether a corpus is searchable.
pub fn context(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    if args.first().is_some_and(|argument| !matches!(argument, HostValue::Null)) {
        return Err(Refused::rule("context", "takes no arguments").hint(
            "larry.context() always reads the active objective; larry.skillmap.get(objective) \
             reads another one",
        ));
    }
    let subject = host.subject()?;
    let objective = subject.active_objective();
    let (now, today, _) = clock();
    let mut body = json!({
        "subject": {
            "slug": subject.slug(),
            "title": subject.title(),
            "dir": subject.dir().display().to_string(),
        },
        "phase": objective
            .as_ref()
            .map(|objective| objective.phase().as_str())
            .unwrap_or("none"),
        "targetLevel": objective.as_ref().map(|objective| objective.target_level()).unwrap_or(0),
        "kb": {
            "provider": host.kb().name(),
            "note": host.kb().note(),
        },
        "now": now,
        "today": today,
    });
    if let Some(objective) = &objective
        && let Some(fields) = body.as_object_mut()
    {
        fields.insert("objective".to_owned(), objective_json(objective));
    }
    if let Some(sitting) = sitting_json(host)
        && let Some(fields) = body.as_object_mut()
    {
        fields.insert("sitting".to_owned(), sitting);
    }
    Ok(body)
}

/// The last recorded sitting, when the subject has one.
///
/// Only closed sittings are on disk: a running one is the app's own state machine in memory, and the
/// index (`sessions/sittings.jsonl`) gains a line when it ends. Reporting the last record is therefore
/// the honest answer to "how did the last one go", which is what the next session opens with.
fn sitting_json(host: &LarryHost) -> Option<Value> {
    let record = larry_library::sitting::last_sitting_record(host.dir()).ok()??;
    Some(json!({
        "id": record.id,
        "mode": record.mode.as_str(),
        "objective": record.objective,
        "budgetMin": record.budget_min,
        "started": record.started,
        "ended": record.ended,
        "outcome": record.outcome.as_str(),
        "nextTime": record.next_time,
    }))
}
