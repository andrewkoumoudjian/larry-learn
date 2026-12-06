//! What the sandbox calls: one dispatcher over [`Endpoint`], and the JSON views the handlers share.
//!
//! Every handler returns `serde_json::Value` and refuses with a [`Refused`], so the shape a script
//! sees and the shape `larry.d.ts` promises are written in the same place. Nothing here writes
//! evidence, grades, tells, raises, or moves a phase: the bindings that write take artifacts the host
//! can validate alone (a plan DAG, a problem with its solution, graph lines, a lesson draft), and
//! everything else is a read of what the direct tools already recorded.

pub mod context;
pub mod evidence;
pub mod graph;
pub mod kb;
pub mod lesson;
pub mod plan;
pub mod problems;
pub mod review;
pub mod skillmap;

use larry_library::{Misconception, Objective, SkillMap};
use psychoscript::HostValue;
use serde_json::{Value, json};

use crate::binding::Endpoint;
use crate::host::LarryHost;
use crate::refusal::Refused;

/// Runs one binding. The match is exhaustive, so a declared binding always has an implementation.
pub fn call(
    host: &LarryHost,
    endpoint: Endpoint,
    args: &[HostValue],
) -> Result<HostValue, HostValue> {
    let outcome = match endpoint {
        Endpoint::Context => context::context(host, args),
        Endpoint::SkillmapGet => skillmap::get(host, args),
        Endpoint::EvidenceList => evidence::list(host, args),
        Endpoint::EvidenceMisconceptions => evidence::misconceptions(host, args),
        Endpoint::ReviewDue => review::due(host, args),
        Endpoint::PlanGet => plan::get(host, args),
        Endpoint::PlanEdit => plan::edit(host, args),
        Endpoint::ProblemsList => problems::list(host, args),
        Endpoint::ProblemsGet => problems::get(host, args),
        Endpoint::ProblemsAdd => problems::add(host, args),
        Endpoint::GraphAdd => graph::add(host, args),
        Endpoint::GraphQuery => graph::query(host, args),
        Endpoint::LessonDraft => lesson::draft(host, args),
        Endpoint::KbSearch => kb::search(host, args),
        Endpoint::KbAnchors => kb::anchors(host, args),
    };
    outcome
        .map(|value| HostValue::from_json(&value))
        .map_err(Refused::into_host)
}

/// The library's clock, as `(RFC 3339 now, YYYY-MM-DD today, seconds)`.
pub fn clock() -> (String, String, i64) {
    let now = larry_library::date::now_rfc3339();
    let today = larry_library::date::today();
    let secs = larry_library::memory::instant(&now).unwrap_or_default();
    (now, today, secs)
}

/// An objective's metadata, as `larry.context()` and `larry.skillmap.get()` show it.
pub fn objective_json(objective: &Objective) -> Value {
    json!({
        "slug": objective.slug(),
        "title": objective.title(),
        "goal": objective.goal(),
        "targetLevel": objective.target_level(),
        "status": objective.status().as_str(),
        "phase": objective.phase().as_str(),
        "phaseBadge": objective.phase().badge(),
        "diagnosticSkipped": objective.diagnostic_skipped(),
    })
}

/// One misconception.
pub fn misconception_json(misconception: &Misconception) -> Value {
    json!({
        "text": misconception.text,
        "at": misconception.at,
        "exposedBy": misconception.exposed_by,
        "resolvedAt": misconception.resolved_at,
        "open": misconception.is_open(),
    })
}

/// A subskill's memory card, when something has been graded. `retrievability` and `overdueDays` are
/// read at `now_secs`/`today`, because both are questions about now.
pub fn memory_json(memory: &larry_library::Memory, now_secs: i64, today: &str) -> Value {
    let overdue = memory
        .due_date()
        .and_then(|due| larry_library::date::days_between(&due, today))
        .map(|days| days.max(0));
    json!({
        "stability": memory.stability,
        "difficulty": memory.difficulty,
        "lastReview": memory.last_review,
        "due": memory.due,
        "reps": memory.reps,
        "lapses": memory.lapses,
        "state": memory.state.as_str(),
        "intervalDays": memory.interval_days(),
        "retrievability": memory.retrievability(now_secs),
        "overdueDays": overdue,
    })
}

/// Every subskill id in the map, as refusal suggestions: the ids a model can call back with.
pub fn subskill_hints(map: &SkillMap) -> Vec<String> {
    map.subskills
        .iter()
        .map(|subskill| format!("subskill: {:?}", subskill.id))
        .collect()
}

/// Checks a subskill id against the map and returns it, so every write is tagged with a real id.
pub fn known_subskill(map: &SkillMap, id: &str, origin: &str) -> Result<(), Refused> {
    if map.subskill(id).is_some() {
        return Ok(());
    }
    Err(Refused::rule(
        origin,
        format!("no subskill {id:?} in this objective's map"),
    )
    .hints(subskill_hints(map)))
}

/// The subskills the plan says come before `subskill`: every dependency closure of a node tagged with
/// it, mapped through the nodes' own subskill ids. Empty when the plan does not say.
pub fn plan_prerequisites(plan: &larry_library::Plan, subskill: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut stack: Vec<&str> = plan
        .nodes
        .iter()
        .filter(|node| node.subskill.as_deref() == Some(subskill))
        .flat_map(|node| node.deps.iter().map(String::as_str))
        .collect();
    let mut seen: Vec<&str> = Vec::new();
    while let Some(id) = stack.pop() {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let Some(node) = plan.node(id) else {
            continue;
        };
        stack.extend(node.deps.iter().map(String::as_str));
        if let Some(tagged) = node.subskill.as_deref()
            && tagged != subskill
            && !out.iter().any(|existing| existing == tagged)
        {
            out.push(tagged.to_owned());
        }
    }
    out
}
