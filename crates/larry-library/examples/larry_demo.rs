//! A run through the whole library surface, in a sandbox under `target/larry-lib-sandbox`.
//!
//! Run it with `CARGO_TARGET_DIR=target/larry-library cargo run -p larry-library --example larry_demo`.
//! Every file it writes stays under `target/`; the repository is untouched.

use std::path::PathBuf;

use larry_library::{
    Chain, Evidence, EvidenceKind, LessonRecord, Library, Plan, PlanNode, Problem, ProblemOutcome,
    Proposition, Result, SkillMap,
};

fn main() -> Result<()> {
    let sandbox = PathBuf::from("/home/drewclaw/larry-learn/target/larry-lib-sandbox");
    if sandbox.exists() {
        std::fs::remove_dir_all(&sandbox).map_err(|e| larry_library::Error::io(&sandbox, e))?;
    }

    section("library");
    let mut library = Library::open(&sandbox)?;
    println!("root: {}", library.root().display());
    println!("subjects at open: {}", library.subjects()?.len());
    println!("profile: {}", first_line(&library.learner_profile()?));

    section("create subject");
    let mut subject = library.create_subject("Rust Ownership")?;
    println!("slug: {}", subject.slug());
    println!("dir: {}", subject.dir().display());
    println!(
        "color/icon: {} / {}",
        subject.meta().color,
        subject.meta().icon
    );
    println!("curriculum rows: {}", subject.curriculum()?.map_rows.len());
    println!("subjects now: {}", library.subjects()?.len());

    section("create objective");
    let objective = subject.create_objective(
        "Move semantics",
        "Read and write code that moves values deliberately, and explain what a move costs.",
        4,
    )?;
    println!("objective: {} ({})", objective.title(), objective.slug());
    println!("active objective: {:?}", subject.meta().active_objective);
    println!(
        "lessons/ and problems/ made: {} {}",
        objective.dir().join("lessons").is_dir(),
        objective.dir().join("problems").is_dir()
    );
    let second = subject.create_objective("Drop order", "Predict when values drop.", 3)?;
    println!("second objective: {} ({})", second.title(), second.slug());
    subject.set_active_objective(objective.slug())?;
    println!(
        "active objective is back to {:?}",
        subject.meta().active_objective
    );
    println!(
        "objectives on disk: {:?}",
        subject
            .objectives()?
            .iter()
            .map(|o| o.slug().to_owned())
            .collect::<Vec<_>>()
    );

    section("skill map init");
    let mut map = SkillMap::new(objective.title(), objective.target_level());
    map.add_subskill("moves", "Move semantics", None)?;
    map.add_subskill("borrows", "Borrowing", None)?;
    map.add_subskill("lifetimes", "Lifetimes", None)?;
    println!("subskills: {}", map.subskills.len());
    println!("target level: {}", map.target_level);

    section("refused raise (no evidence yet)");
    match map.raise("moves", 1) {
        Ok(()) => println!("raised to 1 (unexpected)"),
        Err(refusal) => println!("refused: {refusal}"),
    }

    section("evidence, then an allowed raise");
    let change = map.apply_evidence(
        "moves",
        Evidence::pass(EvidenceKind::Check, true)
            .with_note("explained the drop at the end of the block"),
    )?;
    println!("after check: level {} -> {}", change.from, change.to);
    let change = map.apply_evidence(
        "moves",
        Evidence::pass(EvidenceKind::Recall, false)
            .with_note("named the moved-from state unprompted"),
    )?;
    println!("after recall: level {} -> {}", change.from, change.to);
    match map.raise("moves", 1) {
        Ok(()) => println!("raised to {}", map.subskill("moves").map_or(0, |s| s.level)),
        Err(refusal) => println!("refused: {refusal}"),
    }
    println!(
        "next review: {:?}",
        map.subskill("moves").and_then(|s| s.next_review.clone())
    );

    section("refused raise to 5 (needs a teachback and an edge case)");
    raise_by_evidence(&mut map, "moves", 4)?;
    let mut with_one = map.clone();
    with_one.apply_evidence("moves", Evidence::pass(EvidenceKind::Teachback, false))?;
    match with_one.raise("moves", 5) {
        Ok(()) => println!("raised to 5 (unexpected)"),
        Err(refusal) => println!("refused: {refusal}"),
    }
    let mut with_edge = map.clone();
    with_edge.apply_evidence("moves", Evidence::pass(EvidenceKind::Check, false))?;
    with_edge.apply_evidence(
        "moves",
        Evidence::pass(EvidenceKind::Recall, false).edge_case(),
    )?;
    println!(
        "marked as an edge case: {}",
        with_edge
            .subskill("moves")
            .is_some_and(|s| s.evidence.iter().any(Evidence::is_edge_case))
    );
    match with_edge.raise("moves", 5) {
        Ok(()) => println!("raised to 5 (unexpected)"),
        Err(refusal) => println!("refused: {refusal}"),
    }

    section("a failed review lowers the level");
    let before = map.subskill("moves").map_or(0, |s| s.level);
    let change = map.apply_evidence(
        "moves",
        Evidence::fail(EvidenceKind::Review)
            .with_note("re-tested cold, could not explain the drop"),
    )?;
    println!(
        "review fail: level {} -> {} (was {before})",
        change.from, change.to
    );

    section("a PLAN.md §3.1 file parses unchanged");
    let spec = serde_json::json!({
        "version": 1,
        "topic": "Rust ownership",
        "target_level": 4,
        "subskills": [{
            "id": "moves",
            "name": "Move semantics",
            "parent": null,
            "level": 3,
            "evidence": [{"at": "2026-12-05T21:00:00Z", "kind": "diagnostic", "result": "partial",
                          "prompted": true, "note": "guessed zeroing", "session": "ses_01H"}],
            "last_reviewed": "2026-12-05",
            "next_review": "2026-12-08"
        }],
        "updated": "2026-12-05T21:00:00Z"
    });
    let spec_path = subject
        .objectives_dir()
        .join("drop-order")
        .join("skill-map.json");
    let spec_text = serde_json::to_string_pretty(&spec)
        .map_err(|e| larry_library::Error::json(&spec_path, e))?;
    std::fs::write(&spec_path, spec_text).map_err(|e| larry_library::Error::io(&spec_path, e))?;
    let spec_map = subject.objective("drop-order")?.skill_map()?;
    println!(
        "level {:?}, note {:?}, tags {:?}, last_level_change {:?}",
        spec_map.subskill("moves").map(|s| s.level),
        spec_map
            .subskill("moves")
            .and_then(|s| s.evidence[0].note.clone()),
        spec_map
            .subskill("moves")
            .map(|s| s.evidence[0].tags.clone()),
        spec_map
            .subskill("moves")
            .and_then(|s| s.last_level_change.clone()),
    );
    println!(
        "due on 2026-12-08: {}",
        spec_map.due_reviews("2026-12-08").len()
    );

    section("fill the map for rendering");
    raise_by_evidence(&mut map, "moves", 3)?;
    raise_by_evidence(&mut map, "borrows", 4)?;
    raise_by_evidence(&mut map, "lifetimes", 1)?;
    objective.save_skill_map(&map)?;
    let reloaded = objective.skill_map()?;
    println!(
        "reloaded levels: {:?}",
        reloaded
            .subskills
            .iter()
            .map(|s| (s.name.clone(), s.level))
            .collect::<Vec<_>>()
    );
    println!("overall: {}%", reloaded.overall_percent());
    println!(
        "due reviews today: {}",
        reloaded.due_reviews(&larry_library::date::today()).len()
    );
    println!(
        "review intervals 0-5: {:?}",
        (0..=5)
            .map(larry_library::review_interval)
            .collect::<Vec<_>>()
    );
    print!("{}", reloaded.render_ascii());

    section("plan");
    let mut plan = Plan::new(vec![
        PlanNode::new("ownership", "What ownership means").for_subskill("moves"),
        PlanNode::new("moves", "Move semantics in practice")
            .after("ownership")
            .for_subskill("moves"),
        PlanNode::new("borrows", "Borrow instead of move")
            .after("moves")
            .for_subskill("borrows"),
    ]);
    plan.validate()?;
    println!("order: {:?}", plan.topological_order()?);
    println!(
        "current: {:?}",
        plan.current().map(|node| node.label.clone())
    );
    objective.save_plan(&plan)?;
    plan.advance("ownership")?;
    objective.save_plan(&plan)?;
    println!(
        "after advancing ownership, current: {:?}",
        plan.current().map(|node| node.label.clone())
    );
    let mut broken = plan.clone();
    broken.nodes[0].deps = vec!["borrows".to_owned()];
    match broken.validate() {
        Ok(()) => println!("cycle accepted (unexpected)"),
        Err(error) => println!("{error}"),
    }
    let mut missing = plan.clone();
    missing.nodes[0].deps = vec!["ghost".to_owned()];
    match missing.validate() {
        Ok(()) => println!("missing dep accepted (unexpected)"),
        Err(error) => println!("{error}"),
    }
    println!(
        "reloaded current: {:?}",
        objective.plan()?.current().map(|node| node.label.clone())
    );
    println!("mermaid:\n{}", objective.plan()?.render_mermaid());

    section("sources");
    std::fs::write(
        subject.dir().join("sources/catalog.md"),
        "# Source catalog\n\n| Source | Locator | Notes |\n| --- | --- | --- |\n| Rust Book ch.4 | sources/rust-book.md | chapter 4 only |\n",
    )
    .map_err(|e| larry_library::Error::io(subject.dir().join("sources/catalog.md"), e))?;
    let sources = subject.sources()?;
    println!("catalog header: {:?}", sources.header);
    println!("catalog rows: {}", sources.rows.len());
    println!("index.md present: {}", !sources.index.is_empty());

    section("knowledge graph");
    let added = subject.append_propositions(&[
        Proposition::new(
            "prop_moves",
            "A move transfers ownership and leaves the source unusable.",
        )
        .from_source("sources/rust-book.md#ch4"),
        Proposition::new(
            "prop_borrow",
            "A shared borrow forbids a move for its lifetime.",
        )
        .from_source("sources/rust-book.md#ch4"),
    ])?;
    let deduped = subject.append_propositions(&[Proposition::new(
        "prop_moves",
        "A move transfers ownership and leaves the source unusable.",
    )])?;
    let chains = subject.append_chains(&[
        Chain::new("chain_move_borrow", "prop_borrow").with_premise("prop_moves")
    ])?;
    let graph = subject.graph()?;
    println!("added {added} propositions, {deduped} on the duplicate batch, {chains} chains");
    println!(
        "graph: {} propositions, {} chains, {} skipped",
        graph.propositions.len(),
        graph.chains.len(),
        graph.skipped
    );
    let journal = subject.dir().join("graph/propositions.jsonl");
    let mut text = std::fs::read_to_string(&journal).unwrap_or_default();
    text.push_str("{ this line is not json\n");
    std::fs::write(&journal, &text).map_err(|e| larry_library::Error::io(&journal, e))?;
    let dirty = subject.graph()?;
    println!(
        "after one corrupt line: {} propositions, {} skipped",
        dirty.propositions.len(),
        dirty.skipped
    );
    println!(
        "appending past the corrupt line still dedupes: {} added",
        subject.append_propositions(&[Proposition::new("prop_moves", "duplicate")])?
    );

    section("sessions");
    subject.append_session_event_titled(
        "ses_demo1",
        "Move semantics, lesson 1",
        serde_json::json!({"type": "update", "kind": "turn", "text": "what happens to x after y = x?"}),
    )?;
    subject.append_session_event_titled(
        "ses_demo1",
        "Move semantics, lesson 1",
        serde_json::json!({"type": "update", "kind": "turn", "text": "it moved, so x is uninitialised"}),
    )?;
    subject.append_session_event_titled(
        "ses_demo2",
        "Lifetimes, lesson 1",
        serde_json::json!({"type": "update", "kind": "turn", "text": "placeholder"}),
    )?;
    subject.append_session_event(
        "ses_demo3",
        serde_json::json!({"type": "update", "kind": "turn", "text": "named by its id only"}),
    )?;
    for session in subject.sessions()? {
        println!(
            "{} · {} · {} events · updated {}",
            session.id, session.title, session.events, session.updated
        );
    }

    section("lessons");
    let mut lesson = LessonRecord::new("Move semantics");
    lesson
        .taught
        .push("a move transfers ownership; the source is unusable afterwards".to_owned());
    lesson
        .evidence
        .push("moves: pass check (prompted), pass recall (unprompted)".to_owned());
    lesson
        .misconceptions
        .push("expected the moved-from value to be zeroed".to_owned());
    lesson.next.push("re-test drop order cold".to_owned());
    objective.save_lesson(&lesson)?;
    let lessons = objective.lessons()?;
    println!(
        "lessons: {} ({}..)",
        lessons.len(),
        lessons
            .first()
            .map(LessonRecord::file_name)
            .unwrap_or_default()
    );
    println!(
        "index.md:\n{}",
        std::fs::read_to_string(objective.dir().join("lessons/index.md")).unwrap_or_default()
    );

    section("problems");
    let problem = Problem::new(
        "p_moves_1",
        "Predict what this prints, then explain the move.",
        "prints 1\n2",
    )
    .for_subskill("moves");
    objective.save_problem(&problem)?;
    println!(
        "pending: {}",
        objective
            .problems()?
            .iter()
            .filter(|p| p.is_pending())
            .count()
    );
    let concluded = objective.conclude_problem(
        "p_moves_1",
        ProblemOutcome::Partial,
        Some("right output, wrong reason"),
    )?;
    println!(
        "concluded {} as {} at {:?}",
        concluded.id,
        concluded.outcome.as_str(),
        concluded.concluded
    );

    section("fingerprint");
    let before = subject.fingerprint();
    subject.append_session_event_titled(
        "ses_demo2",
        "Lifetimes, lesson 1",
        serde_json::json!({"type": "update", "kind": "turn", "text": "another"}),
    )?;
    let after = subject.fingerprint();
    println!("before {before} after {after} changed {}", before != after);

    section("reorder, rename, archive");
    let other = library.create_subject("Borrowing Deep Dive")?;
    println!(
        "subjects in order: {:?}",
        library
            .subjects()?
            .iter()
            .map(|s| s.slug().to_owned())
            .collect::<Vec<_>>()
    );
    library.reorder_subjects(&[other.slug().to_owned(), subject.slug().to_owned()])?;
    println!(
        "after reorder: {:?}",
        library
            .subjects()?
            .iter()
            .map(|s| s.slug().to_owned())
            .collect::<Vec<_>>()
    );
    let renamed = library.rename_subject(other.slug(), "Borrowing, in depth")?;
    println!(
        "renamed: {} keeps its directory {}",
        renamed.title(),
        renamed.slug()
    );
    let archived = library.archive_subject(other.slug())?;
    println!("archived to {}", archived.display());
    println!(
        "still on disk: {} · subjects now {:?}",
        archived.join("subject.json").exists(),
        library
            .subjects()?
            .iter()
            .map(|s| s.slug().to_owned())
            .collect::<Vec<_>>()
    );

    section("done");
    println!("every file written under {}", sandbox.display());
    Ok(())
}

/// Two fresh passes then a raise, repeated until the subskill reaches `to`: what a tutor does over
/// several lessons, done in one turn to fill the map.
fn raise_by_evidence(map: &mut SkillMap, id: &str, to: u8) -> Result<()> {
    loop {
        let level = map.subskill(id).map_or(0, |subskill| subskill.level);
        if level >= to {
            return Ok(());
        }
        map.apply_evidence(id, Evidence::pass(EvidenceKind::Check, true))?;
        map.apply_evidence(id, Evidence::pass(EvidenceKind::Recall, false))?;
        if let Err(refusal) = map.raise(id, level + 1) {
            println!("raise {id} to {} refused: {refusal}", level + 1);
        }
    }
}

fn section(name: &str) {
    println!("\n== {name} ==");
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}
