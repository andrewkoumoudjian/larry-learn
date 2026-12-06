//! A run through the whole library surface, in a sandbox under `target/larry-lib-sandbox`.
//!
//! Run it with `CARGO_TARGET_DIR=target/larry-library cargo run -p larry-library --example larry_demo`.
//! Every file it writes stays under `target/`; the repository is untouched.

// The example is a single-file crate root, so its module needs its directory spelled out.
#[path = "larry_demo/transcript.rs"]
mod transcript;

use std::path::PathBuf;

use larry_library::{
    Answer, AskKind, AskOutcome, Chain, ChoiceOption, Evidence, EvidenceKind, EvidenceResult,
    ExplainReason, GradeOutcome, LessonRecord, Library, Move, Phase, PhaseEffect, PhaseEvent, Plan,
    PlanNode, Problem, ProblemOutcome, Proposition, Question, Result, SkillMap, step,
};

fn main() -> Result<()> {
    let sandbox = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/larry-lib-sandbox"));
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
    let mut objective = subject.create_objective(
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

    section("a failed review lowers the level");
    raise_by_evidence(&mut map, "moves", 4)?;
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
    let mut reloaded = objective.skill_map()?;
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
    let legacy_intervals = (0..=5)
        .map(larry_library::review_interval)
        .collect::<Vec<_>>();
    println!("review intervals 0-5 (legacy fallback): {legacy_intervals:?}");
    print!("{}", reloaded.render_ascii());

    section("shared question types and the learner-safe view");
    let question = Question::new(
        "q_choice_1",
        map.next_seq(),
        "moves",
        Move::FindFlaw,
        AskKind::Choice,
        "Which line moves x and leaves it unusable?",
    )
    .with_options(vec![
        ChoiceOption::new("a", "let y = x;"),
        ChoiceOption::new("b", "let y = &x;"),
        ChoiceOption::new("c", "let y = x.clone();"),
        ChoiceOption::new("d", "drop(x);"),
    ])
    .with_correct(vec!["a".to_owned()])
    .with_reference_answer("let y = x; moves, so x is unusable afterwards")
    .with_rubric("names the move and the moved-from state");
    let view = question.view();
    let json = serde_json::to_string(&view).unwrap_or_default();
    let leaks = ["subskill", "correct", "reference", "rubric"].map(|key| json.contains(key));
    println!(
        "label {:?} · kind {} · leaks {leaks:?}",
        view.label,
        view.kind.as_str()
    );
    let wire: Vec<&str> = question.options.iter().map(|o| o.id.as_str()).collect();
    let dock: Vec<&str> = view.options.iter().map(|o| o.id.as_str()).collect();
    let again: Vec<String> = question
        .view()
        .options
        .iter()
        .map(|o| o.id.clone())
        .collect();
    println!("wire {wire:?} · dock {dock:?} · stable: {}", dock == again);
    let results = ["a", "b", "a b"].map(|ids| {
        let chosen: Vec<String> = ids.split(' ').map(str::to_owned).collect();
        let answer = Answer::new(&question.question_id).with_selected(chosen);
        question.auto_result(&answer).map(EvidenceResult::as_str)
    });
    println!("auto_result for a, b, a b: {results:?}");
    let label = |r#move: Move| r#move.learner_label();
    println!(
        "labels: predict {:?} find_flaw {:?} teachback {:?}",
        label(Move::Predict),
        label(Move::FindFlaw),
        label(Move::Teachback)
    );
    println!(
        "        apply {:?} review {:?} recall {:?}",
        label(Move::Apply),
        label(Move::Review),
        label(Move::Recall)
    );
    let missed = AskOutcome::new(&question, Answer::new(&question.question_id), None, 2);
    println!(
        "outcome: misses {} · may_explain {}",
        missed.misses_in_a_row, missed.may_explain
    );

    section("raise refused: the same question twice is one check");
    let mut rules = SkillMap::new("Move semantics", 4);
    rules.add_subskill("moves", "Move semantics", None)?;
    rules.add_subskill("borrows", "Borrowing", None)?;
    let same = asked(rules.next_seq(), "q_same", "moves", Move::ExplainWhy);
    rules.record_grade(&same, EvidenceResult::Pass, None, None, Some("ses_1"))?;
    rules.record_grade(&same, EvidenceResult::Pass, None, None, Some("ses_1"))?;
    println!(
        "2 passes, 1 distinct question id -> {}",
        raise(&mut rules, "moves", 1)
    );

    section("raise refused: a recall right after a told");
    let told = rules.next_seq();
    rules.record_told(
        "moves",
        ExplainReason::Underivable,
        "a move transfers ownership",
        None,
        told,
    )?;
    graded(
        &mut rules,
        "moves",
        Move::Recall,
        "q_after_told_1",
        EvidenceResult::Pass,
    )?;
    graded(
        &mut rules,
        "moves",
        Move::ExplainWhy,
        "q_after_told_2",
        EvidenceResult::Pass,
    )?;
    println!(
        "2 distinct passes, both <= 2 questions after the telling -> {}",
        raise(&mut rules, "moves", 1)
    );

    section("allowed after two other questions");
    for index in 0..2 {
        let id = format!("q_spacer_{index}");
        graded(
            &mut rules,
            "borrows",
            Move::Apply,
            &id,
            EvidenceResult::Partial,
        )?;
    }
    let cold = graded(
        &mut rules,
        "moves",
        Move::Recall,
        "q_cold",
        EvidenceResult::Pass,
    )?;
    println!(
        "q_cold at seq {:?} · prompted computed {}",
        cold.evidence.seq, cold.evidence.prompted
    );
    println!("{}", raise(&mut rules, "moves", 1));

    section("level 5: a teach-back and a defended challenge");
    raise_by_evidence(&mut rules, "moves", 4)?;
    println!("without either: {}", raise(&mut rules, "moves", 5));
    let teachback = graded(
        &mut rules,
        "moves",
        Move::Teachback,
        "q_teach",
        EvidenceResult::Pass,
    )?;
    let defended = graded(
        &mut rules,
        "moves",
        Move::Challenge,
        "q_challenge",
        EvidenceResult::Pass,
    )?;
    println!(
        "tags {:?} · {:?}",
        teachback.evidence.tags, defended.evidence.tags
    );
    println!(
        "prompted computed {} · {}",
        teachback.evidence.prompted, defended.evidence.prompted
    );
    println!("with both: {}", raise(&mut rules, "moves", 5));
    let legacy_edge = Evidence::pass(EvidenceKind::Recall, false).edge_case();
    println!(
        "a legacy edge_case entry still counts: {}",
        legacy_edge.is_edge_case()
    );

    section("a failed check logs the misconception");
    let seq = reloaded.next_seq();
    let drop_check = reloaded.record_grade(
        &asked(seq, "q_drop", "lifetimes", Move::ExplainWhy),
        EvidenceResult::Fail,
        Some("said the borrow outlives the block"),
        Some("thought a borrow keeps its owner alive"),
        Some("ses_demo"),
    )?;
    let (from, to) = (drop_check.level_change.from, drop_check.level_change.to);
    let streak = reloaded.misses_in_a_row("lifetimes");
    println!("level {from} -> {to} · misses in a row {streak}");
    let logged = reloaded
        .subskill("lifetimes")
        .map(|s| s.misconceptions.clone())
        .unwrap_or_default();
    println!(
        "misconceptions: {:?}",
        logged
            .iter()
            .map(|one| (&one.text, one.is_open()))
            .collect::<Vec<_>>()
    );

    section("phase: the diagnostic refuses until 3 graded answers");
    let mut phase = objective.phase();
    let opens = refusal(&mut phase, PhaseEvent::FinishDiagnostic, &reloaded);
    println!("starts in {} · refused: {opens}", phase.badge());
    let mut placed = reloaded.clone();
    for (index, subskill) in ["moves", "borrows", "lifetimes"].iter().enumerate() {
        let id = format!("q_diag_{index}");
        graded(
            &mut placed,
            subskill,
            Move::Diagnostic,
            &id,
            EvidenceResult::Partial,
        )?;
    }
    let mut phase = Phase::Diagnosing;
    let effects = advance(&mut phase, PhaseEvent::FinishDiagnostic, &placed)?;
    println!("Diagnosing -> {} · {effects:?}", phase.badge());

    section("phase: the assessment refuses while subskills are below target");
    let run = PhaseEvent::StartAssessment {
        run_id: "run_1".to_owned(),
    };
    println!("refused: {}", refusal(&mut phase, run, &placed));

    section("phase: a failed run lowers every unchecked subskill");
    let mut closing = placed.clone();
    raise_by_evidence(&mut closing, "moves", 4)?;
    raise_by_evidence(&mut closing, "lifetimes", 4)?;
    let mut phase = Phase::Learning;
    start(&mut phase, "run_1", &closing)?;
    let effects = advance(&mut phase, PhaseEvent::FinishAssessment, &closing)?;
    let failed = effects.iter().find(|effect| {
        matches!(
            effect,
            PhaseEffect::AssessmentFailed {
                integrative: false,
                ..
            }
        )
    });
    println!(
        "back to {} · lowered {:?} · {failed:?}",
        phase.badge(),
        lower(&mut closing, &effects)
    );

    section("phase: a full run, then mastered, reviewing, paused");
    let mut passing = closing.clone();
    raise_by_evidence(&mut passing, "moves", 4)?;
    raise_by_evidence(&mut passing, "borrows", 4)?;
    raise_by_evidence(&mut passing, "lifetimes", 4)?;
    let mut phase = Phase::Learning;
    start(&mut phase, "run_2", &passing)?;
    for subskill in ["moves", "borrows", "lifetimes"] {
        let id = format!("q_assess_{subskill}");
        graded(
            &mut passing,
            subskill,
            Move::Assessment,
            &id,
            EvidenceResult::Pass,
        )?;
    }
    graded(
        &mut passing,
        "moves",
        Move::Integrative,
        "q_integrative",
        EvidenceResult::Pass,
    )?;
    let effects = advance(&mut phase, PhaseEvent::FinishAssessment, &passing)?;
    println!("Assessing -> {} · {effects:?}", phase.badge());
    section("save state: before the run, then export and import");
    objective.save_skill_map(&placed)?;
    objective.set_phase(Phase::Learning)?;
    println!(
        "a map still short of target:\n{}",
        objective.export_state()?
    );
    objective.save_skill_map(&passing)?;
    objective.set_phase(phase.clone())?;
    let block = objective.export_state()?;
    print!("{block}");
    let mut reopened = subject.objective(objective.slug())?;
    let imported = reopened.import_state(&block)?;
    let levels: Vec<(String, u8)> = imported
        .map
        .subskills
        .iter()
        .map(|s| (s.id.clone(), s.level))
        .collect();
    println!(
        "imported {:?} · target {} · phase {:?}",
        imported.topic,
        imported.target_level,
        imported.phase.as_ref().map(Phase::badge)
    );
    println!(
        "levels {levels:?} · {} misconceptions",
        imported.misconceptions
    );
    let mut restored = reopened.skill_map()?;
    let next = restored.subskill("moves").map_or(1, |s| s.level + 1);
    println!("{}", raise(&mut restored, "moves", next));

    for (event, name) in [
        (PhaseEvent::ReviewFailed, "review fail"),
        (PhaseEvent::ReviewsSettled, "settled"),
    ] {
        let effects = advance(&mut phase, event, &passing)?;
        println!("{name} -> {} · {effects:?}", phase.badge());
    }
    advance(&mut phase, PhaseEvent::Pause, &passing)?;
    println!("Paused · previous {:?}", phase.previous().map(Phase::badge));
    let effects = advance(&mut phase, PhaseEvent::Resume, &passing)?;
    println!("resumed in {} · {effects:?}", phase.badge());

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
    transcript::session_turn(
        &subject,
        "ses_demo1",
        "Move semantics, lesson 1",
        "what happens to x after y = x?",
    )?;
    transcript::session_turn(
        &subject,
        "ses_demo1",
        "Move semantics, lesson 1",
        "it moved, so x is uninitialised",
    )?;
    transcript::session_turn(&subject, "ses_demo2", "Lifetimes, lesson 1", "placeholder")?;
    transcript::session_turn(&subject, "ses_demo3", "ses_demo3", "named by its id only")?;
    for session in subject.sessions()? {
        println!(
            "{} · {} · {} events · {} · created {} · updated {}",
            session.id, session.title, session.events, session.agent, session.created, session.updated
        );
    }
    let transcript = subject.session_path("ses_demo1");
    println!(
        "the transcript's first line: {}",
        first_line(&std::fs::read_to_string(&transcript).unwrap_or_default())
    );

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
    transcript::session_turn(&subject, "ses_demo2", "Lifetimes, lesson 1", "another")?;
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

/// A free-recall question with its answer committed before the learner sees it.
fn asked(seq: u64, question_id: &str, subskill: &str, r#move: Move) -> Question {
    let prompt = "Explain what happens here, and why.";
    Question::new(question_id, seq, subskill, r#move, AskKind::Free, prompt)
        .with_reference_answer("the value is moved; the source is unusable afterwards")
        .with_rubric("names the move, the moved-from state and the drop point")
}

/// Take the next question number, then grade it: what `learn_ask` plus `learn_grade` do.
fn graded(
    map: &mut SkillMap,
    subskill: &str,
    r#move: Move,
    question_id: &str,
    result: EvidenceResult,
) -> Result<GradeOutcome> {
    let question = asked(map.next_seq(), question_id, subskill, r#move);
    map.record_grade(&question, result, None, None, Some("ses_demo"))
}

/// Run a phase event, turning its refusal into the demo's error.
fn advance(phase: &mut Phase, event: PhaseEvent, map: &SkillMap) -> Result<Vec<PhaseEffect>> {
    step(phase, event, map).map_err(|refusal| larry_library::Error::Invalid(refusal.to_string()))
}

/// Run a phase event only to show what it refused with.
fn refusal(phase: &mut Phase, event: PhaseEvent, map: &SkillMap) -> String {
    match step(phase, event, map) {
        Ok(effects) => format!("accepted (unexpected): {effects:?}"),
        Err(refusal) => refusal.to_string(),
    }
}

fn start(phase: &mut Phase, run_id: &str, map: &SkillMap) -> Result<Vec<PhaseEffect>> {
    let event = PhaseEvent::StartAssessment {
        run_id: run_id.to_owned(),
    };
    advance(phase, event, map)
}

/// Try a raise and describe what happened: the demo shows refusals, not just successes.
fn raise(map: &mut SkillMap, subskill: &str, to: u8) -> String {
    match map.raise(subskill, to) {
        Ok(()) => format!("raised {subskill} to {to}"),
        Err(refusal) => format!("refused: {refusal}"),
    }
}

/// Apply the lowerings a phase step asked for, and describe them.
fn lower(map: &mut SkillMap, effects: &[PhaseEffect]) -> Vec<String> {
    let mut lowered = Vec::new();
    for effect in effects {
        if let PhaseEffect::LowerLevel { subskill, from, to } = effect {
            if let Some(found) = map.subskill_mut(subskill) {
                found.level = found.level.min(*to);
            }
            lowered.push(format!("{subskill} {from}->{to}"));
        }
    }
    lowered
}

fn section(name: &str) {
    println!("\n== {name} ==");
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}
