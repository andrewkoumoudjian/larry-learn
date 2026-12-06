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
//! Hand-written, because the crate has no writer for them: the four `curriculum/*.md` files, the
//! `sources/` catalog, index, syllabus and `.index/` stub, and each session file's header line (the
//! events go through `Subject::append_session_event_titled`).
//!
//! Three adjustments run after the writers, all of them recorded in the format spec:
//!
//! * `Subskill::last_level_change` is re-stamped to a minute after the pass that earned the level.
//!   `SkillMap::raise` stamps the wall clock, and leaving that there would let every earlier attempt
//!   satisfy the next raise — the dishonesty the field exists to prevent. A minute *after* the
//!   earning pass, rather than the pass itself, keeps it out of the next level's window.
//! * `subject.json.created`, `objective.json.created`, `skill-map.json.updated` and
//!   `plan.json.updated` carry the fixture's own dates instead of "when the fixture was generated",
//!   because a sample library dated today cannot show a five-week history.
//! * Evidence timestamps are the fixture's for the same reason. A question is stamped with the
//!   moment it was asked, so the trail is built from `Evidence` values this example dates and hands
//!   to `SkillMap::apply_evidence` — the crate's own entry writer — after computing `prompted` with
//!   `larry_library::is_spaced`, the same rule `SkillMap::record_grade` applies.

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
    AskKind, CHALLENGE_DEFENDED_TAG, Chain, Error, Evidence, EvidenceResult, INTEGRATIVE_TAG,
    Library, LessonRecord, Misconception, Move, Objective, Problem, ProblemOutcome, Proposition,
    Question, Refusal, Result, SkillMap, Subject, can_raise, date, is_spaced,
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
    redate(&linear, &story)?;
    redate(&rust, &story)?;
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
        self.record(day, hour, minute, subskill, r#move, result, note, None)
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
            result,
            note,
            Some(misconception),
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
        result: EvidenceResult,
        note: &str,
        misconception: Option<&str>,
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
        let mut entry = Evidence::new(r#move.evidence_kind(), result, false)
            .with_question(&question.question_id, seq, r#move)
            .with_note(note)
            .with_session(self.session);
        entry.at = self.story.at(day, hour, minute);
        // The tags `record_grade` adds, and its spacing rule: `prompted` is computed from the
        // trail, never claimed by the tutor.
        if r#move == Move::Integrative {
            entry.tags.push(INTEGRATIVE_TAG.to_owned());
        }
        if r#move == Move::Challenge && result == EvidenceResult::Pass {
            entry.tags.push(CHALLENGE_DEFENDED_TAG.to_owned());
        }
        let spaced = self
            .map
            .subskill(subskill)
            .is_some_and(|subskill| is_spaced(subskill, &entry));
        entry.prompted = !spaced;
        self.map.apply_evidence(subskill, entry)?;
        if let Some(text) = misconception
            && let Some(subskill) = self.map.subskill_mut(subskill)
        {
            subskill.misconceptions.push(Misconception {
                text: text.to_owned(),
                exposed_by: Some(question.question_id),
                at: self.story.at(day, hour, minute),
                resolved_at: None,
            });
        }
        Ok(())
    }

    /// Tag the entry just recorded: the adversarial edge case a level-5 check needs.
    pub fn tag(&mut self, subskill: &str, tag: &str) {
        if let Some(subskill) = self.map.subskill_mut(subskill)
            && let Some(entry) = subskill.evidence.last_mut()
        {
            entry.tags.push(tag.to_owned());
        }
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
        self.map
            .record_told(subskill, reason, summary, Some(self.session), seq)?;
        // `record_told` stamps the wall clock; the telling belongs to the fixture's calendar.
        let at = self.story.at(day, hour, minute);
        if let Some(subskill) = self.map.subskill_mut(subskill)
            && let Some(entry) = subskill.evidence.last_mut()
        {
            entry.at = at;
        }
        Ok(())
    }

    /// `learn_skillmap_update`: one step, if the evidence since the last change earns it.
    pub fn raise(&mut self, subskill: &str, to: u8) {
        match self.map.raise(subskill, to) {
            Ok(()) => {
                if let Some(secs) = newest_pass_secs(self.map, subskill)
                    && let Some(found) = self.map.subskill_mut(subskill)
                {
                    found.last_level_change = Some(date::rfc3339_from_secs(secs + 60));
                }
                println!("  raise {subskill} {to}/5");
            }
            Err(refusal) => println!("  raise {subskill} to {to} refused: {refusal}"),
        }
    }

    /// Close a misconception a later check dissolved.
    pub fn resolve(&mut self, subskill: &str, needle: &str, day: i64, hour: u32, minute: u32) {
        let at = self.story.at(day, hour, minute);
        if let Some(subskill) = self.map.subskill_mut(subskill) {
            for misconception in &mut subskill.misconceptions {
                if misconception.text.contains(needle) {
                    misconception.resolved_at = Some(at.clone());
                }
            }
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
pub fn write_session(
    subject: &Subject,
    story: &Story,
    id: &str,
    title: &str,
    stamp: (i64, u32, u32),
    events: &[(&str, serde_json::Value)],
) -> Result<()> {
    let path = subject.session_path(id);
    paths::append_json_line(
        &path,
        &serde_json::json!({
            "type": "meta",
            "id": id,
            "title": title,
            "updated": story.at(stamp.0, stamp.1, stamp.2),
        }),
    )?;
    for (kind, data) in events {
        let mut data = data.clone();
        if let Some(object) = data.as_object_mut() {
            object.insert("sessionID".to_owned(), serde_json::json!(id));
        }
        subject.append_session_event_titled(id, title, serde_json::json!({ "type": kind, "data": data }))?;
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

/// Re-date the few fields the writers stamp from the wall clock.
fn redate(subject: &Subject, story: &Story) -> Result<()> {
    let mut meta = subject.meta().clone();
    meta.created = story.at(0, 9, 0);
    paths::write_json(&subject.dir().join("subject.json"), &meta)?;
    for objective in subject.objectives()? {
        let mut created = objective.meta().clone();
        created.created = story.at(0, 9, 20);
        paths::write_json(&objective.dir().join("objective.json"), &created)?;
        let mut map = objective.skill_map()?;
        let newest = map
            .subskills
            .iter()
            .flat_map(|subskill| &subskill.evidence)
            .filter_map(Evidence::at_secs)
            .max();
        if let Some(secs) = newest {
            map.updated = date::rfc3339_from_secs(secs + 60);
        }
        paths::write_json(&objective.dir().join("skill-map.json"), &map)?;
        let mut saved = objective.plan()?;
        saved.updated = story.at(TODAY_DAY, 4, 30);
        paths::write_json(&objective.dir().join("plan.json"), &saved)?;
    }
    // `curriculum/course-method.json` is an authoring file, not a state file: it holds one row per
    // subskill and an `updated` the writer stamps from the wall clock. The sample dates it to the
    // day the designer wrote it.
    let methods = subject
        .dir()
        .join("curriculum")
        .join(larry_library::course::COURSE_METHOD_FILE);
    if let Some(mut file) = paths::read_json_opt::<serde_json::Value>(&methods)? {
        file["updated"] = serde_json::json!(story.at(21, 17, 40));
        paths::write_json(&methods, &file)?;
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
