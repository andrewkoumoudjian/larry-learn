//! The two subjects of the sample library, and the trails that put their subskills at the levels a
//! UI wants to draw: one objective mid-way through `Learning`, one still `Diagnosing`, and one in
//! `Reviewing` after it reached `Mastered`.

use larry_library::course::{
    Course, CourseMethod, Deadline, DeadlineKind, ProviderModel, QuizStyle, Roles, SubjectProfile,
    save_course_methods_at,
};
use larry_library::{
    CodeMode, Error, EvidenceResult, ExplainReason, Library, Move, NodeState, ObjectiveStatus,
    Phase, PhaseEvent, Plan, PlanNode, ProblemOutcome, Result, SkillMap, Subject, step_at,
};

use super::{
    LA_OBJECTIVE, Log, RUST_OBJECTIVE, Story, TODAY_DAY, lesson, markdown, problem, save_graph,
    save_lessons, save_problems, write_curriculum, write_sources,
};
use crate::sessions;

/// Subject 1: a MATH 221-style course.
pub fn linear_algebra(library: &mut Library, story: &Story) -> Result<Subject> {
    println!("\n== Linear Algebra ==");
    let mut subject = library.create_subject_at("Linear Algebra", &story.at(0, 9, 0))?;
    subject.set_color("blue")?;
    subject.set_icon("sigma")?;
    subject.set_course(Some(la_course(story)))?;
    write_curriculum(&subject, markdown::la_curriculum())?;
    save_course_methods_at(
        subject.dir(),
        &[
            CourseMethod {
                subskill: "basis".to_owned(),
                route: "spanning set first, then strip it to a minimal one".to_owned(),
                notation: Some("column vectors, spans as span{v1, v2}".to_owned()),
                source: Some("math221-syllabus.md §2.3".to_owned()),
            },
            CourseMethod {
                subskill: "rank-nullity".to_owned(),
                route: "pivots first, theorem second; never state it before the row reduction"
                    .to_owned(),
                notation: Some("rank A, nullity A".to_owned()),
                source: Some("lay-5e-ch4 §4.6".to_owned()),
            },
        ],
        &story.at(21, 17, 40),
    )?;
    write_sources(&subject, true)?;
    basis_objective(&mut subject, story)?;
    eigen_objective(&mut subject, story)?;
    subject.set_active_objective(LA_OBJECTIVE)?;
    Ok(subject)
}

/// Subject 2: Rust ownership, in `Reviewing` after it reached `Mastered`.
pub fn rust_ownership(library: &mut Library, story: &Story) -> Result<Subject> {
    println!("\n== Rust ownership & borrowing ==");
    let mut subject = library.create_subject_at("Rust ownership & borrowing", &story.at(0, 9, 0))?;
    subject.set_color("violet")?;
    subject.set_icon("code")?;
    subject.set_course(Some(rust_course(story)))?;
    write_curriculum(&subject, markdown::rust_curriculum())?;
    write_sources(&subject, false)?;
    rust_objective(&mut subject, story)?;
    Ok(subject)
}

/// Objective 1 of Linear Algebra: seven subskills over levels 0-4, with a telling, a spaced re-test,
/// a failed review and two misconceptions.
fn basis_objective(subject: &mut Subject, story: &Story) -> Result<()> {
    let mut objective = subject.create_objective_at(
        "Span, independence, and basis",
        "Decide whether a set spans, is independent, or is a basis, and say why — without pattern-matching the definition.",
        4,
        &story.at(0, 9, 20),
    )?;
    objective.set_unit(Some("Unit 2 — Vector spaces"))?;
    let mut map = SkillMap::new("Span, independence, and basis", 4);
    for (id, name, level) in [
        ("span", "Span", 1),
        ("independence", "Linear independence", 1),
        ("basis", "Basis", 0),
        ("dimension", "Dimension", 0),
        ("rank-nullity", "Rank-nullity", 0),
        ("coordinates", "Coordinates", 0),
        ("change-of-basis", "Change of basis", 0),
    ] {
        // A starting level comes from placement, not from a raise (SOCRATIC.md §3.1).
        map.add_subskill(id, name, None)?.level = level;
    }

    let diagnostic = "ses_01j8v01lad1ag";
    let lesson_id = "ses_01j8v02lad2ba";
    let sitting = "ses_01j9m4q7b3k2c8xr5d6nvw0t";
    let review = "ses_01j9w30lad4tx";

    {
        let mut log = Log::new(&mut map, story, diagnostic);
        log.ask(
            1, 18, 30, "span", Move::Diagnostic, EvidenceResult::Pass,
            "read span{(1,0),(0,1)} as the plane without being shown a combination",
        )?;
        log.ask(
            1, 18, 36, "independence", Move::Diagnostic, EvidenceResult::Partial,
            "called (1,0),(2,0) independent because the entries differ",
        )?;
        log.miss(
            1, 18, 42, "basis", Move::Diagnostic, EvidenceResult::Fail,
            "no account of why a spanning set can still fail to be a basis",
            "a set that spans is a basis, because spanning is the only condition",
        )?;
    }
    let mut phase = Phase::Diagnosing;
    match step_at(&mut phase, PhaseEvent::FinishDiagnostic, &map, &story.at(1, 19, 0)) {
        Ok(effects) => println!("  diagnostic closed: {effects:?}"),
        Err(refusal) => return Err(Error::Invalid(refusal.to_string())),
    }

    {
        let mut log = Log::new(&mut map, story, lesson_id);
        log.ask(
            2, 18, 50, "span", Move::ExplainWhy, EvidenceResult::Pass,
            "explained why two non-parallel vectors fill the plane, before anything was named",
        )?;
        log.ask(
            2, 19, 4, "span", Move::Recall, EvidenceResult::Pass,
            "cold: span{(1,0,1),(0,1,1)} as a plane through the origin, and why",
        )?;
        log.raise("span", 2);
        log.ask(
            2, 19, 10, "basis", Move::Connect, EvidenceResult::Pass,
            "recognised the pair as a basis from the plane argument, not by counting vectors",
        )?;
        log.ask(
            2, 19, 16, "basis", Move::Apply, EvidenceResult::Pass,
            "wrote (3,-1) as 3(1,0,1) - (0,1,1) without a hint",
        )?;
        log.raise("basis", 1);
        log.ask(
            5, 18, 20, "independence", Move::FindFlaw, EvidenceResult::Pass,
            "ruled out a pair of multiples without comparing entries",
        )?;
        log.ask(
            5, 18, 30, "independence", Move::Recall, EvidenceResult::Pass,
            "cold: c1 v1 + c2 v2 = 0 has c1 = c2 = 0 as its only solution",
        )?;
        log.raise("independence", 2);
        log.ask(
            5, 18, 40, "span", Move::Apply, EvidenceResult::Pass,
            "found a point outside span{(1,0),(1,1)} and justified it with the normal form",
        )?;
        log.ask(
            5, 18, 52, "span", Move::Recall, EvidenceResult::Pass,
            "cold: named the test for a point being outside a plane through the origin",
        )?;
        log.raise("span", 3);
        log.ask(
            7, 19, 5, "basis", Move::Connect, EvidenceResult::Pass,
            "said a basis is spanning plus nothing spare",
        )?;
        log.ask(
            7, 19, 12, "basis", Move::Recall, EvidenceResult::Pass,
            "cold: rebuilt both conditions from the dimension argument",
        )?;
        log.raise("basis", 2);
    }

    {
        let mut log = Log::new(&mut map, story, lesson_id);
        log.ask(
            9, 18, 15, "independence", Move::Apply, EvidenceResult::Pass,
            "tested three vectors in R^3 for dependence by solving the system",
        )?;
        log.ask(
            9, 18, 26, "independence", Move::Recall, EvidenceResult::Pass,
            "cold: the rank test, and what a zero row means",
        )?;
        log.raise("independence", 3);
        log.ask(
            11, 19, 30, "dimension", Move::Apply, EvidenceResult::Pass,
            "read dim R^3 = 3 off the standard basis",
        )?;
        log.ask(
            11, 19, 38, "dimension", Move::Recall, EvidenceResult::Pass,
            "cold: a plane through the origin is 2-dimensional, with the reason",
        )?;
        log.raise("dimension", 1);
        log.ask(
            14, 18, 45, "span", Move::ExplainWhy, EvidenceResult::Pass,
            "explained why adding a redundant vector leaves the span alone",
        )?;
        log.ask(
            14, 18, 55, "span", Move::Recall, EvidenceResult::Pass,
            "cold: span as the set of every linear combination, stated exactly",
        )?;
        log.raise("span", 4);
        log.ask(
            17, 19, 10, "independence", Move::Recall, EvidenceResult::Pass,
            "cold six days later: the linear-combination condition, no notes",
        )?;
        log.ask(
            17, 19, 20, "independence", Move::Challenge, EvidenceResult::Pass,
            "held up when pushed on {(1,1),(1,-1),(3,1)} being dependent",
        )?;
        log.raise("independence", 4);
    }

    {
        let mut log = Log::new(&mut map, story, lesson_id);
        log.ask(
            19, 18, 30, "dimension", Move::Apply, EvidenceResult::Pass,
            "gave the dimension of the column space of a 3x2 matrix, and which space it is",
        )?;
        log.ask(
            19, 18, 40, "dimension", Move::Recall, EvidenceResult::Pass,
            "cold: dimension is the size of any basis, so it cannot depend on the choice",
        )?;
        log.raise("dimension", 2);
        log.ask(
            21, 19, 0, "rank-nullity", Move::ExplainWhy, EvidenceResult::Pass,
            "derived rank + nullity = 4 on a 3x4 example before the theorem was named",
        )?;
        log.ask(
            21, 19, 12, "rank-nullity", Move::Recall, EvidenceResult::Pass,
            "cold: rank is the pivot count, nullity the free variables",
        )?;
        log.raise("rank-nullity", 1);
        log.ask(
            24, 18, 40, "rank-nullity", Move::Apply, EvidenceResult::Pass,
            "for a 4x6 matrix of rank 3, gave the nullity as 3 with the reasoning",
        )?;
        log.ask(
            24, 18, 52, "rank-nullity", Move::Recall, EvidenceResult::Pass,
            "cold: the theorem both ways, and why the nullity cannot be smaller",
        )?;
        log.raise("rank-nullity", 2);
        log.ask(
            27, 19, 15, "coordinates", Move::Apply, EvidenceResult::Pass,
            "computed a coordinate pair against a named basis",
        )?;
        log.ask(
            27, 19, 25, "coordinates", Move::Recall, EvidenceResult::Pass,
            "cold: coordinates are the coefficients in the basis, so they need the basis",
        )?;
        log.raise("coordinates", 1);
    }

    {
        let mut log = Log::new(&mut map, story, review);
        log.miss(
            31, 19, 5, "independence", Move::Review, EvidenceResult::Fail,
            "re-derived the dependence test backwards after an arithmetic slip, and called a dependent set independent",
            "a nonzero solution of c1 v1 + c2 v2 = 0 is the error, not the answer",
        )?;
        log.ask(
            31, 19, 14, "independence", Move::Apply, EvidenceResult::Pass,
            "repaired on the same sitting: tested a fresh pair and found it dependent, aloud",
        )?;
        log.ask(
            31, 19, 20, "basis", Move::Review, EvidenceResult::Pass,
            "cold: both conditions, and why a redundant spanning set fails the second",
        )?;
    }

    {
        let mut log = Log::new(&mut map, story, sitting);
        log.ask(
            34, 4, 41, "basis", Move::Predict, EvidenceResult::Fail,
            "read three vectors as three independent directions",
        )?;
        log.miss(
            34, 4, 42, "basis", Move::FindFlaw, EvidenceResult::Fail,
            "gave the redundant vector a third coordinate it cannot supply",
            "the vector that was 'new' supplies a coordinate of its own, even when its third entry is 0",
        )?;
        log.told(
            34, 4, 43, "basis", ExplainReason::AfterAttempts,
            "the third entry of a v1 + b v2 + c v3 is 0 for every choice, so these three never leave the plane z = 0; a set is a basis when it spans and nothing in it is redundant",
        )?;
        log.ask(
            34, 4, 44, "basis", Move::Apply, EvidenceResult::Pass,
            "computed 2 v1 + 3 v2 - v3 as (1,2,0)",
        )?;
        log.ask(
            34, 4, 45, "basis", Move::Apply, EvidenceResult::Pass,
            "7 v3 lands at (7,7,0), so the third coordinate stays 0",
        )?;
        log.ask(
            34, 4, 46, "basis", Move::Recall, EvidenceResult::Pass,
            "cold: gave the general third entry and ruled out (0,0,1) from it",
        )?;
        log.ask(
            34, 4, 47, "basis", Move::Challenge, EvidenceResult::Pass,
            "held the redundancy-means-no-unique-coordinates argument under the push",
        )?;
        log.raise("basis", 3);
        log.resolve("basis", "the vector that was 'new'", 34, 4, 50);
        // The sitting is still open: the next question (coordinates, `q_0040`) is in the dock in
        // `fixtures/larry/socratic-session.json` and has no answer yet, so it records no evidence.
    }

    objective.save_skill_map_at(&map, &story.at(34, 4, 48))?;
    objective.set_phase(phase)?;
    objective.set_status(ObjectiveStatus::Active)?;
    objective.save_plan_at(&plan_for(&map, la_nodes()), &story.at(TODAY_DAY, 4, 30))?;
    save_lessons(
        &objective,
        &[
            lesson(
                story.day(2),
                "span-planes-and-the-first-basis",
                "Span, planes, and the first basis",
                vec![
                    "span as every linear combination, from a plane the learner had already drawn",
                    "a spanning set is not yet a basis: the redundancy was found, not told",
                ],
                vec![
                    "explain_why pass: why two non-parallel vectors fill the plane",
                    "recall pass (unprompted): span{(1,0,1),(0,1,1)} as a plane through the origin",
                    "span raised 1 -> 2, on two independent passes after the last change",
                ],
                vec!["basis: the minimality condition, asked cold next time"],
            ),
            lesson(
                story.day(21),
                "rank-nullity-and-what-a-basis-buys",
                "Rank, nullity, and what a basis buys you",
                vec![
                    "rank as a pivot count, nullity as the free variables, and the theorem between them",
                    "coordinates as coefficients in a chosen basis, which is why the basis must be minimal",
                ],
                vec![
                    "explain_why pass from a 3x4 example, with no theorem stated first",
                    "recall pass (unprompted): the two counts",
                    "rank-nullity raised 1 -> 2; dimension already at 2",
                ],
                vec!["coordinates: one cold check, then the change-of-basis matrix"],
            ),
        ],
    )?;
    save_problems(
        &objective,
        &[
            problem(
                "p_la_0006",
                "Let S = {(1,0,1), (0,1,1)}. Is S a basis of the plane z = x + y? If it is, write (2,-1) in it.",
                "S is independent: c1 v1 + c2 v2 = 0 forces c1 = c2 = 0. Both vectors satisfy z = x + y, and two independent vectors of a plane through the origin span it, so S is a basis of that plane. (2,-1) = 2(1,0,1) - (0,1,1), so its coordinates in S are (2,-1).",
                "basis",
                ProblemOutcome::Passed,
                Some("solved unaided; wrote the spanning argument before the coordinates"),
                &story.at(9, 19, 40),
            ),
            problem(
                "p_la_0007",
                "Take the basis f1 = (1,1), f2 = (1,-1) of R^2. A point has coordinates (2,3) in the standard basis. Find its coordinates in the f-basis without inverting a matrix, then say what changes if f1 and f2 are replaced by 2f1 and 2f2.",
                "Solve a f1 + b f2 = (2,3): a + b = 2 and a - b = 3, so a = 5/2 and b = -1/2. Doubling both basis vectors halves both coordinates, so the same point reads (5/4,-1/4): the coordinates belong to the pair, not to the point alone.",
                "coordinates",
                ProblemOutcome::Pending,
                None,
                &story.at(28, 19, 0),
            ),
        ],
    )?;
    save_graph(
        subject,
        &[
            ("prop_basis_01", "A set is a basis of a space when it spans that space and is linearly independent.", "lay-5e-ch4 §4.3, p. 203"),
            ("prop_basis_02", "Every combination of (1,0,0), (0,1,0) and (1,1,0) has third entry 0, so the three span only the plane z = 0.", "lesson 2026-11-21"),
            ("prop_basis_03", "A spanning set with a redundant vector gives one point two coordinate pairs, so coordinates need a minimal spanning set.", "lesson 2026-11-21"),
            ("prop_independence_01", "Vectors v1..vk are independent exactly when c1 v1 + ... + ck vk = 0 forces every ci = 0.", "lay-5e-ch4 §4.3, p. 196"),
            ("prop_rank_01", "rank A + nullity A is the number of columns of A.", "lay-5e-ch4 §4.6, p. 251"),
        ],
        &[
            ("chain_basis_01", "prop_basis_01", &["prop_basis_02", "prop_basis_03"]),
            ("chain_rank_01", "prop_rank_01", &["prop_independence_01"]),
        ],
        story,
    )?;
    sessions::la(subject, story)?;
    Ok(())
}

/// Objective 2: still `Diagnosing`, with two graded diagnostics — one short of the transition.
fn eigen_objective(subject: &mut Subject, story: &Story) -> Result<()> {
    let mut objective = subject.create_objective_at(
        "Eigenvalues and diagonalization",
        "Diagonalize a matrix deliberately and say what its eigenvalues mean for the map.",
        4,
        &story.at(0, 9, 20),
    )?;
    objective.set_unit(Some("Unit 4 — Eigen"))?;
    let mut map = SkillMap::new("Eigenvalues and diagonalization", 4);
    for (id, name) in [
        ("eigenvalues", "Eigenvalues"),
        ("eigenvectors", "Eigenvectors"),
        ("characteristic-polynomial", "Characteristic polynomial"),
        ("diagonalization", "Diagonalization"),
        ("multiplicity", "Algebraic and geometric multiplicity"),
    ] {
        map.add_subskill(id, name, None)?;
    }
    let mut log = Log::new(&mut map, story, "ses_01j9x01eig5diag");
    log.ask(
        33, 18, 20, "eigenvalues", Move::Diagnostic, EvidenceResult::Partial,
        "found one eigenvalue of a reflection by guessing, not from det(A - lambda I) = 0",
    )?;
    log.ask(
        33, 18, 30, "eigenvectors", Move::Diagnostic, EvidenceResult::Fail,
        "read an eigenvector as any vector the matrix does not turn, including ones it stretches",
    )?;
    objective.save_skill_map_at(&map, &story.at(33, 18, 31))?;
    objective.set_phase(Phase::Diagnosing)?;
    Ok(())
}

/// The Rust objective: mastered, then dropped back to `Reviewing` by a failed review.
fn rust_objective(subject: &mut Subject, story: &Story) -> Result<()> {
    let mut objective = subject.create_objective_at(
        "Ownership, moves, and borrows",
        "Say why the borrow checker rejects a program, and write the version it accepts.",
        4,
        &story.at(0, 9, 20),
    )?;
    objective.set_unit(Some("Unit 1 — Ownership"))?;
    let mut map = SkillMap::new("Ownership, moves, and borrows", 4);
    for (id, name) in [
        ("moves", "Move semantics"),
        ("borrows", "Borrowing"),
        ("lifetimes", "Lifetimes"),
        ("smart-pointers", "Smart pointers"),
        ("interior-mutability", "Interior mutability"),
    ] {
        // Placement: the diagnostic put this objective at level 2 across the board.
        map.add_subskill(id, name, None)?.level = 2;
    }
    let lesson_id = "ses_01ja10rs1ownr";
    let assessment = "ses_01ja40rs4assess";
    let review = "ses_01ja50rs5review";

    {
        let mut log = Log::new(&mut map, story, lesson_id);
        log.ask(
            6, 18, 30, "moves", Move::ExplainWhy, EvidenceResult::Pass,
            "explained why a moved String cannot be used afterwards, from the drop point",
        )?;
        log.ask(
            6, 18, 45, "moves", Move::Recall, EvidenceResult::Pass,
            "cold: the same argument for a struct that owns a String",
        )?;
        log.raise("moves", 3);
        log.ask(
            8, 19, 0, "borrows", Move::FindFlaw, EvidenceResult::Pass,
            "found the double mutable borrow in a ten-line example",
        )?;
        log.ask(
            8, 19, 12, "borrows", Move::Recall, EvidenceResult::Pass,
            "cold: one mutable or many shared, and why the rule is not arbitrary",
        )?;
        log.raise("borrows", 3);
        log.ask(
            10, 18, 40, "lifetimes", Move::ExplainWhy, EvidenceResult::Pass,
            "tied the lifetime parameter to the reference it outlives, not to the owner",
        )?;
        log.ask(
            10, 18, 55, "lifetimes", Move::Recall, EvidenceResult::Pass,
            "cold: why 'static is the wrong answer for a borrow of a local",
        )?;
        log.raise("lifetimes", 3);
        log.ask(
            12, 19, 5, "smart-pointers", Move::Connect, EvidenceResult::Pass,
            "said which of Box, Rc and Arc shares ownership and which moves it",
        )?;
        log.ask(
            12, 19, 15, "smart-pointers", Move::Recall, EvidenceResult::Pass,
            "cold: Rc is not thread-safe, and what the compiler says when you try",
        )?;
        log.raise("smart-pointers", 3);
        log.ask(
            15, 18, 30, "interior-mutability", Move::Apply, EvidenceResult::Pass,
            "rewrote a &mut borrow as a RefCell in the right place",
        )?;
        log.ask(
            15, 18, 45, "interior-mutability", Move::Recall, EvidenceResult::Pass,
            "cold: borrow_mut panics at run time where the checker would have refused",
        )?;
        log.raise("interior-mutability", 3);
    }

    {
        let mut log = Log::new(&mut map, story, lesson_id);
        log.ask(
            18, 19, 0, "moves", Move::Apply, EvidenceResult::Pass,
            "found the move that invalidated a later use in a 20-line program",
        )?;
        log.ask(
            18, 19, 12, "moves", Move::Recall, EvidenceResult::Pass,
            "cold: clone, borrow or restructure, and which one this case needs",
        )?;
        log.raise("moves", 4);
        log.ask(
            20, 18, 30, "borrows", Move::Apply, EvidenceResult::Pass,
            "split a borrow so the mutable one ends before the shared one starts",
        )?;
        log.ask(
            20, 18, 45, "borrows", Move::Recall, EvidenceResult::Pass,
            "cold: NLL ends a borrow at its last use, with an example",
        )?;
        log.raise("borrows", 4);
        log.ask(
            22, 19, 0, "lifetimes", Move::Apply, EvidenceResult::Pass,
            "added the lifetime that makes a two-reference return type compile",
        )?;
        log.ask(
            22, 19, 12, "lifetimes", Move::Recall, EvidenceResult::Pass,
            "cold: why the compiler cannot elide it here",
        )?;
        log.raise("lifetimes", 4);
        log.ask(
            25, 18, 40, "smart-pointers", Move::Apply, EvidenceResult::Pass,
            "chose Rc<RefCell<T>> for a shared mutable node, and said what it costs",
        )?;
        log.ask(
            25, 18, 55, "smart-pointers", Move::Recall, EvidenceResult::Pass,
            "cold: the run-time borrow panic, and the single-threaded assumption",
        )?;
        log.raise("smart-pointers", 4);
        log.ask(
            27, 19, 5, "interior-mutability", Move::Apply, EvidenceResult::Pass,
            "replaced a RefCell with a Mutex where the value crosses a thread",
        )?;
        log.ask(
            27, 19, 15, "interior-mutability", Move::Recall, EvidenceResult::Pass,
            "cold: what UnsafeCell actually promises, in one sentence",
        )?;
        log.raise("interior-mutability", 4);
        log.ask(
            29, 18, 30, "smart-pointers", Move::Teachback, EvidenceResult::Pass,
            "taught Rc, RefCell and their composition back, cell by cell, with the drop order",
        )?;
        log.ask_edge(
            29, 18, 50, "smart-pointers", Move::Recall, EvidenceResult::Pass,
            "cold: when Rc<RefCell<T>> turns a compile error into a panic, and what to prefer",
        )?;
        log.raise("smart-pointers", 5);
    }

    {
        let mut log = Log::new(&mut map, story, assessment);
        for (index, subskill) in [
            "moves",
            "borrows",
            "lifetimes",
            "smart-pointers",
            "interior-mutability",
        ]
        .into_iter()
        .enumerate()
        {
            log.ask(
                32,
                18,
                u32::try_from(index).unwrap_or(0) * 6,
                subskill,
                Move::Assessment,
                EvidenceResult::Pass,
                "mixed assessment: one question per subskill, no feedback until the end",
            )?;
        }
        log.ask(
            32, 18, 40, "moves", Move::Integrative, EvidenceResult::Pass,
            "the integrative problem: moved a struct into a thread, then found the borrow that broke it",
        )?;
    }
    let mut phase = Phase::Learning;
    let run = PhaseEvent::StartAssessment {
        run_id: "run_2026-12-03".to_owned(),
    };
    // The run opens on the fixture's clock: `FinishAssessment` counts only the answers inside that
    // window.
    match step_at(&mut phase, run, &map, &story.at(32, 18, 0)) {
        Ok(effects) => println!("  assessment started: {effects:?}"),
        Err(refusal) => return Err(Error::Invalid(refusal.to_string())),
    }
    match step_at(&mut phase, PhaseEvent::FinishAssessment, &map, &story.at(32, 19, 30)) {
        Ok(effects) => println!("  assessment closed: {effects:?}"),
        Err(refusal) => return Err(Error::Invalid(refusal.to_string())),
    }

    {
        let mut log = Log::new(&mut map, story, review);
        log.miss(
            33, 19, 0, "lifetimes", Move::Review, EvidenceResult::Fail,
            "elided a lifetime the compiler cannot elide, and could not say why",
            "a returned reference inherits the lifetime of the only argument that is a reference",
        )?;
    }
    match step_at(&mut phase, PhaseEvent::ReviewFailed, &map, &story.at(33, 19, 5)) {
        Ok(_) => println!("  review failed while mastered -> {phase}"),
        Err(refusal) => println!("  review failed refused: {refusal}"),
    }

    objective.save_skill_map_at(&map, &story.at(33, 19, 1))?;
    objective.set_phase(phase)?;
    objective.set_status(ObjectiveStatus::Mastered)?;
    objective.save_plan_at(&plan_for(&map, rust_nodes()), &story.at(TODAY_DAY, 4, 30))?;
    save_lessons(
        &objective,
        &[lesson(
            story.day(17),
            "moves-borrows-and-the-checker-as-a-proof",
            "Moves, borrows, and the checker as a proof",
            vec![
                "a move as the end of a value's usable life, read off the drop point",
                "one mutable or many shared: the rule as a consequence, not a slogan",
            ],
            vec![
                "apply pass: found the invalidating move in a 20-line program",
                "recall pass (unprompted): clone, borrow or restructure",
                "moves raised 3 -> 4 on two independent passes",
            ],
            vec![
                "lifetimes: read the elision rules as a claim to be checked",
                "smart pointers: teach-back and one edge case before level 5",
            ],
        )],
    )?;
    save_problems(
        &objective,
        &[problem(
            "p_rs_0002",
            "This function returns a reference to a local. Explain the error, then write the two versions that compile: one returning an owned value, one borrowing from an argument.",
            "Returning &s from a function that owns s is a dangling borrow: the local dies at the closing brace. Return String instead, or take the borrow as an argument and tie the returned reference to that argument's lifetime.",
            "lifetimes",
            ProblemOutcome::Partial,
            Some("found the dangling borrow and the owned version; needed the borrowing signature"),
            &story.at(23, 19, 10),
        )],
    )?;
    save_graph(
        subject,
        &[
            ("prop_moves_01", "A move transfers ownership; the moved-from binding is unusable, and the value drops once.", "book-ch4 §4.1"),
            ("prop_borrows_01", "A shared borrow excludes a mutable one for as long as the shared borrow lives.", "book-ch4 §4.2"),
            ("prop_smart_pointers_01", "Rc<T> shares ownership on one thread; RefCell<T> moves the borrow check to run time and can panic.", "book-ch15"),
        ],
        &[("chain_borrows_01", "prop_borrows_01", &["prop_moves_01"])],
        story,
    )?;
    sessions::rust(subject, story)?;
    Ok(())
}

/// The Linear Algebra course block: a MATH 221 handout, two deadlines, 150 minutes a week.
fn la_course(story: &Story) -> Course {
    let mut course = Course::new();
    course.syllabus = Some("math221-syllabus.md".to_owned());
    course.weekly_minutes = Some(150);
    if let Ok(midterm) = Deadline::new(
        "Midterm 1",
        &story.day(45),
        DeadlineKind::Exam,
        vec![LA_OBJECTIVE.to_owned()],
    ) {
        course.exams.push(midterm);
    }
    if let Ok(final_exam) = Deadline::new("Final", &story.day(80), DeadlineKind::Exam, Vec::new()) {
        course.exams.push(final_exam);
    }
    course.profile = SubjectProfile {
        quiz_style: QuizStyle::Adaptive,
        language: Some("en".to_owned()),
        notation: Some("column vectors; det A, never |A|".to_owned()),
        code_mode: CodeMode::Alongside,
        models: Roles {
            tutor: ProviderModel::from_spec("opencode:claude-sonnet-5-5"),
            examiner: ProviderModel::from_spec("claude-code:opus-5-5"),
            indexer: None,
        },
    };
    course
}

/// The Rust course block: no exam, one deadline with the team, the session's own model.
fn rust_course(story: &Story) -> Course {
    let mut course = Course::new();
    course.syllabus = Some("the Rust book, chapters 4 and 15".to_owned());
    course.weekly_minutes = Some(90);
    if let Ok(deadline) = Deadline::new(
        "Review with the team",
        &story.day(58),
        DeadlineKind::Other,
        vec![RUST_OBJECTIVE.to_owned()],
    ) {
        course.exams.push(deadline);
    }
    course.profile = SubjectProfile {
        quiz_style: QuizStyle::RecallFirst,
        language: Some("en".to_owned()),
        notation: Some("signatures and compiler errors in fenced rust blocks".to_owned()),
        code_mode: CodeMode::Only,
        models: Roles::default(),
    };
    course
}

/// The plan of the basis objective.
fn la_nodes() -> Vec<PlanNode> {
    vec![
        PlanNode::new("n1", "Span: every linear combination").for_subskill("span"),
        PlanNode::new("n2", "Independence: the zero-combination test")
            .for_subskill("independence")
            .after("n1"),
        PlanNode::new("n3", "Basis: spanning plus nothing spare")
            .for_subskill("basis")
            .after("n2"),
        PlanNode::new("n4", "Dimension: the size of any basis")
            .for_subskill("dimension")
            .after("n3"),
        PlanNode::new("n5", "Rank-nullity: the count that ties them")
            .for_subskill("rank-nullity")
            .after("n4"),
        PlanNode::new("n6", "Coordinates: naming a point in a basis")
            .for_subskill("coordinates")
            .after("n5"),
        PlanNode::new("n7", "Change of basis: one point, two pairs")
            .for_subskill("change-of-basis")
            .after("n6"),
    ]
}

/// The plan of the Rust objective.
fn rust_nodes() -> Vec<PlanNode> {
    vec![
        PlanNode::new("r1", "Moves, and the end of a value's life").for_subskill("moves"),
        PlanNode::new("r2", "Borrows: shared or mutable, never both")
            .for_subskill("borrows")
            .after("r1"),
        PlanNode::new("r3", "Lifetimes: what a reference promises")
            .for_subskill("lifetimes")
            .after("r2"),
        PlanNode::new("r4", "Smart pointers: sharing ownership")
            .for_subskill("smart-pointers")
            .after("r3"),
        PlanNode::new("r5", "Interior mutability: the check at run time")
            .for_subskill("interior-mutability")
            .after("r4"),
    ]
}

/// A plan whose node states follow the map, with the first open node marked `current`.
fn plan_for(map: &SkillMap, nodes: Vec<PlanNode>) -> Plan {
    let mut plan = Plan::new(nodes);
    for node in &mut plan.nodes {
        let level = node
            .subskill
            .as_deref()
            .and_then(|id| map.subskill(id))
            .map_or(0, |subskill| subskill.level);
        node.state = if level >= map.target_level {
            NodeState::Done
        } else {
            NodeState::Todo
        };
    }
    if !plan
        .nodes
        .iter()
        .any(|node| node.state == NodeState::Current)
    {
        for node in &mut plan.nodes {
            if node.state == NodeState::Todo {
                node.state = NodeState::Current;
                break;
            }
        }
    }
    plan
}
