//! The library's data as the views draw it: one read of the library on disk, flattened into what
//! a card or a section needs, so a frame never touches the filesystem again.
//!
//! [`Snapshot::load`] is the only reader here; the shell runs it when
//! [`crate::LibraryHost::fingerprint`] moves, so the page a learner watches costs no I/O.

use larry_library::{Library, NodeState, Objective, ObjectiveStatus, Subject};

/// The sessions a subject's dashboard lists (`Recent sessions`).
pub const SESSIONS_SHOWN: usize = 5;
/// The lesson records its lessons section lists.
pub const LESSONS_SHOWN: usize = 6;

/// When "now" is, from the host's clock: `clippy.toml` keeps UI code off `SystemTime::now`, and a
/// story or a headless shot wants a fixed day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    /// Today as `YYYY-MM-DD`, the form `skill-map.json` writes `next_review` in.
    pub today: String,
    /// The wall clock in Unix seconds, for "2h ago" against a session's RFC 3339 stamp.
    pub now_secs: i64,
}

/// Everything the library surface shows, read once.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// [`crate::LibraryHost::fingerprint`] at the moment of the read.
    pub fingerprint: u64,
    /// The subjects in `library.json`'s order.
    pub subjects: Vec<SubjectView>,
}

impl Snapshot {
    /// Read `library`, tolerating anything missing: a half-built library still draws.
    pub fn load(library: &Library, clock: &Clock) -> Snapshot {
        let subjects = library
            .subjects()
            .unwrap_or_default()
            .iter()
            .map(|subject| SubjectView::load(subject, clock))
            .collect();
        Snapshot {
            fingerprint: 0,
            subjects,
        }
    }

    /// Stamp it with the fingerprint it was read at.
    pub fn at(mut self, fingerprint: u64) -> Snapshot {
        self.fingerprint = fingerprint;
        self
    }

    /// A snapshot with nothing read yet: what the machine holds before its first `Refresh`.
    pub fn empty() -> Snapshot {
        Snapshot {
            fingerprint: 0,
            subjects: Vec::new(),
        }
    }

    /// One subject by slug.
    pub fn subject(&self, slug: &str) -> Option<&SubjectView> {
        self.subjects.iter().find(|subject| subject.slug == slug)
    }
}

/// One subject as its card and dashboard draw it.
#[derive(Clone, Debug, PartialEq)]
pub struct SubjectView {
    /// The directory name.
    pub slug: String,
    /// The learner-facing title.
    pub title: String,
    /// The palette key (`teal`), mapped to a colour by the view.
    pub color: String,
    /// The icon key (`book`), mapped to a glyph by the view.
    pub icon: String,
    /// The objective the subject opens on, as an index into [`Self::objectives`].
    pub active: Option<usize>,
    /// Every objective, by directory name.
    pub objectives: Vec<ObjectiveView>,
    /// Its sessions, most recently updated first.
    pub sessions: Vec<SessionView>,
    /// The curriculum map's units.
    pub units: Vec<UnitView>,
    /// The course folder the learner named, when they did: the notes, textbooks and past exams the
    /// tutor surveys on the first session.
    pub folder: Option<String>,
}

impl SubjectView {
    fn load(subject: &Subject, clock: &Clock) -> SubjectView {
        let objectives: Vec<ObjectiveView> = subject
            .objectives()
            .unwrap_or_default()
            .iter()
            .map(|objective| ObjectiveView::load(objective, clock))
            .collect();
        let active = subject
            .meta()
            .active_objective
            .as_deref()
            .and_then(|slug| {
                objectives
                    .iter()
                    .position(|objective| objective.slug == slug)
            })
            .or(if objectives.is_empty() { None } else { Some(0) });
        let sessions = subject
            .sessions()
            .unwrap_or_default()
            .iter()
            .take(SESSIONS_SHOWN)
            .map(|session| SessionView {
                id: session.id.clone(),
                title: session.title.clone(),
                ago: ago(clock.now_secs, &session.updated),
                events: session.events,
            })
            .collect();
        let units = subject
            .curriculum()
            .map(|curriculum| {
                curriculum
                    .map_rows
                    .iter()
                    .map(|row| UnitView {
                        unit: row.unit.clone(),
                        depends_on: row.depends_on.clone(),
                        outcome: row.learner_outcome.clone(),
                        evidence: row.evidence_of_use.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        SubjectView {
            slug: subject.slug().to_owned(),
            title: subject.title().to_owned(),
            color: subject.meta().color.clone(),
            icon: subject.meta().icon.clone(),
            active,
            objectives,
            sessions,
            units,
            folder: subject.meta().materials.clone(),
        }
    }

    /// The objective the subject opens on.
    pub fn active_objective(&self) -> Option<&ObjectiveView> {
        self.active.and_then(|at| self.objectives.get(at))
    }

    /// The active objective's mastery, 0 to 100.
    pub fn mastery(&self) -> u32 {
        self.active_objective()
            .map_or(0, |objective| objective.mastery)
    }

    /// How many of the active objective's subskills are due for review.
    pub fn due(&self) -> usize {
        self.active_objective().map_or(0, |objective| objective.due)
    }

    /// When the subject was last worked on.
    pub fn last_session(&self) -> Option<&SessionView> {
        self.sessions.first()
    }
}

/// One objective: its skill map, plan and lessons.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectiveView {
    /// The directory name.
    pub slug: String,
    /// The learner-facing title.
    pub title: String,
    /// What the learner wants to be able to do.
    pub goal: String,
    /// The level every subskill must reach.
    pub target: u8,
    /// Whether it is still being worked on.
    pub status: ObjectiveStatus,
    /// `SkillMap::overall_percent`.
    pub mastery: u32,
    /// How many subskills are due for review today.
    pub due: usize,
    /// The subskill the tutor should work on next: the first below the target level.
    pub focus: Option<String>,
    /// Its subskills, in map order.
    pub subskills: Vec<SubskillView>,
    /// Its plan nodes, in topological order.
    pub plan: Vec<PlanStep>,
    /// Its lesson records, newest first.
    pub lessons: Vec<LessonView>,
}

impl ObjectiveView {
    fn load(objective: &Objective, clock: &Clock) -> ObjectiveView {
        let map = objective.skill_map().unwrap_or_else(|_| {
            larry_library::SkillMap::new(objective.title(), objective.target_level())
        });
        let due: Vec<&str> = map
            .due_reviews(&clock.today)
            .iter()
            .map(|subskill| subskill.id.as_str())
            .collect();
        let focus = map
            .subskills
            .iter()
            .find(|subskill| subskill.level < map.target_level)
            .map(|subskill| subskill.name.clone());
        let subskills = map
            .subskills
            .iter()
            .map(|subskill| SubskillView {
                name: subskill.name.clone(),
                level: subskill.level.min(5),
                due: due.contains(&subskill.id.as_str()),
                reviewed: ago_date(&clock.today, subskill.last_reviewed.as_deref()),
            })
            .collect();
        let plan = objective
            .plan()
            .map(|plan| {
                let order = plan
                    .topological_order()
                    .unwrap_or_else(|_| plan.nodes.iter().map(|node| node.id.clone()).collect());
                // The lesson panel's rule (`features/larry-lesson/src/view/plan.rs::ordered`): a
                // step whose nearest prerequisite is not the row directly above says `after X`, so
                // reading down the list is still reading the plan in an order that works.
                let at = |id: &str| order.iter().position(|found| found == id);
                let mut steps = Vec::new();
                for (row, id) in order.iter().enumerate() {
                    let Some(node) = plan.node(id) else {
                        continue;
                    };
                    let nearest = node.deps.iter().filter_map(|dep| at(dep)).max();
                    let after = nearest
                        .filter(|above| *above + 1 != row)
                        .and_then(|above| plan.node(&order[above]))
                        .map(|above| above.label.clone());
                    steps.push(PlanStep {
                        label: node.label.clone(),
                        state: node.state,
                        subskill: node.subskill.clone(),
                        after,
                    });
                }
                steps
            })
            .unwrap_or_default();
        let lessons = objective
            .lessons()
            .unwrap_or_default()
            .iter()
            .take(LESSONS_SHOWN)
            .map(|record| LessonView {
                date: record.date.clone(),
                ago: ago_date(&clock.today, Some(&record.date)),
                title: record.title.clone(),
                next: record.next.first().cloned(),
            })
            .collect();
        ObjectiveView {
            slug: objective.slug().to_owned(),
            title: objective.title().to_owned(),
            goal: objective.goal().to_owned(),
            target: objective.target_level(),
            status: objective.status(),
            mastery: map.overall_percent(),
            due: due.len(),
            focus,
            subskills,
            plan,
            lessons,
        }
    }

    /// How many of its plan nodes are done.
    pub fn done(&self) -> usize {
        self.plan
            .iter()
            .filter(|step| step.state == NodeState::Done)
            .count()
    }
}

/// One subskill row of the skill map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubskillView {
    /// Its name as the map wrote it.
    pub name: String,
    /// Its earned level, 0 to 5.
    pub level: u8,
    /// Whether its review is due today or overdue.
    pub due: bool,
    /// When it was last reviewed, as "3d ago" (empty when never).
    pub reviewed: String,
}

/// One plan node, in the order the plan runs.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanStep {
    /// What the step teaches.
    pub label: String,
    /// Where it stands.
    pub state: NodeState,
    /// The subskill it builds, when it names one.
    pub subskill: Option<String>,
    /// The prerequisite that keeps it off the row above, when naming it helps.
    pub after: Option<String>,
}

/// One session file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionView {
    /// The session id, also the file name stem.
    pub id: String,
    /// The title its meta line carries.
    pub title: String,
    /// When it last changed, as "2h ago".
    pub ago: String,
    /// How many events follow the meta line.
    pub events: usize,
}

/// One lesson record.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LessonView {
    /// The day it was written, `YYYY-MM-DD`.
    pub date: String,
    /// That day against the clock, as "3d ago".
    pub ago: String,
    /// What it taught.
    pub title: String,
    /// What comes next, when the record names it.
    pub next: Option<String>,
}

/// One curriculum map unit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnitView {
    /// The unit's name.
    pub unit: String,
    /// What it needs first.
    pub depends_on: String,
    /// What the learner can do afterwards.
    pub outcome: String,
    /// How use is proven.
    pub evidence: String,
}

/// `2h ago`, `yesterday`, `3d ago` for an RFC 3339 stamp.
fn ago(now_secs: i64, at: &str) -> String {
    let Some(then) = larry_library::date::parse_rfc3339_secs(at) else {
        return String::new();
    };
    let secs = (now_secs - then).max(0);
    match secs {
        0..=59 => "just now".to_owned(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        _ => {
            let days = secs / 86_400;
            if days == 1 {
                "yesterday".to_owned()
            } else if days < 7 {
                format!("{days}d ago")
            } else if days < 31 {
                format!("{}w ago", days / 7)
            } else {
                format!("{}mo ago", days / 30)
            }
        }
    }
}

/// `3d ago` for a calendar date, against `today`.
fn ago_date(today: &str, at: Option<&str>) -> String {
    let Some(at) = at else {
        return String::new();
    };
    let Some(days) = larry_library::date::days_between(at, today) else {
        return String::new();
    };
    match days {
        i64::MIN..=0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        2..=6 => format!("{days}d ago"),
        7..=30 => format!("{}w ago", days / 7),
        _ => format!("{}mo ago", days / 30),
    }
}
