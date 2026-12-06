//! The sample Larry API behind code mode: three bindings over a fake subject, with the doctrine
//! (evidence kinds, the strict level rules) enforced here in Rust rather than merely documented.
//!
//! The point of the spike is the seam, not the storage: `LarryState` stands in for what
//! `larry-library` reads and writes on disk. A script can record evidence and read the map; it
//! cannot raise a level, because the level is computed from the evidence the host accepted.

use std::sync::{Arc, Mutex};

use psychoscript::{Failure, HostFunction, HostValue};
use serde_json::{Value, json};

use crate::binding::{Binding, Field, Interface, Registry, Ty};

/// The evidence kinds `larry.evidence.add` accepts, with what each one is.
pub const EVIDENCE_KINDS: [&str; 7] = [
    "diagnostic",
    "check",
    "recall",
    "review",
    "practice",
    "assessment",
    "teachback",
];

/// The results an evidence entry may carry.
pub const EVIDENCE_RESULTS: [&str; 3] = ["pass", "partial", "fail"];

/// The highest level, which a learner can only reach by teaching the subskill back.
pub const MAX_LEVEL: u32 = 5;

/// One recorded piece of evidence.
#[derive(Clone, Debug)]
pub struct Evidence {
    pub at: String,
    pub kind: String,
    pub result: String,
    pub prompted: bool,
    pub note: Option<String>,
}

/// One subskill in the map.
#[derive(Clone, Debug)]
pub struct Subskill {
    pub id: String,
    pub name: String,
    pub level: u32,
    pub evidence: Vec<Evidence>,
    /// How many entries were in `evidence` when the level last changed.
    pub level_changed_at: usize,
    pub last_reviewed: Option<String>,
    pub next_review: Option<String>,
}

/// The fake subject the spike serves: one objective, three subskills, a 50-document knowledge base.
pub struct LarryState {
    pub topic: String,
    pub target_level: u32,
    pub subskills: Vec<Subskill>,
    pub docs: Vec<Value>,
    /// Every evidence entry the host accepted, in order, for the demo to print.
    pub accepted: Vec<Value>,
}

/// The host side of the sandbox: shared state and the registry of bindings over it.
#[derive(Clone)]
pub struct LarryHost {
    state: Arc<Mutex<LarryState>>,
}

impl Default for LarryHost {
    fn default() -> Self {
        Self::new()
    }
}

impl LarryHost {
    pub fn new() -> Self {
        LarryHost {
            state: Arc::new(Mutex::new(LarryState::seeded())),
        }
    }

    pub fn registry(&self) -> Registry {
        let mut registry = Registry::new();
        declare_types(&mut registry);

        let state = Arc::clone(&self.state);
        registry.bind(
            Binding::new(
                "skillmap",
                "get",
                "Reads the subject's skill map: the target level, every subskill with its earned \
                 level, when it was last reviewed, when it is due, and the rules that govern \
                 levels. Read it before deciding what to teach or test.",
                Vec::new(),
                Ty::Named("LarrySkillMap"),
            ),
            HostFunction::new(move |_args, _call| skillmap_get(&state)),
        );

        let state = Arc::clone(&self.state);
        registry.bind(
            Binding::new(
                "evidence",
                "add",
                "Records one piece of evidence about one subskill, as the learner's answer showed \
                 it. Returns the level before and after, and why it did or did not move. Evidence \
                 is the only thing that moves a level.",
                vec![Field::new("entry", Ty::Named("LarryEvidence")).doc("What happened, and to which subskill.")],
                Ty::Named("LarryEvidenceAck"),
            ),
            HostFunction::new(move |args, _call| evidence_add(&state, &args)),
        );

        let state = Arc::clone(&self.state);
        registry.bind(
            Binding::new(
                "kb",
                "search",
                "Searches the subject's sources. Returns up to `k` hits (default 5) with a locator \
                 and a short snippet. Hits are ordered by score, best first; filter them in the \
                 script and log only what you need.",
                vec![
                    Field::new("q", Ty::Str).doc("Words to look for, in the learner's language."),
                    Field::new("opts", Ty::obj([Field::new("k", Ty::Num).optional()])).optional(),
                ],
                Ty::array(Ty::Named("LarryKbHit")),
            ),
            HostFunction::new(move |args, _call| kb_search(&state, &args)),
        );

        registry
    }

    /// The whole state as JSON, so a demo (or the app) can show what a script changed.
    pub fn snapshot(&self) -> Value {
        match self.state.lock() {
            Ok(state) => json!({
                "topic": state.topic,
                "targetLevel": state.target_level,
                "subskills": state.subskills.iter().map(|s| json!({
                    "id": s.id,
                    "level": s.level,
                    "evidence": s.evidence.len(),
                })).collect::<Vec<_>>(),
                "accepted": state.accepted,
            }),
            Err(_) => json!({ "error": "host state poisoned" }),
        }
    }
}

impl LarryState {
    /// A subject partway through: three subskills at levels 2, 1 and 0, and 50 source documents.
    fn seeded() -> Self {
        let subskill = |id: &str, name: &str, level: u32| Subskill {
            id: id.to_owned(),
            name: name.to_owned(),
            level,
            evidence: Vec::new(),
            level_changed_at: 0,
            last_reviewed: None,
            next_review: None,
        };
        let docs = (0..50)
            .map(|i| {
                json!({
                    "id": format!("doc-{:02}", i + 1),
                    "title": format!("The Rust Book, chapter {}: {}", i / 10 + 1, CHAPTERS[i % CHAPTERS.len()]),
                    "snippet": format!("A binding is a name for a value, and the compiler enforces one owner at a time. (passage {})", i + 1),
                    "score": 1.0 - (i as f64) * 0.01,
                    "source": "sources/rust-book.pdf",
                    "locator": format!("p. {}", 20 + i * 7),
                })
            })
            .collect();
        LarryState {
            topic: "Rust ownership".to_owned(),
            target_level: 4,
            subskills: vec![
                subskill("moves", "Move semantics", 2),
                subskill("borrows", "Borrowing and lifetimes", 1),
                subskill("drop", "Drop and RAII", 0),
            ],
            docs,
            accepted: Vec::new(),
        }
    }
}

const CHAPTERS: [&str; 5] = [
    "Ownership",
    "References and Borrowing",
    "The Slice Type",
    "Ownership and Functions",
    "What is Ownership",
];

/// The named types the generated `.d.ts` declares, from the same registry as the bindings.
fn declare_types(registry: &mut Registry) {
    registry.interface(Interface::alias(
        "EvidenceKind",
        "What kind of check produced a piece of evidence.",
        "\"diagnostic\" | \"check\" | \"recall\" | \"review\" | \"practice\" | \"assessment\" | \"teachback\"",
    ));
    registry.interface(Interface::alias(
        "EvidenceResult",
        "How the learner did: `pass` earns a level, `partial` keeps the question open, `fail` on a review lowers a level.",
        "\"pass\" | \"partial\" | \"fail\"",
    ));
    registry.interface(Interface::object(
        "LarryEvidence",
        "One answer, recorded. `prompted: false` means the learner brought it up unprompted, which is what independent recall looks like.",
        vec![
            Field::new("subskill", Ty::Str).doc("A subskill `id` from `skillmap.get()`."),
            Field::new("kind", Ty::Named("EvidenceKind")).doc("What kind of check this was."),
            Field::new("result", Ty::Named("EvidenceResult")).doc("How it went."),
            Field::new("prompted", Ty::Bool).optional().doc("Did you ask for it? Defaults to true."),
            Field::new("note", Ty::Str).optional().doc("One line the lesson record keeps: the misconception or the exact answer."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryEvidenceAck",
        "What the host did with the evidence. `raised` is the host's decision, never the script's.",
        vec![
            Field::new("accepted", Ty::Bool),
            Field::new("subskill", Ty::Str),
            Field::new("evidenceCount", Ty::Num),
            Field::new("levelBefore", Ty::Num),
            Field::new("levelAfter", Ty::Num),
            Field::new("raised", Ty::Bool),
            Field::new("lowered", Ty::Bool),
            Field::new("reason", Ty::Str).doc("Why the level did or did not move, in words a model can act on."),
            Field::new("blockedBy", Ty::array(Ty::Str)).doc("What is still missing before the level can rise."),
            Field::new("nextReview", Ty::Str).optional(),
        ],
    ));
    registry.interface(Interface::object(
        "LarrySkill",
        "One subskill and the level it has earned so far.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("name", Ty::Str),
            Field::new("level", Ty::Num).doc("0 unaware, 1 heard of it, 2 can follow along, 3 can do with help, 4 can do independently, 5 can teach it back."),
            Field::new("evidenceCount", Ty::Num),
            Field::new("lastReviewed", Ty::Str).optional(),
            Field::new("nextReview", Ty::Str).optional(),
        ],
    ));
    registry.interface(Interface::object(
        "LarrySkillMap",
        "The objective's map. `rules` is the doctrine, read from the host rather than the prompt, so it holds for every provider.",
        vec![
            Field::new("topic", Ty::Str),
            Field::new("targetLevel", Ty::Num),
            Field::new("subskills", Ty::array(Ty::Named("LarrySkill"))),
            Field::new("rules", Ty::array(Ty::Str)),
        ],
    ));
    registry.interface(Interface::object(
        "LarryKbHit",
        "One passage from the learner's sources. `locator` is what a citation shows.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("title", Ty::Str),
            Field::new("snippet", Ty::Str),
            Field::new("score", Ty::Num),
            Field::new("source", Ty::Str),
            Field::new("locator", Ty::Str),
        ],
    ));
}

/// The doctrine as data, so a script (and the model reading `larry.d.ts`) sees the rules.
fn rules(target_level: u32) -> Vec<String> {
    vec![
        "A level rises one step at a time, and only with 2 passes recorded after its last change, \
at least one of them unprompted (prompted: false)."
            .to_owned(),
        "Level 5 also needs a `teachback` pass and an `assessment` pass on an edge case.".to_owned(),
        "A `fail` on a `review` lowers the level by 1, at once.".to_owned(),
        format!(
            "Evidence kinds: {}. Results: {}.",
            EVIDENCE_KINDS.join(", "),
            EVIDENCE_RESULTS.join(", ")
        ),
        format!("Target level: {target_level}. Levels are earned, never granted: no binding here raises one by request."),
    ]
}

fn skillmap_get(state: &Arc<Mutex<LarryState>>) -> Result<HostValue, HostValue> {
    let Ok(state) = state.lock() else {
        return Err(failure("LarryHost", "the skill map is unavailable (host state poisoned)"));
    };
    let subskills: Vec<Value> = state
        .subskills
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "name": s.name,
                "level": s.level,
                "evidenceCount": s.evidence.len(),
                "lastReviewed": s.last_reviewed,
                "nextReview": s.next_review,
            })
        })
        .collect();
    let value = json!({
        "topic": state.topic,
        "targetLevel": state.target_level,
        "subskills": subskills,
        "rules": rules(state.target_level),
    });
    Ok(HostValue::from_json(&value))
}

/// Reads the required string field of an argument object.
fn string_field(obj: &Value, name: &str) -> Option<String> {
    obj.get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|s| !s.trim().is_empty())
}

fn failure(kind: &str, message: impl Into<String>) -> HostValue {
    Failure::new(kind, message.into()).into()
}

fn evidence_add(state: &Arc<Mutex<LarryState>>, args: &[HostValue]) -> Result<HostValue, HostValue> {
    let Some(argument) = args.first() else {
        return Err(failure(
            "LarryRule",
            "evidence.add(entry): expected one object with `subskill`, `kind` and `result`.",
        ));
    };
    let Some(entry) = argument.to_json() else {
        return Err(failure(
            "LarryRule",
            "evidence.add(entry): `entry` must be a plain object, not a function or a live value.",
        ));
    };
    let Some(subskill_id) = string_field(&entry, "subskill") else {
        return Err(failure(
            "LarryRule",
            "evidence.add: `subskill` is required, and must be a non-empty string (a subskill `id`).",
        ));
    };
    let Some(kind) = string_field(&entry, "kind") else {
        return Err(failure(
            "LarryRule",
            format!(
                "evidence.add: `kind` is required. One of: {}.",
                EVIDENCE_KINDS.join(", ")
            ),
        ));
    };
    if !EVIDENCE_KINDS.contains(&kind.as_str()) {
        return Err(Failure::new(
            "LarryRule",
            format!("evidence.add: unknown `kind` {kind:?}."),
        )
        .suggestions(EVIDENCE_KINDS.iter().map(|k| format!("kind: {k:?}")))
        .into());
    }
    let Some(result) = string_field(&entry, "result") else {
        return Err(failure(
            "LarryRule",
            format!(
                "evidence.add: `result` is required. One of: {}.",
                EVIDENCE_RESULTS.join(", ")
            ),
        ));
    };
    if !EVIDENCE_RESULTS.contains(&result.as_str()) {
        return Err(Failure::new(
            "LarryRule",
            format!("evidence.add: unknown `result` {result:?}."),
        )
        .suggestions(EVIDENCE_RESULTS.iter().map(|r| format!("result: {r:?}")))
        .into());
    }
    let prompted = entry
        .get("prompted")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let note = entry
        .get("note")
        .and_then(Value::as_str)
        .map(str::to_owned);

    let Ok(mut state) = state.lock() else {
        return Err(failure("LarryHost", "the skill map is unavailable (host state poisoned)"));
    };
    let known: Vec<String> = state.subskills.iter().map(|s| s.id.clone()).collect();
    let Some(index) = state.subskills.iter().position(|s| s.id == subskill_id) else {
        return Err(Failure::new(
            "LarryRule",
            format!("evidence.add: no subskill {subskill_id:?} in this objective."),
        )
        .suggestions(known.iter().map(|id| format!("subskill: {id:?}")))
        .into());
    };

    let at = format!("2025-12-05T21:{:02}:00Z", state.accepted.len() % 60);
    let subskill = &mut state.subskills[index];
    let level_before = subskill.level;
    subskill.evidence.push(Evidence {
        at: at.clone(),
        kind: kind.clone(),
        result: result.clone(),
        prompted,
        note: note.clone(),
    });

    // The strict rules, host-side: evidence only counts if it came after the last level change.
    let since = &subskill.evidence[subskill.level_changed_at..];
    let passes = since.iter().filter(|e| e.result == "pass").count();
    let unprompted = since.iter().any(|e| e.result == "pass" && !e.prompted);
    let teachback = since
        .iter()
        .any(|e| e.result == "pass" && e.kind == "teachback");
    let edge_case = since
        .iter()
        .any(|e| e.result == "pass" && e.kind == "assessment");

    let mut blocked: Vec<String> = Vec::new();
    if passes < 2 {
        blocked.push(format!("{} more pass(es) after the last change", 2 - passes));
    }
    if !unprompted {
        blocked.push("one unprompted pass (prompted: false)".to_owned());
    }
    if subskill.level + 1 == MAX_LEVEL {
        if !teachback {
            blocked.push("a teachback pass".to_owned());
        }
        if !edge_case {
            blocked.push("an edge-case assessment pass".to_owned());
        }
    }

    let mut raised = false;
    let mut lowered = false;
    let reason;
    if result == "fail" && kind == "review" && subskill.level > 0 {
        subskill.level -= 1;
        subskill.level_changed_at = subskill.evidence.len();
        lowered = true;
        reason = "A failed review lowers the level by one; it has to be re-earned.".to_owned();
    } else if blocked.is_empty() && subskill.level < MAX_LEVEL {
        subskill.level += 1;
        subskill.level_changed_at = subskill.evidence.len();
        raised = true;
        reason = format!(
            "The evidence rule is satisfied: the level rose from {level_before} to {}.",
            subskill.level
        );
    } else if blocked.is_empty() {
        reason = "Already at level 5: there is nowhere left to rise.".to_owned();
    } else {
        reason = "Recorded. The level did not move yet.".to_owned();
    }
    if raised || lowered {
        blocked.clear();
    }

    let level_after = subskill.level;
    let next_review = subskill.next_review.clone();
    let evidence_count = subskill.evidence.len();
    let ack = json!({
        "accepted": true,
        "subskill": subskill_id,
        "evidenceCount": evidence_count,
        "levelBefore": level_before,
        "levelAfter": level_after,
        "raised": raised,
        "lowered": lowered,
        "reason": reason,
        "blockedBy": blocked,
        "nextReview": next_review,
    });
    state.accepted.push(json!({
        "at": at,
        "subskill": subskill_id,
        "kind": kind,
        "result": result,
        "prompted": prompted,
        "note": note,
    }));
    Ok(HostValue::from_json(&ack))
}

fn kb_search(state: &Arc<Mutex<LarryState>>, args: &[HostValue]) -> Result<HostValue, HostValue> {
    let Some(query) = args.first().and_then(HostValue::as_str).map(str::to_owned) else {
        return Err(failure(
            "LarryRule",
            "kb.search(q): `q` is required, and must be a non-empty string.",
        ));
    };
    if query.trim().is_empty() {
        return Err(failure(
            "LarryRule",
            "kb.search(q): `q` must not be empty; search for the idea the learner is stuck on.",
        ));
    }
    let k = match args.get(1).and_then(HostValue::to_json) {
        Some(Value::Object(opts)) => opts
            .get("k")
            .and_then(Value::as_f64)
            .map(|k| k.clamp(1.0, 200.0) as usize)
            .unwrap_or(5),
        _ => 5,
    };
    let Ok(state) = state.lock() else {
        return Err(failure("LarryHost", "the knowledge base is unavailable (host state poisoned)"));
    };
    let hits: Vec<Value> = state.docs.iter().take(k).cloned().collect();
    Ok(HostValue::from_json(&Value::Array(hits)))
}
