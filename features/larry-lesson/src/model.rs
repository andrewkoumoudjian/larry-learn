//! The panel's read model: the skill map as rows a view can draw, each with its evidence
//! trail, misconceptions, spaced-review due date and level words.
//!
//! `larry-library` owns the files (`skill-map.json`, `plan.json`, `objective.json`); this module
//! turns them into what the panel draws and keeps the doctrine's meanings: the level words, the
//! `<- current focus` marker (the first subskill below the target, as
//! [`SkillMap::render_ascii`](larry_library::SkillMap::render_ascii) computes it), and `earned`
//! levels only.

use larry_library::date;
use larry_library::{
    Evidence, EvidenceKind, EvidenceResult, ExplainReason, Phase, Plan, REVEALED_TAG, SkillMap,
    Subskill, level_label,
};

/// One level word ("can do with help" for 3), 0-5.
pub fn words(level: u8) -> &'static str {
    level_label(level.min(LEVEL_MAX))
}

/// The top level: 5 means "can teach it / handle edge cases".
pub const LEVEL_MAX: u8 = 5;

/// What kind of check an entry was, in the panel's words. `Told` is not graded: the tutor
/// asserted something, or the learner pressed *Just tell me* (SOCRATIC.md §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrailKind {
    Diagnostic,
    Check,
    Recall,
    Review,
    Practice,
    Assessment,
    Teachback,
    /// The final assessment's integrative problem, which spans the subskills.
    Integrative,
    Told,
    /// Carried in from a save-state block.
    Imported,
}

impl TrailKind {
    /// The entry's short label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Diagnostic => "diagnostic",
            Self::Check => "check",
            Self::Recall => "recall",
            Self::Review => "review",
            Self::Practice => "practice",
            Self::Assessment => "assessment",
            Self::Teachback => "teach-back",
            Self::Integrative => "integrative",
            Self::Told => "told",
            Self::Imported => "imported",
        }
    }

    /// The panel's kind for a library entry.
    pub fn from_kind(kind: EvidenceKind) -> Self {
        match kind {
            EvidenceKind::Diagnostic => Self::Diagnostic,
            EvidenceKind::Check => Self::Check,
            EvidenceKind::Recall => Self::Recall,
            EvidenceKind::Review => Self::Review,
            EvidenceKind::Practice => Self::Practice,
            EvidenceKind::Assessment => Self::Assessment,
            EvidenceKind::Teachback => Self::Teachback,
            EvidenceKind::Integrative => Self::Integrative,
            EvidenceKind::Told => Self::Told,
            EvidenceKind::Imported => Self::Imported,
        }
    }
}

/// How an attempt went. Strict on purpose: `Partial` is not `Pass` (SOCRATIC.md §1.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrailResult {
    Pass,
    Partial,
    Fail,
}

impl TrailResult {
    /// The result's word.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Partial => "partial",
            Self::Fail => "fail",
        }
    }

    /// The panel's result for a library result.
    pub fn from_result(result: EvidenceResult) -> Self {
        match result {
            EvidenceResult::Pass => Self::Pass,
            EvidenceResult::Partial => Self::Partial,
            EvidenceResult::Fail => Self::Fail,
        }
    }
}

/// One line of a subskill's evidence trail.
#[derive(Clone, Debug, PartialEq)]
pub struct TrailEntry {
    pub kind: TrailKind,
    /// `None` for a `told` entry: the tutor explained, nothing was graded.
    pub result: Option<TrailResult>,
    /// Prompted recall (the learner asked) or cold.
    pub prompted: bool,
    /// The tutor's note, when it wrote one.
    pub note: Option<String>,
    /// `YYYY-MM-DD`.
    pub day: String,
    /// A `told` entry the learner pulled out with *Just tell me*, rather than one the tutor
    /// judged underivable: the spacing rule treats both as a telling.
    pub revealed: bool,
    /// Why the tutor explained directly, on a `told` entry.
    pub reason: Option<ExplainReason>,
}

impl TrailEntry {
    /// Read one library entry.
    pub fn from_evidence(entry: &Evidence) -> Self {
        Self {
            kind: TrailKind::from_kind(entry.kind),
            result: entry.result.map(TrailResult::from_result),
            prompted: entry.prompted,
            note: entry.note.clone(),
            day: entry.at.get(..10).unwrap_or(&entry.at).to_owned(),
            revealed: entry.tags.iter().any(|tag| tag == REVEALED_TAG),
            reason: entry.reason,
        }
    }

    /// How the entry reads at the end of its line: `pass · unprompted`, `explained`, `revealed`,
    /// `imported`.
    pub fn qualifier(&self) -> String {
        if self.kind == TrailKind::Told {
            // The two ways a telling happens: the learner pulled it out (*Just tell me*), or the
            // tutor judged it underivable from what they know. Neither is graded (SOCRATIC §3.1).
            return match self.reason {
                Some(ExplainReason::LearnerRequested) => "revealed".to_owned(),
                _ if self.revealed => "revealed".to_owned(),
                _ => "explained".to_owned(),
            };
        }
        match self.result {
            Some(result) if self.kind == TrailKind::Imported => {
                format!("{} · imported", result.label())
            }
            Some(result) => {
                if self.prompted {
                    format!("{} · prompted", result.label())
                } else {
                    format!("{} · unprompted", result.label())
                }
            }
            None if self.kind == TrailKind::Imported => "imported".to_owned(),
            None => "not graded".to_owned(),
        }
    }
}

/// A misconception the tutor exposed, with when it appeared and whether it was cleared.
///
/// `skill-map.json` carries these per subskill (SOCRATIC.md §3.1); the panel lists them in the
/// evidence popover so the learner can see what is still wrong, not only what is right.
#[derive(Clone, Debug, PartialEq)]
pub struct Misconception {
    /// What the learner believed.
    pub text: String,
    /// `YYYY-MM-DD`, when it surfaced.
    pub day: String,
    /// Cleared by later evidence.
    pub resolved: bool,
}

impl Misconception {
    /// Read one from `skill-map.json`.
    pub fn from_library(item: &larry_library::skillmap::Misconception) -> Self {
        Self {
            text: item.text.clone(),
            day: item.at.get(..10).unwrap_or(&item.at).to_owned(),
            resolved: !item.is_open(),
        }
    }
}

/// One subskill as the map draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillNode {
    pub id: String,
    pub name: String,
    pub level: u8,
    /// The newest first, so the popover reads top-down from what just happened.
    pub trail: Vec<TrailEntry>,
    pub misconceptions: Vec<Misconception>,
    /// Days from today to `next_review`, signed: `Some(0)` today, `Some(2)` in two days,
    /// `Some(-3)` three days overdue; `None` when no review is scheduled.
    pub review_days: Option<i64>,
}

impl SkillNode {
    /// The level's word ("can do with help").
    pub fn words(&self) -> &'static str {
        words(self.level)
    }

    /// Days overdue when the review has come: `Some(0)` today, `Some(3)` three days late.
    pub fn due_days(&self) -> Option<i64> {
        self.review_days.filter(|days| *days <= 0)
    }

    /// Days until a review that has not come yet: `Some(2)` in two days.
    pub fn review_in(&self) -> Option<i64> {
        self.review_days.filter(|days| *days > 0)
    }

}

/// A row of the map: a subskill and how deep it sits in the two-level tree.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillRow {
    /// 0 for a parent (or a flat map's subskills), 1 for a child.
    pub depth: u8,
    /// The subskill has children of its own: a group row, which carries no level of its own.
    pub group: bool,
    pub node: SkillNode,
}

/// The map as rows, plus what the header needs.
#[derive(Clone, Debug, PartialEq)]
pub struct MapView {
    pub topic: String,
    pub target_level: u8,
    pub rows: Vec<SkillRow>,
    /// The first subskill below the target: the doctrine's `<- current focus`.
    pub focus: Option<String>,
    /// Due subskill ids, oldest due first.
    pub due: Vec<String>,
    /// Every subskill reached the target.
    pub mastered: bool,
}

impl MapView {
    fn build(map: &SkillMap, today: &str) -> Self {
        let today_days = date::parse_ymd(today);
        // Parents first, each with its children beneath it, in the map's own order.
        let mut rows: Vec<SkillRow> = Vec::with_capacity(map.subskills.len());
        for subskill in map.subskills.iter().filter(|s| s.parent.is_none()) {
            let children: Vec<&Subskill> = map
                .subskills
                .iter()
                .filter(|s| s.parent.as_deref() == Some(subskill.id.as_str()))
                .collect();
            let group = !children.is_empty();
            rows.push(SkillRow {
                depth: 0,
                group,
                node: SkillNode::build(subskill, today_days),
            });
            for child in children {
                rows.push(SkillRow {
                    depth: 1,
                    group: false,
                    node: SkillNode::build(child, today_days),
                });
            }
        }
        // A child whose parent is missing from the map still shows, at the top level.
        for orphan in map.subskills.iter().filter(|s| {
            s.parent
                .as_ref()
                .is_some_and(|parent| map.subskill(parent).is_none())
        }) {
            rows.push(SkillRow {
                depth: 0,
                group: false,
                node: SkillNode::build(orphan, today_days),
            });
        }
        let due = map
            .due_reviews(today)
            .into_iter()
            .map(|subskill| subskill.id.clone())
            .collect();
        // The first subskill below the target that is not a group: a parent carries no work of its
        // own, so it cannot be where the sitting starts.
        let focus = map
            .subskills
            .iter()
            .filter(|subskill| subskill.level < map.target_level)
            .find(|subskill| {
                !map.subskills
                    .iter()
                    .any(|child| child.parent.as_deref() == Some(subskill.id.as_str()))
            })
            .map(|subskill| subskill.id.clone());
        Self {
            topic: map.topic.clone(),
            target_level: map.target_level,
            rows,
            focus,
            due,
            mastered: map.is_mastered(),
        }
    }

    /// A row by subskill id.
    pub fn row(&self, id: &str) -> Option<&SkillRow> {
        self.rows.iter().find(|row| row.node.id == id)
    }
}

impl SkillNode {
    fn build(subskill: &Subskill, today_days: Option<i64>) -> Self {
        let mut trail: Vec<TrailEntry> = subskill
            .evidence
            .iter()
            .rev()
            .map(TrailEntry::from_evidence)
            .collect();
        trail.truncate(TRAIL_SHOWN);
        let review_days = subskill
            .next_review
            .as_deref()
            .and_then(date::parse_ymd)
            .zip(today_days)
            .map(|(due, today)| due - today);
        Self {
            id: subskill.id.clone(),
            name: subskill.name.clone(),
            level: subskill.level.min(LEVEL_MAX),
            trail,
            misconceptions: subskill
                .misconceptions
                .iter()
                .map(Misconception::from_library)
                .collect(),
            review_days,
        }
    }
}

/// How much of a subskill's trail the popover lists: the newest entries, where the story is.
pub const TRAIL_SHOWN: usize = 8;

/// Everything the lesson panel draws, in one read: the map, the plan, the phase, and whether a
/// question is on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct LessonData {
    /// The library's map, kept whole so a write can be diffed against it.
    pub skill_map: SkillMap,
    pub plan: Option<Plan>,
    pub phase: Phase,
    /// A question dock is open. The panel then draws no focus marker and no row emphasis:
    /// nothing may cue which subskill is under test (SOCRATIC.md §3.4).
    pub question_open: bool,
    /// `YYYY-MM-DD`, the day due reviews are measured against.
    pub today: String,
    pub view: MapView,
}

impl LessonData {
    /// Read a map (and, when there is one, the plan) for `today`.
    pub fn new(
        skill_map: SkillMap,
        plan: Option<Plan>,
        phase: Phase,
        today: impl Into<String>,
    ) -> Self {
        let today = today.into();
        let view = MapView::build(&skill_map, &today);
        Self {
            skill_map,
            plan,
            phase,
            question_open: false,
            today,
            view,
        }
    }

    /// The question dock is (or is not) open: the panel hides the focus marker while it is.
    pub fn with_question_open(mut self, open: bool) -> Self {
        self.question_open = open;
        self
    }

    /// A subskill by id.
    pub fn node(&self, id: &str) -> Option<&SkillNode> {
        self.view.row(id).map(|row| &row.node)
    }

    /// The plan's node states for the DAG, and nothing when there is no plan.
    pub fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref().filter(|plan| !plan.is_empty())
    }
}
