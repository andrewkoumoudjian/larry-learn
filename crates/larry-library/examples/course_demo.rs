//! VISION P3 + P1 in one smoke run: a course with a deadline and a budget, its feasibility, then a
//! 40-minute sitting stepped through the whole lifecycle.
//!
//! Run it with
//! `CARGO_TARGET_DIR=target/larry-library cargo run -p larry-library --example course_demo`.
//! Every file it writes stays under `target/larry-library/scratch-k`; the repository is untouched.
//! This is a smoke run, not a test: it prints and asserts nothing.

use std::path::PathBuf;

use larry_library::date;
use larry_library::sitting::{
    Sitting, SittingEffect, SittingEvent, SittingMode, SittingState, read_sitting_records,
    step as sitting_step, warmup, wrap_at_min,
};
use larry_library::{
    CodeMode, Course, Deadline, DeadlineKind, LessonRecord, Library, ProviderModel, QuizStyle,
    Result, Roles, SkillMap, SubjectProfile,
};

fn main() -> Result<()> {
    let sandbox = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/larry-library/scratch-k"));
    if sandbox.exists() {
        std::fs::remove_dir_all(&sandbox).map_err(|e| larry_library::Error::io(&sandbox, e))?;
    }
    let today = date::today();
    let now = date::now_rfc3339();
    println!("sandbox: {}", sandbox.display());
    println!("today {today}   now {now}");

    section("subject, objective, skill map");
    let mut library = Library::open(&sandbox)?;
    let mut subject = library.create_subject("Linear Algebra")?;
    let objective = subject.create_objective(
        "Eigenvalues",
        "Diagonalize a matrix deliberately and say what its eigenvalues mean.",
        4,
    )?;
    let mut map = SkillMap::new("Eigenvalues", 4);
    for (id, name, level, due_in) in [
        ("span", "Span and basis", 2, -5),
        ("determinants", "Determinants", 3, -2),
        ("eigenvalues", "Eigenvalues", 1, -8),
        ("diagonalization", "Diagonalization", 0, 6),
    ] {
        let subskill = map.add_subskill(id, name, None)?;
        subskill.level = level;
        subskill.next_review = date::add_days(&today, due_in);
    }
    objective.save_skill_map(&map)?;
    println!("subject: {} ({})", subject.title(), subject.slug());
    println!("objective: {} ({})", objective.title(), objective.slug());
    println!(
        "subskills: {} of 4, target {}",
        map.subskills.len(),
        map.target_level
    );

    let mut lesson = LessonRecord::new("The characteristic polynomial");
    lesson
        .taught
        .push("det(A - lI) = 0, worked on the 2x2 reflection".to_owned());
    lesson
        .next
        .push("re-derive the 2x2 polynomial without looking".to_owned());
    objective.save_lesson(&lesson)?;

    section("the course");
    let roles = Roles {
        tutor: ProviderModel::from_spec("opencode:claude-sonnet-4"),
        examiner: ProviderModel::from_spec("claude-code:opus-4-5"),
        ..Roles::default()
    };
    println!(
        "tutor spec round trip: {:?}",
        ProviderModel::from_spec("opencode:claude-sonnet-4").map(|model| model.spec())
    );
    let weeks = |days: i64| date::add_days(&today, days).unwrap_or_else(|| today.clone());
    let mut course = Course::new();
    course.syllabus = Some("sources/syllabus.pdf".to_owned());
    course.exams = vec![
        Deadline::new(
            "Problem set 4",
            &weeks(9),
            DeadlineKind::Assignment,
            vec!["diagonalization".to_owned()],
        )?,
        Deadline::new(
            "Midterm 1",
            &weeks(21),
            DeadlineKind::Exam,
            vec![objective.slug().to_owned()],
        )?,
        Deadline::new("Final", &weeks(70), DeadlineKind::Exam, Vec::new())?,
    ];
    course.weekly_minutes = Some(120);
    course.profile = SubjectProfile {
        quiz_style: QuizStyle::Adaptive,
        language: Some("en".to_owned()),
        notation: Some("column vectors; det A, never |A|".to_owned()),
        code_mode: CodeMode::Alongside,
        models: roles,
    };
    course.validate()?;
    subject.set_course(Some(course))?;
    println!(
        "a date that is not a date: {}",
        Deadline::new("Pop quiz", "next Tuesday", DeadlineKind::Quiz, Vec::new())
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
    );
    println!(
        "choices offered at level 1 / 3: {} / {}",
        QuizStyle::Adaptive.offers_choices(1),
        QuizStyle::Adaptive.offers_choices(3)
    );
    println!(
        "weekly minutes: {}",
        subject.meta().course.as_ref().map_or(0, Course::weekly_minutes)
    );
    let json = serde_json::to_string_pretty(&subject.meta().course)
        .map_err(|e| larry_library::Error::Invalid(e.to_string()))?;
    println!("subject.json `course`:\n{json}");

    section("feasibility");
    if let Some(feasibility) = subject.feasibility(&today)? {
        print!("{}", feasibility.render());
        println!("worst verdict: {}", feasibility.worst().as_str());
        println!(
            "any infeasible: {}   deadlines: {}",
            feasibility.any_infeasible(),
            feasibility.per_deadline.len()
        );
    }

    section("plan a 40-minute sitting");
    let due = warmup(&map, &now);
    println!("due reviews for the warm-up: {due:?}");
    let mut sitting = Sitting::plan(SittingMode::Learn, Some(objective.slug().to_owned()), 40, due)
        .with_session("ses_demo_01");
    sitting.next_time = Some("finish the diagonalization check from question 6".to_owned());
    println!("id: {}  session: {}", sitting.id, sitting.session_id);
    println!(
        "mode {} / budget {} min / wraps at minute {}",
        sitting.mode.badge(),
        sitting.budget_min,
        wrap_at_min(sitting.budget_min)
    );
    println!("state before the clock: {}", sitting.state.as_str());

    section("state machine");
    let start = sitting.start_event(&now);
    apply(&mut sitting, start, &now);
    apply(
        &mut sitting,
        SittingEvent::Tick { now: at(&now, 8) },
        &now,
    );
    apply(&mut sitting, SittingEvent::WarmupDone, &now);
    apply(
        &mut sitting,
        SittingEvent::Tick {
            now: at(&now, 20),
        },
        &now,
    );
    apply(
        &mut sitting,
        SittingEvent::Tick {
            now: at(&now, 35),
        },
        &now,
    );
    apply(
        &mut sitting,
        SittingEvent::Tick {
            now: at(&now, 37),
        },
        &now,
    );
    apply(&mut sitting, SittingEvent::GoalReached, &now);
    apply(
        &mut sitting,
        SittingEvent::LessonSaved {
            now: at(&now, 38),
        },
        &now,
    );
    apply(
        &mut sitting,
        SittingEvent::Tick {
            now: at(&now, 39),
        },
        &now,
    );

    section("persistence");
    match sitting.finish(subject.dir())? {
        Some(path) => println!("wrote {}", path.display()),
        None => println!("nothing written: the sitting is not over"),
    }
    let records = read_sitting_records(subject.dir())?;
    println!("records in the index: {}", records.len());
    println!(
        "sessions listed (the sitting index is not one): {}",
        subject.sessions()?.len()
    );
    let json = serde_json::to_string_pretty(&records)
        .map_err(|e| larry_library::Error::Invalid(e.to_string()))?;
    println!("sessions/sittings.jsonl:\n{json}");

    section("a subject with no course");
    let plain = library.create_subject("Rust Ownership")?;
    println!("course absent: {}", plain.course().is_none());
    println!(
        "feasibility absent: {}",
        plain.feasibility(&today)?.is_none()
    );

    section("step, without a sitting");
    let mut state = SittingState::Planned {
        budget_min: 40,
        mode: SittingMode::Review,
        objective: None,
        due_reviews: Vec::new(),
    };
    let late = SittingEvent::LessonSaved {
        now: at(&now, 1),
    };
    println!(
        "planned + LessonSaved: {:?}",
        sitting_step(&mut state, late)
    );
    println!("state after: {}", state.as_str());

    Ok(())
}

/// The instant `minutes` after `base`, as RFC 3339.
fn at(base: &str, minutes: i64) -> String {
    let secs = date::parse_rfc3339_secs(base).unwrap_or_default();
    date::rfc3339_from_secs(secs + minutes * 60)
}

/// Step the sitting and print the state it landed in with the effects it handed back.
fn apply(sitting: &mut Sitting, event: SittingEvent, now: &str) {
    let label = describe_event(&event);
    let effects = sitting.advance(event);
    println!(
        "  {label:<28} -> {:<14} {}",
        describe_state(&sitting.state, now),
        describe_effects(&effects)
    );
}

fn describe_event(event: &SittingEvent) -> String {
    match event {
        SittingEvent::Start { now } => format!("Start at {now}"),
        SittingEvent::WarmupDone => "WarmupDone".to_owned(),
        SittingEvent::Tick { now } => format!("Tick at {now}"),
        SittingEvent::LearnerStop => "LearnerStop".to_owned(),
        SittingEvent::GoalReached => "GoalReached".to_owned(),
        SittingEvent::LessonSaved { now } => format!("LessonSaved at {now}"),
        SittingEvent::AppClosed { now } => format!("AppClosed at {now}"),
    }
}

fn describe_state(state: &SittingState, now: &str) -> String {
    match state.minutes_left(now) {
        Some(left) => format!("{} ({left} left)", state.as_str()),
        None => state.as_str().to_owned(),
    }
}

fn describe_effects(effects: &[SittingEffect]) -> String {
    if effects.is_empty() {
        return "(no effects)".to_owned();
    }
    effects
        .iter()
        .map(describe_effect)
        .collect::<Vec<String>>()
        .join(", ")
}

fn describe_effect(effect: &SittingEffect) -> String {
    match effect {
        SittingEffect::ShowTimer { minutes_left } => format!("ShowTimer({minutes_left} left)"),
        SittingEffect::StartWarmUp { due_reviews } => {
            format!("StartWarmUp({})", due_reviews.join(", "))
        }
        SittingEffect::PromptWrapUp {
            minutes_left,
            reason,
        } => format!("PromptWrapUp({} left, {})", minutes_left, reason.as_str()),
        SittingEffect::RequireLessonSave => "RequireLessonSave".to_owned(),
        SittingEffect::CloseSession => "CloseSession".to_owned(),
        SittingEffect::WriteRecord => "WriteRecord".to_owned(),
        SittingEffect::Enter { state } => format!("Enter({state})"),
        SittingEffect::NotApplied => "NotApplied".to_owned(),
    }
}

fn section(name: &str) {
    println!("\n== {name} ==");
}
