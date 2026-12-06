//! VISION P2 smoke run: the FSRS memory state over three weeks of evidence (worker M).
//!
//! Not a test: it builds one objective, replays a realistic three-week trail across three
//! subskills (placement, a lesson with a telling and a reveal, spaced reviews, one failed review)
//! and prints every subskill's level, memory and due date after each sitting, then the review queue.
//! Level and memory move independently: the level is what the learner demonstrated, the memory is
//! whether they would still recall it, and only a failed `review` moves the level down.
//!
//! `cargo run -p larry-library --example memory_demo`

use larry_library::evidence::ExplainReason;
use larry_library::{Evidence, EvidenceResult, Move, Result, SkillMap, Subskill, memory};

/// The instant the demo asks the review queue for its work.
const NOW: &str = "2026-01-30T09:00:00Z";

fn main() -> Result<()> {
    let mut map = SkillMap::new("Rust ownership", 4);
    map.add_subskill("moves", "Move semantics", None)?;
    map.add_subskill("borrows", "Borrowing", None)?;
    map.add_subskill("traits", "Trait bounds", None)?;
    // The levels a tutor would have raised through `can_raise` before week one; set here so the
    // memory print is not mistaken for a raise.
    set_level(&mut map, "moves", 3);
    set_level(&mut map, "borrows", 2);
    set_level(&mut map, "traits", 1);

    sitting(
        &mut map,
        "week 1 · the placement, before anything is taught",
        "2026-01-05T09:00:00Z",
        &[
            (
                "moves",
                graded("q2", Move::Diagnostic, EvidenceResult::Pass)
                    .session("ses_0105")
                    .at("2026-01-05T09:04:00Z"),
            ),
            (
                "borrows",
                graded("q3", Move::Diagnostic, EvidenceResult::Partial)
                    .session("ses_0105")
                    .at("2026-01-05T09:12:00Z"),
            ),
            (
                "traits",
                graded("q4", Move::Diagnostic, EvidenceResult::Fail)
                    .session("ses_0105")
                    .at("2026-01-05T09:20:00Z"),
            ),
        ],
    )?;

    sitting(
        &mut map,
        "week 1 · the lesson: a telling, a reveal, and two answers in one sitting",
        "2026-01-07T18:00:00Z",
        &[
            // A prediction is asked before the material is taught; the first one on a subskill is
            // that pre-teaching probe. Three graded answers land on `moves` in this sitting, but a
            // sitting is one day of memory: the first rated answer moves the card and the rest
            // fold away (`memory::replay`'s one-sitting rule).
            (
                "moves",
                graded("q5", Move::Predict, EvidenceResult::Pass)
                    .session("ses_0107")
                    .at("2026-01-07T18:05:00Z"),
            ),
            (
                "moves",
                graded("q6", Move::Apply, EvidenceResult::Pass)
                    .session("ses_0107")
                    .at("2026-01-07T18:11:00Z"),
            ),
            (
                "moves",
                graded("q7", Move::Challenge, EvidenceResult::Pass)
                    .defended()
                    .session("ses_0107")
                    .at("2026-01-07T18:17:00Z"),
            ),
            (
                "borrows",
                told(ExplainReason::AfterAttempts)
                    .session("ses_0107")
                    .at("2026-01-07T18:20:00Z"),
            ),
            (
                "borrows",
                graded("q8", Move::ExplainWhy, EvidenceResult::Pass)
                    .prompted()
                    .session("ses_0107")
                    .at("2026-01-07T18:26:00Z"),
            ),
            // *Just tell me* is a telling, not a retrieval: it rates nothing and leaves the memory
            // where it was; the re-test that follows it is what moves the card.
            (
                "traits",
                told(ExplainReason::LearnerRequested)
                    .session("ses_0107")
                    .at("2026-01-07T18:40:00Z"),
            ),
        ],
    )?;

    sitting(
        &mut map,
        "week 2 · an unannounced spaced review",
        "2026-01-12T18:30:00Z",
        &[
            (
                "moves",
                graded("q9", Move::Recall, EvidenceResult::Pass)
                    .session("ses_0112")
                    .at("2026-01-12T18:34:00Z"),
            ),
            (
                "borrows",
                graded("q10", Move::Challenge, EvidenceResult::Pass)
                    .defended()
                    .session("ses_0112")
                    .at("2026-01-12T18:41:00Z"),
            ),
            (
                "traits",
                graded("q11", Move::Teachback, EvidenceResult::Pass)
                    .prompted()
                    .session("ses_0112")
                    .at("2026-01-12T18:52:00Z"),
            ),
        ],
    )?;

    sitting(
        &mut map,
        "week 3 · a failed review costs a level; memory says when it comes back",
        "2026-01-19T19:00:00Z",
        &[
            (
                "moves",
                graded("q12", Move::Review, EvidenceResult::Fail)
                    .session("ses_0119")
                    .at("2026-01-19T19:03:00Z"),
            ),
            (
                "borrows",
                graded("q13", Move::Review, EvidenceResult::Pass)
                    .session("ses_0119")
                    .at("2026-01-19T19:10:00Z"),
            ),
            (
                "traits",
                graded("q14", Move::Recall, EvidenceResult::Pass)
                    .prompted()
                    .session("ses_0119")
                    .at("2026-01-19T19:18:00Z"),
            ),
        ],
    )?;

    let now_secs = memory::instant(NOW).unwrap_or(0);
    section(&format!("the review queue at {NOW}, most overdue first"));
    for subskill in map.due(NOW) {
        let overdue = subskill
            .memory
            .as_ref()
            .and_then(|memory| memory.due_secs())
            .map_or(0, |due| (now_secs - due) / memory::SECS_PER_DAY);
        println!(
            "  {:<8} due {} · {overdue} day(s) overdue · recall now {:.2}",
            subskill.id,
            subskill
                .memory
                .as_ref()
                .map_or("-".to_owned(), |memory| memory.due.clone()),
            subskill.retrievability(NOW)
        );
    }
    for subskill in &map.subskills {
        println!(
            "  {:<8} legacy projection: last_reviewed {:?} next_review {:?}",
            subskill.id, subskill.last_reviewed, subskill.next_review
        );
    }

    section("the stored memory is a cache of the trail");
    if let Some(subskill) = map.subskill("moves") {
        println!(
            "  replay(moves) == stored memory: {}",
            memory::replay(&subskill.evidence) == subskill.memory
        );
        println!(
            "  stored: {}",
            subskill
                .memory
                .as_ref()
                .and_then(|memory| serde_json::to_string(memory).ok())
                .unwrap_or_else(|| "none".to_owned())
        );
    }

    section("a skill-map.json written before the memory model");
    let legacy = r#"{
        "version": 1,
        "topic": "Rust ownership",
        "target_level": 4,
        "subskills": [{
            "id": "borrows",
            "name": "Borrowing",
            "level": 2,
            "evidence": [{"at": "2026-01-07T18:26:00Z", "kind": "check", "result": "pass", "prompted": true}],
            "last_reviewed": "2026-01-07",
            "next_review": "2026-01-11"
        }],
        "updated": "2026-01-07T18:26:00Z"
    }"#;
    let parsed: SkillMap = serde_json::from_str(legacy)
        .map_err(|error| larry_library::Error::json("demo/skill-map.json", error))?;
    let borrows = parsed.subskill("borrows");
    println!(
        "  parses unchanged · memory on disk {:?}",
        borrows.and_then(|subskill| subskill.memory.clone())
    );
    let due: Vec<&str> = parsed
        .due("2026-01-12")
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    println!("  due by its own next_review day: {due:?}");
    println!(
        "  memory recomputed from its evidence: {:?}",
        borrows.and_then(|subskill| memory::replay(&subskill.evidence))
    );
    Ok(())
}

/// Run one sitting: record its answers, then print every subskill's level and memory.
fn sitting(map: &mut SkillMap, label: &str, now: &str, steps: &[(&str, Entry)]) -> Result<()> {
    section(label);
    for (subskill, entry) in steps {
        let change = map.apply_evidence(subskill, entry.evidence.clone())?;
        let lowered = if change.from != change.to {
            format!(" · level {} -> {}", change.from, change.to)
        } else {
            String::new()
        };
        println!("  {subskill:<8} {}{lowered}", entry.label);
    }
    for subskill in &map.subskills {
        println!("  {:<8} {}", subskill.id, state_line(subskill, now));
    }
    Ok(())
}

/// Level, card state, stability and difficulty, counters, due date, and recall at `now`.
fn state_line(subskill: &Subskill, now: &str) -> String {
    let Some(memory) = &subskill.memory else {
        return format!("level {} · no memory yet (nothing graded)", subskill.level);
    };
    format!(
        "level {} · {:<10} S {:>5.1}d D {:.2} · reps {} lapses {} · due {} · recall {:.2}",
        subskill.level,
        memory.state.as_str(),
        memory.stability,
        memory.difficulty,
        memory.reps,
        memory.lapses,
        memory.due,
        subskill.retrievability(now)
    )
}

fn set_level(map: &mut SkillMap, id: &str, level: u8) {
    if let Some(subskill) = map.subskill_mut(id) {
        subskill.level = level;
    }
}

fn section(title: &str) {
    println!("\n== {title} ==");
}

/// One recorded answer, plus the line that describes it.
struct Entry {
    evidence: Evidence,
    label: String,
}

impl Entry {
    fn session(mut self, session: &str) -> Self {
        self.evidence = self.evidence.with_session(session);
        self.label.push_str(&format!(" [{session}]"));
        self
    }

    fn at(mut self, when: &str) -> Self {
        self.evidence.at = when.to_owned();
        self
    }

    fn prompted(mut self) -> Self {
        self.evidence.prompted = true;
        self.label.push_str(" (prompted)");
        self
    }

    fn defended(mut self) -> Self {
        self.evidence = self.evidence.with_tag("challenge_defended");
        self.label.push_str(" (survived the push)");
        self
    }
}

/// A graded answer to a question of `r#move`, as `learn_grade` records it.
fn graded(question: &str, r#move: Move, result: EvidenceResult) -> Entry {
    Entry {
        evidence: Evidence::new(r#move.evidence_kind(), result, false)
            .with_question(question, 0, r#move),
        label: format!("{} {} ({question})", r#move.as_str(), result.as_str()),
    }
}

/// A telling, with the reveal marked the way `record_told` marks it.
fn told(reason: ExplainReason) -> Entry {
    let revealed = reason == ExplainReason::LearnerRequested;
    let mut evidence = Evidence::told(reason, "a short assertion, then back to questions");
    if revealed {
        evidence = evidence.revealed();
    }
    Entry {
        evidence,
        label: format!(
            "told ({}){}",
            reason.as_str(),
            if revealed { " — Just tell me" } else { "" }
        ),
    }
}
