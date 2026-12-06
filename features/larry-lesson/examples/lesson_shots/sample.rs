//! The shot data: an objective written by `larry-library`'s own writers and read back, so the
//! shots are of what the library stores. Kept beside the example so no file outgrows the
//! repository's limit (AGENTS.md).

use std::error::Error;
use std::path::PathBuf;

use larry_library::EvidenceKind::{Check, Diagnostic, Practice, Recall, Review, Teachback};
use larry_library::EvidenceResult::{Fail, Partial, Pass};
use larry_library::{
    Evidence, EvidenceKind, EvidenceResult, ExplainReason, Library, NodeState, Plan, PlanNode,
    SkillMap,
};

/// Write the sample objective through the library's own writers, then read it back: the shots
/// are of what `larry-library` actually stores, not of a model built beside it.
pub fn sample_library() -> Result<(SkillMap, Plan), Box<dyn Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .ok_or("no repository root")?
        .join("target/larry-lesson-sandbox");
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    let mut library = Library::open(&root)?;
    let mut subject = library.create_subject("Rust Ownership")?;
    let objective = subject.create_objective(
        "Read and write ownership-correct Rust",
        "Predict, explain and fix ownership and borrow errors without the compiler.",
        4,
    )?;
    let map = sample_map();
    objective.save_skill_map(&map)?;
    let plan = sample_plan();
    objective.save_plan(&plan)?;
    let reloaded = subject.objective(objective.slug())?;
    Ok((reloaded.skill_map()?, reloaded.plan()?))
}

pub fn sample_map() -> SkillMap {
    let mut map = SkillMap::new("Rust ownership", 4);
    skill(&mut map, "mem", "Memory model", None, 4, &[], None);

    let moves = trail(&[
        (
            "2026-11-20T10:05:00Z",
            Diagnostic,
            Pass,
            true,
            "named the three ownership rules",
        ),
        (
            "2026-11-26T09:40:00Z",
            Check,
            Pass,
            true,
            "moved a String, said who owns it",
        ),
        (
            "2026-12-01T18:12:00Z",
            Recall,
            Pass,
            false,
            "predicted the moved-from state",
        ),
        (
            "2026-12-04T11:20:00Z",
            Practice,
            Partial,
            false,
            "fixed it after the compiler said so",
        ),
    ]);
    skill(
        &mut map,
        "moves",
        "Move semantics",
        Some("mem"),
        4,
        &moves,
        None,
    );

    // Eight graded entries and one telling: the popover's longest list in the shots.
    let mut drops = trail(&[
        (
            "2026-11-14T10:00:00Z",
            Diagnostic,
            Pass,
            true,
            "named a block's drop order",
        ),
        (
            "2026-11-17T09:30:00Z",
            Check,
            Partial,
            true,
            "locals right, temporaries missed",
        ),
        (
            "2026-11-19T16:20:00Z",
            Practice,
            Pass,
            false,
            "ordered two shadowed bindings",
        ),
        (
            "2026-11-21T11:05:00Z",
            Recall,
            Pass,
            false,
            "which value drops first, cold",
        ),
        (
            "2026-11-22T09:10:00Z",
            Check,
            Pass,
            true,
            "traced a block's drops",
        ),
    ]);
    drops.push(told(
        "2026-11-28T17:52:00Z",
        ExplainReason::AfterAttempts,
        "the moved-from binding is dead, so its destructor never runs",
    ));
    drops.extend(trail(&[
        (
            "2026-11-28T17:45:00Z",
            Recall,
            Fail,
            false,
            "a moved-from value still runs Drop",
        ),
        (
            "2026-12-02T10:30:00Z",
            Review,
            Partial,
            false,
            "field order right, temporaries not",
        ),
    ]));
    drops.sort_by(|a, b| a.at.cmp(&b.at));
    skill(
        &mut map,
        "drops",
        "Drop order",
        Some("mem"),
        3,
        &drops,
        Some("2026-12-06"),
    );

    let borrows = trail(&[
        (
            "2026-11-24T14:00:00Z",
            Check,
            Pass,
            true,
            "one mutable borrow at a time",
        ),
        (
            "2026-11-30T16:05:00Z",
            Teachback,
            Pass,
            false,
            "taught shared vs mutable back",
        ),
    ]);
    skill(
        &mut map,
        "borrows",
        "Borrowing",
        Some("mem"),
        4,
        &borrows,
        Some("2026-12-10"),
    );

    skill(&mut map, "life", "Borrow checker", None, 3, &[], None);

    let mut lifetimes = trail(&[
        (
            "2026-11-25T11:15:00Z",
            Diagnostic,
            Fail,
            true,
            "could not say what 'a ties together",
        ),
        (
            "2026-12-03T15:40:00Z",
            Check,
            Partial,
            true,
            "elided the output lifetime",
        ),
    ]);
    lifetimes.push(told(
        "2026-12-03T15:48:00Z",
        ExplainReason::LearnerRequested,
        "showed the elision rules, then asked for the same signature cold",
    ));
    skill(
        &mut map,
        "lifetimes",
        "Lifetime elision",
        Some("life"),
        2,
        &lifetimes,
        Some("2026-12-08"),
    );

    let nll = trail(&[
        (
            "2026-11-27T13:20:00Z",
            Check,
            Pass,
            true,
            "a borrow ends at its last use",
        ),
        (
            "2026-12-05T09:15:00Z",
            Recall,
            Fail,
            false,
            "still thought it lasts the block",
        ),
    ]);
    skill(
        &mut map,
        "nll",
        "Non-lexical lifetimes",
        Some("life"),
        3,
        &nll,
        None,
    );

    map.updated = "2026-12-08T09:12:00Z".to_owned();
    map
}

/// A trail from one-line rows: when it happened, what kind of check, how it went, whether the
/// learner asked, and the tutor's note.
fn trail(rows: &[(&str, EvidenceKind, EvidenceResult, bool, &str)]) -> Vec<Evidence> {
    rows.iter()
        .map(|(at, kind, result, prompted, note)| graded(at, *kind, *result, *prompted, note))
        .collect()
}

pub fn sample_plan() -> Plan {
    let nodes = vec![
        node("diag", "What you already know", NodeState::Done, &[]),
        node(
            "moves",
            "Moves and the moved-from state",
            NodeState::Done,
            &["diag"],
        ),
        node(
            "drop",
            "Drop order by scope",
            NodeState::Current,
            &["moves"],
        ),
        node(
            "borrow",
            "Borrowing without copies",
            NodeState::Todo,
            &["moves"],
        ),
        node(
            "nll",
            "Non-lexical lifetimes",
            NodeState::Todo,
            &["drop", "borrow"],
        ),
        node("life", "Lifetime elision", NodeState::Todo, &["nll"]),
        node(
            "generics",
            "Ownership in generic code",
            NodeState::Todo,
            &["borrow", "nll"],
        ),
        node(
            "interior",
            "Interior mutability and its cost",
            NodeState::Todo,
            &["life", "generics"],
        ),
    ];
    Plan::new(nodes)
}

fn node(id: &str, label: &str, state: NodeState, deps: &[&str]) -> PlanNode {
    PlanNode {
        id: id.to_owned(),
        label: label.to_owned(),
        subskill: None,
        deps: deps.iter().map(|dep| (*dep).to_owned()).collect(),
        state,
    }
}

fn skill(
    map: &mut SkillMap,
    id: &str,
    name: &str,
    parent: Option<&str>,
    level: u8,
    evidence: &[Evidence],
    next_review: Option<&str>,
) {
    let mut subskill = larry_library::Subskill::new(id, name);
    subskill.parent = parent.map(|parent| parent.to_owned());
    subskill.level = level;
    subskill.evidence = evidence.to_vec();
    subskill.next_review = next_review.map(|day| day.to_owned());
    subskill.last_reviewed = evidence.last().map(|entry| entry.at[..10].to_owned());
    subskill.misconceptions = match id {
        "drops" => vec![
            midway(
                "A moved-from value still runs its destructor.",
                "2026-11-28T17:45:00Z",
                None,
            ),
            midway(
                "Drop order follows declaration order even for temporaries.",
                "2026-11-22T09:10:00Z",
                Some("2026-12-02T10:30:00Z"),
            ),
        ],
        "lifetimes" => vec![midway(
            "'static means the value lives forever.",
            "2026-12-03T15:40:00Z",
            None,
        )],
        _ => Vec::new(),
    };
    map.subskills.push(subskill);
}

fn midway(text: &str, at: &str, resolved: Option<&str>) -> larry_library::skillmap::Misconception {
    let mut item = larry_library::skillmap::Misconception::new(text, None);
    item.at = at.to_owned();
    item.resolved_at = resolved.map(|at| at.to_owned());
    item
}

fn graded(
    at: &str,
    kind: EvidenceKind,
    result: EvidenceResult,
    prompted: bool,
    note: &str,
) -> Evidence {
    let mut entry = Evidence::new(kind, result, prompted).with_note(note);
    entry.at = at.to_owned();
    entry
}

fn told(at: &str, reason: ExplainReason, summary: &str) -> Evidence {
    let mut entry = Evidence::told(reason, summary);
    entry.at = at.to_owned();
    entry
}

/// The map with every subskill at the target level: the mastery state's input.
pub fn at_target(map: &SkillMap) -> SkillMap {
    let mut mastered = map.clone();
    for subskill in &mut mastered.subskills {
        subskill.level = subskill.level.max(4);
        subskill.next_review = None;
    }
    mastered
}
