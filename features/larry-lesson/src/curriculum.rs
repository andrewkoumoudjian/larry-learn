//! The whole course, read once: the header from `subject.json`'s `course`, every unit of
//! `curriculum-map.md`, every objective with its phase and plan, and the two markdown files the
//! learner reads (`docs/larry/LIBRARY_FORMAT.md` §5.1, §7, §8–§10).
//!
//! [`load`] is plain Rust over a subject directory, so the app calls it off the frame thread and
//! hands the result to the panel as its state's data. The knowledge-base read it takes is the
//! host's ([`KnowledgeBase`]): the panel never opens an index.
//!
//! What each fact is, once: the course's next exam and weekly budget live in the header, a unit's
//! progress is its **lowest** subskill (how far the unit has really come), and an objective's
//! accent is its being the subject's active one.

use std::path::Path;

use larry_library::{Course, NodeState, Objective, Plan, Subject, course};

use crate::knowledge::{AnchorKind, KnowledgeBase, Reference};

/// A unit's standing, from the levels of the objectives the curriculum map files under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitStatus {
    /// No objective sits here yet, or nothing in it has moved.
    NotStarted,
    /// Something is moving, and something is still under the target.
    InProgress,
    /// Every subskill reached its objective's target.
    Secure,
}

impl UnitStatus {
    /// The words the row reads.
    pub fn label(self) -> &'static str {
        match self {
            Self::NotStarted => "Not started",
            Self::InProgress => "In progress",
            Self::Secure => "Secure",
        }
    }
}

/// One row of `curriculum-map.md`, with where it stands and what the course points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitRow {
    /// The unit slug the knowledge base files anchors under (`larry_kb::align::slug`).
    pub id: String,
    /// The `Unit` cell.
    pub unit: String,
    /// The `Depends on` cell (`—` when nothing).
    pub depends_on: String,
    /// The `Learner outcome` cell.
    pub learner_outcome: String,
    /// The `Evidence of use` cell.
    pub evidence_of_use: String,
    /// The lowest subskill level among the unit's objectives: the meter the row draws.
    pub level: u8,
    /// The target those objectives set.
    pub target: u8,
    /// Where the unit stands.
    pub status: UnitStatus,
    /// The index's places in the materials, as chips.
    pub references: Vec<Reference>,
}

/// A plan step (`plan.json`'s `nodes[]`), in the order the plan means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The step's label.
    pub label: String,
    /// Where it is.
    pub state: StepState,
}

/// A step's standing, spelled as the plan's own marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    /// Not started.
    Todo,
    /// The step the sitting is on.
    Current,
    /// Done.
    Done,
}

impl StepState {
    fn of(state: NodeState) -> Self {
        match state {
            NodeState::Todo => Self::Todo,
            NodeState::Current => Self::Current,
            NodeState::Done => Self::Done,
        }
    }
}

/// One objective of the subject, with its phase, its steps and its references.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectiveEntry {
    /// The objective's directory name.
    pub slug: String,
    /// Its title.
    pub title: String,
    /// The curriculum unit it belongs to (`objective.json`'s `unit`).
    pub unit: Option<String>,
    /// The phase's word (`Learning`, `Reviewing`, …), as the session header spells it.
    pub phase: String,
    /// The subject opens on it.
    pub active: bool,
    /// The plan's steps, in the order they are worked.
    pub steps: Vec<Step>,
    /// Every subskill's `(level, target)`, which is how a unit knows where it stands.
    pub levels: Vec<(u8, u8)>,
    /// Every subskill's course-method source and the index's anchors, as chips.
    pub references: Vec<Reference>,
}

impl ObjectiveEntry {
    /// The step the sitting is on, when the plan has one.
    pub fn current_step(&self) -> Option<&Step> {
        self.steps.iter().find(|step| step.state == StepState::Current)
    }

    /// `3 of 8 steps done`, for the open objective's weak line.
    pub fn progress(&self) -> Option<String> {
        if self.steps.is_empty() {
            return None;
        }
        let done = self
            .steps
            .iter()
            .filter(|step| step.state == StepState::Done)
            .count();
        Some(format!("{done} of {} steps done", self.steps.len()))
    }
}

/// The course header: what the learner has taken on this term.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CourseHeader {
    /// The syllabus, as a chip that opens it in the source viewer.
    pub syllabus: Option<Reference>,
    /// The next deadline ahead, and how long it is.
    pub exam: Option<ExamCountdown>,
    /// The weekly minutes the learner has.
    pub weekly_minutes: Option<u32>,
}

/// The next exam, counted in days (`docs/larry/LIBRARY_FORMAT.md` §5.1: deadlines are days).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExamCountdown {
    /// The deadline's title (`Midterm 1`).
    pub title: String,
    /// Days from today; today itself is `0`.
    pub days: i64,
}

impl ExamCountdown {
    /// `Midterm 1 · 12 days left`, `Midterm 1 · tomorrow`, `Midterm 1 · today`.
    pub fn line(&self) -> String {
        let when = match self.days {
            0 => "today".to_owned(),
            1 => "tomorrow".to_owned(),
            days => format!("{days} days left"),
        };
        format!("{} · {when}", self.title)
    }
}

/// Everything the Curriculum tab draws, in one read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CurriculumData {
    /// The subject's title, the tab's heading.
    pub title: String,
    /// The course, when the learner gave one.
    pub course: CourseHeader,
    /// The curriculum map's units, in file order.
    pub units: Vec<UnitRow>,
    /// Every objective of the subject, in title order.
    pub objectives: Vec<ObjectiveEntry>,
    /// `subject-curriculum.md`, rendered.
    pub subject_markdown: String,
    /// `progress.md`, rendered.
    pub progress_markdown: String,
}

impl CurriculumData {
    /// Nothing to show yet: no units, no objectives, no curriculum text.
    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
            && self.objectives.is_empty()
            && self.subject_markdown.trim().is_empty()
            && self.progress_markdown.trim().is_empty()
    }

    /// The unit the objective the subject opens on belongs to.
    pub fn active_unit(&self) -> Option<&str> {
        let unit = self.objectives.iter().find(|entry| entry.active)?.unit.as_deref()?;
        self.units
            .iter()
            .find(|row| row.unit.eq_ignore_ascii_case(unit))
            .map(|row| row.id.as_str())
    }
}

/// Read a subject's curriculum. `None` when the directory holds no `subject.json`.
pub fn load(subject_dir: &Path, kb: Option<&KnowledgeBase>, today: &str) -> Option<CurriculumData> {
    let subject = Subject::open(subject_dir).ok()?;
    let curriculum = subject.curriculum().unwrap_or_default();
    let methods = course::read_course_methods(subject_dir).unwrap_or_default();
    let objectives = read_objectives(&subject, kb, &methods);
    let units = curriculum
        .map_rows
        .iter()
        .map(|row| unit_row(row, &objectives, kb))
        .collect();
    Some(CurriculumData {
        title: subject.title().to_owned(),
        course: header(subject.course(), subject_dir, kb, today),
        units,
        objectives,
        subject_markdown: curriculum.subject,
        progress_markdown: curriculum.progress,
    })
}

/// The course block as the header reads it.
fn header(
    course: Option<&Course>,
    subject_dir: &Path,
    kb: Option<&KnowledgeBase>,
    today: &str,
) -> CourseHeader {
    let Some(course) = course else {
        return CourseHeader::default();
    };
    let syllabus = course.syllabus.as_deref().and_then(|text| {
        let name = course
            .syllabus_path(subject_dir)
            .map(|path| relative(&path, &subject_dir.join("sources")))
            .unwrap_or_else(|| text.trim().to_owned());
        if name.is_empty() {
            return None;
        }
        let source = kb.map_or_else(|| name.clone(), |kb| kb.id_for_path(&name));
        Some(Reference::new(name, larry_library::SourceTarget::source(source)))
    });
    let exam = course.upcoming(today).first().map(|deadline| ExamCountdown {
        title: deadline.title.clone(),
        days: deadline.days_from(today).unwrap_or_default(),
    });
    CourseHeader {
        syllabus,
        exam,
        weekly_minutes: course.weekly_minutes,
    }
}

/// Every objective directory, opened.
fn read_objectives(
    subject: &Subject,
    kb: Option<&KnowledgeBase>,
    methods: &[course::CourseMethod],
) -> Vec<ObjectiveEntry> {
    let active = subject.meta().active_objective.clone();
    let mut entries: Vec<ObjectiveEntry> = subject
        .objectives()
        .unwrap_or_default()
        .into_iter()
        .map(|objective| {
            let levels = objective
                .skill_map()
                .map(|map| {
                    let target = map.target_level;
                    map.subskills
                        .iter()
                        .map(|subskill| (subskill.level, target))
                        .collect()
                })
                .unwrap_or_default();
            ObjectiveEntry {
                active: active.as_deref() == Some(objective.slug()),
                unit: objective.meta().unit.clone(),
                slug: objective.slug().to_owned(),
                title: objective.title().to_owned(),
                phase: objective.phase().badge().to_owned(),
                steps: steps(&objective),
                levels,
                references: references(&objective, kb, methods),
            }
        })
        .collect();
    entries.sort_by_key(|entry| entry.title.to_lowercase());
    entries
}

/// An objective's plan, in dependency order, as the Lesson tab lists it.
fn steps(objective: &Objective) -> Vec<Step> {
    let plan = objective.plan().unwrap_or_default();
    order(&plan)
        .into_iter()
        .map(|index| Step {
            label: plan.nodes[index].label.clone(),
            state: StepState::of(plan.nodes[index].state),
        })
        .collect()
}

/// The plan's node indices in dependency order; a cycle falls back to the file's own order.
fn order(plan: &Plan) -> Vec<usize> {
    let n = plan.nodes.len();
    let position = |id: &str| plan.nodes.iter().position(|node| node.id == id);
    let mut placed = vec![false; n];
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let mut moved = false;
        for index in 0..n {
            if placed[index] {
                continue;
            }
            let ready = plan.nodes[index]
                .deps
                .iter()
                .all(|dep| position(dep).is_none_or(|dep| placed[dep]));
            if ready {
                placed[index] = true;
                out.push(index);
                moved = true;
            }
        }
        if !moved {
            out.extend((0..n).filter(|index| !placed[*index]));
            break;
        }
    }
    out
}

/// An objective's chips: each subskill's course-method source, then the index's anchors, once each.
fn references(
    objective: &Objective,
    kb: Option<&KnowledgeBase>,
    methods: &[course::CourseMethod],
) -> Vec<Reference> {
    let mut refs: Vec<Reference> = Vec::new();
    let subskills = objective
        .skill_map()
        .map(|map| map.subskills)
        .unwrap_or_default();
    for subskill in &subskills {
        let method = course::method_for(methods, &subskill.id)
            .and_then(|method| method.source.as_deref())
            .and_then(|source| Reference::from_method(source, kb));
        let anchors = kb.map(|kb| kb.references(AnchorKind::Subskill, &subskill.id));
        for reference in method.into_iter().chain(anchors.unwrap_or_default()) {
            let link = reference.target.to_link();
            if !reference.is_empty() && !refs.iter().any(|seen| seen.target.to_link() == link) {
                refs.push(reference);
            }
        }
    }
    refs
}

/// One curriculum-map row: where it stands, its meter, and its chips.
fn unit_row(
    row: &larry_library::CurriculumRow,
    objectives: &[ObjectiveEntry],
    kb: Option<&KnowledgeBase>,
) -> UnitRow {
    let id = slug(&row.unit);
    let levels = unit_levels(row, objectives);
    let target = levels.iter().map(|(_, target)| *target).max().unwrap_or(4);
    let level = levels.iter().map(|(level, _)| *level).min().unwrap_or(0);
    let status = if levels.is_empty() || level == 0 {
        UnitStatus::NotStarted
    } else if levels.iter().all(|(level, _)| *level >= target) {
        UnitStatus::Secure
    } else {
        UnitStatus::InProgress
    };
    UnitRow {
        references: kb.map(|kb| kb.references(AnchorKind::Unit, &id)).unwrap_or_default(),
        id,
        unit: row.unit.clone(),
        depends_on: row.depends_on.clone(),
        learner_outcome: row.learner_outcome.clone(),
        evidence_of_use: row.evidence_of_use.clone(),
        level,
        target,
        status,
    }
}

/// Every `(level, target)` pair of the objectives the map files under `row`, by the objective's
/// own `unit`.
fn unit_levels(row: &larry_library::CurriculumRow, objectives: &[ObjectiveEntry]) -> Vec<(u8, u8)> {
    objectives
        .iter()
        .filter(|entry| {
            entry
                .unit
                .as_deref()
                .is_some_and(|unit| unit.eq_ignore_ascii_case(&row.unit))
        })
        .flat_map(|entry| entry.levels.iter().copied())
        .collect()
}

/// `larry_kb::align::slug`, so a unit's anchors are found by the id the indexer filed them under.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}

/// `path` relative to `base`, when it is inside it: what a `larry-src:` link names.
fn relative(path: &Path, base: &Path) -> String {
    path.strip_prefix(base)
        .map(|rest| rest.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"))
}
