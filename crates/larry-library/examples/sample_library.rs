//! The realistic sample library every UI surface is drawn against, and the shape
//! `docs/larry/LIBRARY_FORMAT.md` documents.
//!
//! Run it with
//! `CARGO_TARGET_DIR=target/larry-library cargo run -j 2 -p larry-library --example sample_library`.
//!
//! It wipes `fixtures/larry/library`, rebuilds it through the library's own writers, then reads
//! everything back through the read model and prints what it found: two subjects, their objectives,
//! phases, levels, review state and the `can_raise` verdicts. Nothing is asserted — a wrong shape
//! shows up in the printed summary (`AGENTS.md`: no automated tests of any kind).
//!
//! Hand-written, because the crate has no writer for them: the four `curriculum/*.md` files and the
//! `sources/` catalog, index, syllabus and `.index/` stub.
//!
//! Nothing is re-stamped after a writer runs. Every writer takes its instant from `now`, and the
//! example passes the fixture's own clock (`Story::at`): `SkillMap::record_grade_at` dates the
//! evidence, computes `prompted` with the spacing rule and logs the misconception it was given;
//! `record_told_at` dates a telling; `raise_at` dates the level change; `Objective::save_skill_map_at`
//! and `save_plan_at` date the file envelopes; `step_at` dates the assessment run;
//! `append_session_event_titled_at` dates a transcript's meta line; `Library::create_subject_at` and
//! `Subject::create_objective_at` date a subject and an objective. A sample library dated today
//! could not show a five-week history, so every one of those instants is the story's.
//!
//! One thing is still authored by hand, deliberately: a subskill's *starting* level is set on the map
//! it is created in, because the story opens after the placement diagnostic and `SkillMap::place`
//! would have to invent the diagnostic entry behind it.

// The example is a single-file crate root, so its modules need their directory spelled out.
#[path = "sample_library/content.rs"]
mod content;
#[path = "sample_library/markdown.rs"]
mod markdown;
#[path = "sample_library/sessions.rs"]
mod sessions;

use std::path::{Path, PathBuf};

use larry_library::course::read_course_methods;
use larry_library::paths;
use larry_library::{
    AskKind, Chain, Error, Evidence, EvidenceResult, Grading, Library, LessonRecord, Move,
    Objective, Problem, ProblemOutcome, Proposition, Question, Refusal, Result, SkillMap, Subject,
    can_raise, date,
};

/// The first day of the fixture's story. Every date in the sample library is a day number from it.
pub const STORY_START: (i64, u32, u32) = (2026, 11, 1);

/// The fixture's "today": the day the Linear Algebra basis sitting is running.
pub const TODAY_DAY: i64 = 34;

/// The Linear Algebra objective's slug; the course's deadline scope and the summary both name it.
pub const LA_OBJECTIVE: &str = "span-independence-and-basis";

/// The Rust objective's slug.
pub const RUST_OBJECTIVE: &str = "ownership-moves-and-borrows";

fn main() -> Result<()> {
    let root = fixture_root();
    reset(&root)?;
    let story = Story::new();
    let mut library = Library::open(&root)?;
    library.save_learner_profile(markdown::LEARNER_PROFILE)?;
    let linear = content::linear_algebra(&mut library, &story)?;
    let rust = content::rust_ownership(&mut library, &story)?;
    summary(&root, &story, &[linear, rust])
}

/// `fixtures/larry/library`, resolved from the crate so the example runs from any directory.
fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("larry")
        .join("library")
}

/// Wipe the fixture, so the example is re-runnable and never accumulates a second history.
fn reset(root: &Path) -> Result<()> {
    if root.exists() {
        std::fs::remove_dir_all(root).map_err(|e| Error::io(root, e))?;
    }
    paths::ensure_dir(root)
}

/// The fixture's calendar: day 0 is 2026-11-01 and day 34 is the last day it knows about.
pub struct Story {
    /// Day 0, as days since the Unix epoch.
    start: i64,
}

impl Story {
    fn new() -> Self {
        Self {
            start: date::days_from_civil(STORY_START.0, STORY_START.1, STORY_START.2),
        }
    }

    /// `YYYY-MM-DD` for a day of the story.
    pub fn day(&self, day: i64) -> String {
        date::ymd_from_days(self.start + day)
    }

    /// RFC 3339 UTC for a day and wall time of the story.
    pub fn at(&self, day: i64, hour: u32, minute: u32) -> String {
        let secs = (self.start + day) * 86_400 + i64::from(hour) * 3_600 + i64::from(minute) * 60;
        date::rfc3339_from_secs(secs)
    }

    /// The day the sample library is "today" on.
    fn today(&self) -> String {
        self.day(TODAY_DAY)
    }
}

/// The question-and-grading history of one objective.
///
/// The methods mirror the `learn_*` tools: `ask` is `learn_ask` plus `learn_grade`, `told` is
/// `learn_explain`, `raise` is `learn_skillmap_update`. They add timestamps and nothing else — the
/// spacing rule, the level rules and the memory model are all the library's.
pub struct Log<'a> {
    map: &'a mut SkillMap,
    story: &'a Story,
    session: &'a str,
}

impl<'a> Log<'a> {
    pub fn new(map: &'a mut SkillMap, story: &'a Story, session: &'a str) -> Self {
        Self {
            map,
            story,
            session,
        }
    }

    /// One graded question: the next `seq`, a committed reference answer, and the evidence the move
    /// and the result imply.
    #[allow(clippy::too_many_arguments)]
    pub fn ask(
        &mut self,
        day: i64,
        hour: u32,
        minute: u32,
        subskill: &str,
        r#move: Move,
        result: EvidenceResult,
        note: &str,
    ) -> Result<()> {
        self.record(
            day,
            hour,
            minute,
            subskill,
            r#move,
            Grading::new(result).with_note(note),
        )
    }

    /// The same, as the adversarial edge case a level-5 check needs tagged `edge_case`.
    #[allow(clippy::too_many_arguments)]
    pub fn ask_edge(
        &mut self,
        day: i64,
        hour: u32,
        minute: u32,
        subskill: &str,
        r#move: Move,
        result: EvidenceResult,
        note: &str,
    ) -> Result<()> {
        self.record(
            day,
            hour,
            minute,
            subskill,
            r#move,
            Grading::new(result).with_note(note).with_edge_case(),
        )
    }

    /// The same, logging the misconception a miss exposed.
    #[allow(clippy::too_many_arguments)]
    pub fn miss(
        &mut self,
        day: i64,
        hour: u32,
        minute: u32,
        subskill: &str,
        r#move: Move,
        result: EvidenceResult,
        note: &str,
        misconception: &str,
    ) -> Result<()> {
        self.record(
            day,
            hour,
            minute,
            subskill,
            r#move,
            Grading::new(result)
                .with_note(note)
                .with_misconception(misconception),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        day: i64,
        hour: u32,
        minute: u32,
        subskill: &str,
        r#move: Move,
        grading: Grading<'_>,
    ) -> Result<()> {
        let seq = self.map.next_seq();
        let question = Question::new(
            format!("q_{seq:04}"),
            seq,
            subskill,
            r#move,
            AskKind::Free,
            format!("{} on {subskill}", r#move.as_str()),
        )
        .with_reference_answer("committed before the learner saw the question")
        .with_rubric("the answer has to be checkable against the reference answer");
        // The grade carries the note, the misconception and the `edge_case` tag; the map dates the
        // entry, computes `prompted` from the trail and adds the tags the move implies.
        let at = self.story.at(day, hour, minute);
        self.map
            .record_grade_at(&question, &grading, Some(self.session), &at)?;
        Ok(())
    }

    /// `learn_explain`: a telling. Not graded, and the anchor the spacing rule counts from.
    pub fn told(
        &mut self,
        day: i64,
        hour: u32,
        minute: u32,
        subskill: &str,
        reason: larry_library::ExplainReason,
        summary: &str,
    ) -> Result<()> {
        let seq = self.map.next_seq();
        let at = self.story.at(day, hour, minute);
        self.map
            .record_told_at(subskill, reason, summary, Some(self.session), seq, &at)?;
        Ok(())
    }

    /// `learn_skillmap_update`: one step, if the evidence since the last change earns it.
    ///
    /// The raise is asked for a minute after the newest pass that earned it — the fixture's
    /// convention for when the tutor asked — and `raise_at` stamps `last_level_change` itself. A
    /// minute *after* the earning pass rather than at it keeps the pass out of the next level's
    /// window.
    pub fn raise(&mut self, subskill: &str, to: u8) {
        let at = newest_pass_secs(self.map, subskill)
            .map(|secs| date::rfc3339_from_secs(secs + 60))
            .unwrap_or_else(|| self.story.at(TODAY_DAY, 4, 30));
        match self.map.raise_at(subskill, to, &at) {
            Ok(()) => println!("  raise {subskill} {to}/5"),
            Err(refusal) => println!("  raise {subskill} to {to} refused: {refusal}"),
        }
    }

    /// Close a misconception a later check dissolved.
    ///
    /// The text names it because the story is written by hand; the map is given the question that
    /// exposed it and the newest answer on the subskill, which is the check that dissolved it.
    pub fn resolve(&mut self, subskill: &str, needle: &str, day: i64, hour: u32, minute: u32) {
        let exposed_by = self
            .map
            .subskill(subskill)
            .and_then(|subskill| {
                subskill
                    .misconceptions
                    .iter()
                    .find(|misconception| misconception.is_open() && misconception.text.contains(needle))
                    .and_then(|misconception| misconception.exposed_by.clone())
            })
            .unwrap_or_default();
        let Some(by_question) = newest_question_id(self.map, subskill) else {
            return;
        };
        let at = self.story.at(day, hour, minute);
        if let Err(error) = self
            .map
            .resolve_misconception(subskill, &exposed_by, &by_question, &at)
        {
            println!("  resolve on {subskill} refused: {error}");
        }
    }
}

/// The instant of the newest countable pass on a subskill, in Unix seconds.
fn newest_pass_secs(map: &SkillMap, subskill: &str) -> Option<i64> {
    map.subskill(subskill)?
        .evidence
        .iter()
        .filter(|entry| entry.is_countable_pass())
        .filter_map(Evidence::at_secs)
        .max()
}

/// The id of the newest question recorded on a subskill: the answer that dissolved a misconception.
fn newest_question_id(map: &SkillMap, subskill: &str) -> Option<String> {
    map.subskill(subskill)
        .into_iter()
        .flat_map(|subskill| &subskill.evidence)
        .filter_map(|entry| entry.question_id.as_deref().zip(entry.seq))
        .max_by_key(|(_, seq)| *seq)
        .map(|(id, _)| id.to_owned())
}

/// Write the four curriculum files. They are the only state files with no writer in the crate: the
/// curriculum designer and the learner edit them as markdown.
pub fn write_curriculum(subject: &Subject, files: [(&'static str, String); 4]) -> Result<()> {
    let dir = subject.curriculum_dir();
    for (name, text) in files {
        paths::write_atomic_str(&dir.join(name), &text)?;
    }
    Ok(())
}

/// `sources/`: the catalog, the locator index, the syllabus and the rebuildable `.index/` cache.
pub fn write_sources(subject: &Subject, linear: bool) -> Result<()> {
    let dir = subject.dir().join("sources");
    paths::ensure_dir(&dir)?;
    let (catalog, index) = if linear {
        (markdown::LA_CATALOG, markdown::LA_SOURCES_INDEX)
    } else {
        (markdown::RUST_CATALOG, markdown::RUST_SOURCES_INDEX)
    };
    paths::write_atomic_str(&dir.join("catalog.md"), catalog)?;
    paths::write_atomic_str(&dir.join("index.md"), index)?;
    if linear {
        paths::write_atomic_str(&dir.join("math221-syllabus.md"), markdown::LA_SYLLABUS)?;
    }
    paths::write_json(
        &dir.join(".index").join("manifest.json"),
        &serde_json::json!({
            "version": 1,
            "rebuilt_from": ["catalog.md", "index.md"],
            "note": "cache only: delete this directory and the chunks and embeddings rebuild",
        }),
    )
}

/// One lesson record: `<date>-<slug>.md` plus the regenerated `lessons/index.md`.
pub struct Lesson {
    pub date: String,
    pub slug: &'static str,
    pub title: &'static str,
    pub taught: Vec<&'static str>,
    pub evidence: Vec<&'static str>,
    pub next: Vec<&'static str>,
}

/// One lesson record, in the shape `save_lessons` takes.
pub fn lesson(
    date: String,
    slug: &'static str,
    title: &'static str,
    taught: Vec<&'static str>,
    evidence: Vec<&'static str>,
    next: Vec<&'static str>,
) -> Lesson {
    Lesson {
        date,
        slug,
        title,
        taught,
        evidence,
        next,
    }
}

/// Write lesson records through `Objective::save_lesson`.
pub fn save_lessons(objective: &Objective, records: &[Lesson]) -> Result<()> {
    for row in records {
        let mut record = LessonRecord::new(row.title);
        record.date = row.date.clone();
        record.slug = row.slug.to_owned();
        record.taught = row.taught.iter().map(|line| (*line).to_owned()).collect();
        record.evidence = row.evidence.iter().map(|line| (*line).to_owned()).collect();
        record.next = row.next.iter().map(|line| (*line).to_owned()).collect();
        objective.save_lesson(&record)?;
    }
    Ok(())
}

/// A practice problem with the committed solution and the day it was set.
pub fn problem(
    id: &str,
    statement: &str,
    solution: &str,
    subskill: &str,
    outcome: ProblemOutcome,
    notes: Option<&str>,
    created: &str,
) -> Problem {
    let mut problem = Problem::new(id, statement, solution).for_subskill(subskill);
    problem.outcome = outcome;
    problem.created = created.to_owned();
    problem.notes = notes.map(str::to_owned);
    if !outcome.is_pending() {
        problem.concluded = Some(created.to_owned());
    }
    problem
}

/// Write practice problems.
pub fn save_problems(objective: &Objective, problems: &[Problem]) -> Result<()> {
    for problem in problems {
        objective.save_problem(problem)?;
    }
    Ok(())
}

/// Append propositions and chains. The format has no tag field, so a row is tied to its subskill by
/// its id (`prop_basis_01`) and by the locator in `sources`.
pub fn save_graph(
    subject: &Subject,
    propositions: &[(&str, &str, &str)],
    chains: &[(&str, &str, &[&str])],
    story: &Story,
) -> Result<()> {
    let mut items = Vec::new();
    for (id, text, source) in propositions {
        let mut proposition = Proposition::new(*id, *text).from_source(*source);
        proposition.created = story.at(TODAY_DAY, 8, 0);
        items.push(proposition);
    }
    subject.append_propositions(&items)?;
    let mut links = Vec::new();
    for (id, conclusion, premises) in chains {
        let mut chain = Chain::new(*id, *conclusion);
        for premise in *premises {
            chain = chain.with_premise(*premise);
        }
        links.push(chain);
    }
    subject.append_chains(&links)?;
    Ok(())
}

/// `sessions/<id>.jsonl`: a header line, then `session.*` events in BACKEND_SEAM.md §3.4's names.
///
/// The meta line is the writer's: the first `append_session_event_titled_at` creates the file with it,
/// dated to the session's last activity. Later appends keep it as written.
pub fn write_session(
    subject: &Subject,
    story: &Story,
    id: &str,
    title: &str,
    stamp: (i64, u32, u32),
    events: &[(&str, serde_json::Value)],
) -> Result<()> {
    let at = story.at(stamp.0, stamp.1, stamp.2);
    for (kind, data) in events {
        let mut data = data.clone();
        if let Some(object) = data.as_object_mut() {
            object.insert("sessionID".to_owned(), serde_json::json!(id));
        }
        subject.append_session_event_titled_at(
            id,
            title,
            serde_json::json!({ "type": kind, "data": data }),
            &at,
        )?;
    }
    Ok(())
}

/// A sitting as the sample library records it: identity, clock, what was due, the next-time line.
pub struct SittingPlan {
    pub session: &'static str,
    pub mode: larry_library::SittingMode,
    pub budget_min: u32,
    pub start: (i64, u32, u32),
    pub end: (i64, u32, u32),
    pub due: Vec<String>,
    pub next_time: &'static str,
}

/// Drive one sitting through its state machine and append its line to `sessions/sittings.jsonl`.
pub fn write_sitting(subject: &Subject, story: &Story, plan: SittingPlan) -> Result<()> {
    use larry_library::sitting::{Sitting, SittingEvent};
    let started = story.at(plan.start.0, plan.start.1, plan.start.2);
    let ended = story.at(plan.end.0, plan.end.1, plan.end.2);
    let objective = subject
        .active_objective()
        .map(|objective| objective.slug().to_owned());
    let mut sitting =
        Sitting::plan(plan.mode, objective, plan.budget_min, plan.due).with_session(plan.session);
    for event in [
        SittingEvent::Start { now: started },
        SittingEvent::WarmupDone,
        SittingEvent::GoalReached,
        SittingEvent::LessonSaved { now: ended },
    ] {
        sitting.advance(event);
    }
    sitting.next_time = Some(plan.next_time.to_owned());
    if sitting.finish(subject.dir())?.is_none() {
        return Err(Error::Invalid(
            "the sitting did not close, so it wrote no record".to_owned(),
        ));
    }
    Ok(())
}

/// Read the whole fixture back through the read model and print what a UI would draw.
fn summary(root: &Path, story: &Story, subjects: &[Subject]) -> Result<()> {
    println!("\n== read back through the read model ==");
    let library = Library::open(root)?;
    let today = story.today();
    let shown = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    println!("root: {}", shown.display());
    println!(
        "learner profile: {} lines · fixture today: {today} · library.json order {:?}",
        library.learner_profile()?.lines().count(),
        library.file().subjects
    );
    let mut objectives = 0;
    let mut sessions = 0;
    let mut sittings = 0;
    for subject in subjects {
        println!(
            "\nsubject {} — {} · colour {} · icon {}",
            subject.slug(),
            subject.title(),
            subject.meta().color,
            subject.meta().icon
        );
        if let Some(course) = subject.course() {
            let deadlines: Vec<String> = course
                .upcoming(&today)
                .into_iter()
                .map(|deadline| {
                    format!(
                        "{} {} in {} days",
                        deadline.kind.as_str(),
                        deadline.title,
                        deadline.days_from(&today).unwrap_or_default()
                    )
                })
                .collect();
            println!(
                "  course: {} min/week · syllabus {} · {}",
                course.weekly_minutes(),
                course
                    .syllabus_path(subject.dir())
                    .and_then(|path| {
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .unwrap_or_else(|| "reference only".to_owned()),
                deadlines.join(" · ")
            );
            match subject.feasibility(&today)? {
                Some(feasibility) => print!("{}", feasibility.render()),
                None => println!("  feasibility: not computed"),
            }
        }
        let curriculum = subject.curriculum()?;
        println!(
            "  curriculum: {} map rows · {} placement rows · {} concept rows · {} course methods",
            curriculum.map_rows.len(),
            curriculum.placement_rows.len(),
            curriculum.concept_rows.len(),
            read_course_methods(subject.dir())?.len()
        );
        for objective in subject.objectives()? {
            objectives += 1;
            let map = objective.skill_map()?;
            println!(
                "\n  objective {} — {}\n    phase {} · status {} · target {} · {} subskills · {}%",
                objective.slug(),
                objective.title(),
                objective.phase().badge(),
                objective.status().as_str(),
                objective.target_level(),
                map.subskills.len(),
                map.overall_percent()
            );
            let entries: usize = map
                .subskills
                .iter()
                .map(|subskill| subskill.evidence.len())
                .sum();
            println!("    evidence entries: {entries} · ask_seq {}", map.ask_seq);
            let levels: Vec<String> = map
                .subskills
                .iter()
                .map(|subskill| format!("{} {}/5", subskill.id, subskill.level))
                .collect();
            println!("    levels: {}", levels.join(" · "));
            for subskill in &map.subskills {
                if let Some(memory) = &subskill.memory {
                    println!(
                        "    memory {}: stability {:.1} d · difficulty {:.1} · due {:?} · recall {:.2}",
                        subskill.id,
                        memory.stability,
                        memory.difficulty,
                        memory.due_date().unwrap_or_default(),
                        subskill.retrievability(&story.at(TODAY_DAY, 4, 52))
                    );
                }
                for misconception in &subskill.misconceptions {
                    println!(
                        "    misconception on {} ({}): {}",
                        subskill.id,
                        if misconception.is_open() {
                            "open"
                        } else {
                            "resolved"
                        },
                        misconception.text
                    );
                }
            }
            let due: Vec<&str> = map
                .due(&story.at(TODAY_DAY, 4, 52))
                .into_iter()
                .map(|subskill| subskill.id.as_str())
                .collect();
            println!("    due at 04:52: {due:?}");
            let plan = objective.plan()?;
            println!(
                "    lessons {} · problems {} · plan nodes {} (current {:?})",
                objective.lessons()?.len(),
                objective.problems()?.len(),
                plan.nodes.len(),
                plan.current().map(|node| node.id.clone())
            );
            print!("{}", map.render_ascii());
        }
    }
    for subject in subjects {
        let graph = subject.graph()?;
        println!(
            "\n  graph {}: {} propositions · {} chains · {} unreadable lines",
            subject.slug(),
            graph.propositions.len(),
            graph.chains.len(),
            graph.skipped
        );
        let list = subject.sessions()?;
        sessions += list.len();
        for session in &list {
            println!(
                "  session {} — {} · {} events · updated {}",
                session.id, session.title, session.events, session.updated
            );
        }
        let records = larry_library::sitting::read_sitting_records(subject.dir())?;
        sittings += records.len();
        for record in &records {
            println!(
                "  sitting {} · {} · {} min · {} -> {} · {}",
                record.id,
                record.mode.badge(),
                record.budget_min,
                record.started,
                record.ended,
                record.outcome.as_str()
            );
        }
    }
    println!(
        "\ntotals: {} subjects · {objectives} objectives · {sessions} sessions · {sittings} sittings",
        subjects.len()
    );

    println!("\n== can_raise, on the reloaded maps ==");
    for (slug, objective, subskill, to) in [
        ("linear-algebra", LA_OBJECTIVE, "independence", 4),
        ("linear-algebra", LA_OBJECTIVE, "change-of-basis", 2),
        ("rust-ownership-borrowing", RUST_OBJECTIVE, "lifetimes", 4),
        ("rust-ownership-borrowing", RUST_OBJECTIVE, "moves", 5),
    ] {
        let map = library.subject(slug)?.objective(objective)?.skill_map()?;
        let Some(found) = map.subskill(subskill) else {
            println!("  {subskill}: not in the map");
            continue;
        };
        let verdict = match can_raise(found, to) {
            Ok(()) => "allowed".to_owned(),
            Err(Refusal::NotHigher { from, .. }) => format!("refused: already at level {from}"),
            Err(refusal) => format!("refused: {refusal}"),
        };
        println!("  raise {subskill} from {} to {to}: {verdict}", found.level);
    }
    Ok(())
}
