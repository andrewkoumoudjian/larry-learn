//! `objectives/<slug>/`: one learning objective inside a subject.
//!
//! The objective owns the mutable learning state — the skill map, the plan, the lesson records and
//! the problems — while the subject owns the curriculum that objective sits in.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::date;
use crate::error::{Error, Result};
use crate::lesson::{self, LessonRecord};
use crate::paths;
use crate::phase::Phase;
use crate::plan::Plan;
use crate::problem::{self, Problem, ProblemOutcome};
use crate::skillmap::SkillMap;
use crate::state::{self, ImportedState};

/// Where an objective stands in its subject.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ObjectiveStatus {
    /// Being worked on.
    Active,
    /// Every subskill reached the target level.
    Mastered,
    /// Set aside deliberately.
    Paused,
}

impl ObjectiveStatus {
    /// The wire name, as `objective.json` writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Mastered => "mastered",
            Self::Paused => "paused",
        }
    }
}

/// `objective.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectiveMeta {
    /// File format version, always 1 today.
    #[serde(default = "default_version")]
    pub version: u32,
    /// The learner-facing title.
    pub title: String,
    /// The directory name.
    pub slug: String,
    /// What the learner wants to be able to do.
    #[serde(default)]
    pub goal: String,
    /// The level every subskill must reach, default 4.
    #[serde(default = "default_target_level")]
    pub target_level: u8,
    /// Where the objective stands.
    #[serde(default = "default_status")]
    pub status: ObjectiveStatus,
    /// When it was created, RFC 3339.
    #[serde(default = "date::now_rfc3339")]
    pub created: String,
    /// The curriculum unit it belongs to, when chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Where the objective is in its lifecycle (SOCRATIC.md §3.1). Absent in a file written before
    /// phases existed; [`Objective::open`] resolves it to `Learning` when the map already has
    /// evidence, `Diagnosing` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,
    /// The learner chose "start me at the beginning" and skipped the diagnostic.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub diagnostic_skipped: bool,
}

impl ObjectiveMeta {
    /// Record the curriculum unit this objective belongs to (`None` clears it). Pure: the caller
    /// persists it with [`Objective::set_unit`] or its own [`Objective::save`].
    pub fn set_unit(&mut self, unit: Option<&str>) {
        self.unit = unit.map(str::to_owned);
    }
}

fn default_version() -> u32 {
    1
}

fn default_target_level() -> u8 {
    4
}

fn default_status() -> ObjectiveStatus {
    ObjectiveStatus::Active
}

/// One objective directory.
#[derive(Debug, Clone)]
pub struct Objective {
    dir: PathBuf,
    meta: ObjectiveMeta,
}

impl Objective {
    /// Open an existing objective directory.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        let mut meta = paths::read_json_opt::<ObjectiveMeta>(&dir.join("objective.json"))?
            .ok_or_else(|| Error::NotFound(format!("objective at {}", dir.display())))?;
        if meta.phase.is_none() {
            let has_evidence = paths::read_json_opt::<SkillMap>(&dir.join("skill-map.json"))?
                .is_some_and(|map| map.has_graded_evidence());
            meta.phase = Some(if has_evidence {
                Phase::Learning
            } else {
                Phase::Diagnosing
            });
        }
        Ok(Self { dir, meta })
    }

    /// Create an objective directory with an empty skill map, an empty plan, and empty `lessons/`
    /// and `problems/`.
    pub fn create(
        dir: impl Into<PathBuf>,
        title: &str,
        goal: &str,
        target_level: u8,
    ) -> Result<Self> {
        let now = date::now_rfc3339();
        Self::create_at(dir, title, goal, target_level, &now)
    }

    /// [`Objective::create`] with every file it writes stamped at `now` (RFC 3339) instead of the
    /// wall clock, so a fixture's calendar decides its own dates.
    pub fn create_at(
        dir: impl Into<PathBuf>,
        title: &str,
        goal: &str,
        target_level: u8,
        now: &str,
    ) -> Result<Self> {
        let dir = dir.into();
        let slug = dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        if slug.is_empty() {
            return Err(Error::Invalid(
                "an objective needs a directory name".to_owned(),
            ));
        }
        paths::ensure_dir(&dir)?;
        paths::ensure_dir(&dir.join("lessons"))?;
        paths::ensure_dir(&dir.join("problems"))?;
        let meta = ObjectiveMeta {
            version: 1,
            title: title.to_owned(),
            slug,
            goal: goal.to_owned(),
            target_level: target_level.min(5),
            status: ObjectiveStatus::Active,
            created: now.to_owned(),
            unit: None,
            phase: Some(Phase::Diagnosing),
            diagnostic_skipped: false,
        };
        let objective = Self { dir, meta };
        objective.save()?;
        objective.save_skill_map_at(&SkillMap::new(title, target_level), now)?;
        objective.save_plan_at(&Plan::default(), now)?;
        lesson::rewrite_index(&objective.dir.join("lessons"))?;
        Ok(objective)
    }

    /// Write `objective.json` back.
    pub fn save(&self) -> Result<()> {
        paths::write_json(&self.dir.join("objective.json"), &self.meta)
    }

    /// The objective's directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `objective.json`.
    pub fn meta(&self) -> &ObjectiveMeta {
        &self.meta
    }

    /// The directory name.
    pub fn slug(&self) -> &str {
        &self.meta.slug
    }

    /// The learner-facing title.
    pub fn title(&self) -> &str {
        &self.meta.title
    }

    /// The goal, as the learner stated it.
    pub fn goal(&self) -> &str {
        &self.meta.goal
    }

    /// The level every subskill must reach.
    pub fn target_level(&self) -> u8 {
        self.meta.target_level
    }

    /// Where the objective stands.
    pub fn status(&self) -> ObjectiveStatus {
        self.meta.status
    }

    /// Set the status and write `objective.json`.
    pub fn set_status(&mut self, status: ObjectiveStatus) -> Result<()> {
        self.meta.status = status;
        self.save()
    }

    /// Where the objective is in its lifecycle. [`Objective::open`] has already resolved the
    /// default for a legacy file.
    pub fn phase(&self) -> Phase {
        self.meta.phase.clone().unwrap_or(Phase::Diagnosing)
    }

    /// Move to `phase` and write `objective.json`.
    pub fn set_phase(&mut self, phase: Phase) -> Result<()> {
        self.meta.phase = Some(phase);
        self.save()
    }

    /// Whether the learner skipped the diagnostic.
    pub fn diagnostic_skipped(&self) -> bool {
        self.meta.diagnostic_skipped
    }

    /// Record that the learner skipped the diagnostic, and write `objective.json`.
    pub fn skip_diagnostic(&mut self) -> Result<()> {
        self.meta.diagnostic_skipped = true;
        self.save()
    }

    /// The Socratic save-state block (`LARRY-STATE v1`) for this objective.
    pub fn export_state(&self) -> Result<String> {
        state::export_state(self)
    }

    /// Import a save-state block: the rebuilt map is saved and the phase is resumed when the block
    /// names one. The evidence behind the levels comes in as `imported`, which never earns a raise.
    pub fn import_state(&mut self, text: &str) -> Result<ImportedState> {
        let imported = state::import_state(text)?;
        self.save_skill_map(&imported.map)?;
        if let Some(phase) = imported.phase.clone() {
            self.set_phase(phase)?;
        }
        Ok(imported)
    }

    /// Set the target level and write `objective.json`.
    pub fn set_target_level(&mut self, target_level: u8) -> Result<()> {
        self.meta.target_level = target_level.min(5);
        self.save()
    }

    /// Record the curriculum unit this objective belongs to (the unit a curriculum map row names),
    /// and write `objective.json`.
    pub fn set_unit(&mut self, unit: Option<&str>) -> Result<()> {
        self.meta.set_unit(unit);
        self.save()
    }

    /// The skill map, or an empty one for an objective that has none yet.
    pub fn skill_map(&self) -> Result<SkillMap> {
        Ok(
            paths::read_json_opt::<SkillMap>(&self.dir.join("skill-map.json"))?
                .unwrap_or_else(|| SkillMap::new(&self.meta.title, self.meta.target_level)),
        )
    }

    /// Write the skill map atomically, stamped with the current time.
    pub fn save_skill_map(&self, map: &SkillMap) -> Result<()> {
        let now = date::now_rfc3339();
        self.save_skill_map_at(map, &now)
    }

    /// [`Objective::save_skill_map`] stamped at `now` (RFC 3339).
    pub fn save_skill_map_at(&self, map: &SkillMap, now: &str) -> Result<()> {
        let mut map = map.clone();
        map.version = 1;
        map.updated = now.to_owned();
        for subskill in &mut map.subskills {
            subskill.level = subskill.level.min(5);
        }
        paths::write_json(&self.dir.join("skill-map.json"), &map)
    }

    /// The plan, or an empty one.
    pub fn plan(&self) -> Result<Plan> {
        Ok(paths::read_json_opt::<Plan>(&self.dir.join("plan.json"))?.unwrap_or_default())
    }

    /// Validate the DAG, then write the plan atomically.
    pub fn save_plan(&self, plan: &Plan) -> Result<()> {
        let now = date::now_rfc3339();
        self.save_plan_at(plan, &now)
    }

    /// [`Objective::save_plan`] stamped at `now` (RFC 3339).
    pub fn save_plan_at(&self, plan: &Plan, now: &str) -> Result<()> {
        plan.validate()?;
        let mut plan = plan.clone();
        plan.updated = now.to_owned();
        paths::write_json(&self.dir.join("plan.json"), &plan)
    }

    /// The lesson records, newest first.
    pub fn lessons(&self) -> Result<Vec<LessonRecord>> {
        lesson::read_lessons(&self.dir.join("lessons"))
    }

    /// Write one lesson record and update `lessons/index.md`.
    pub fn save_lesson(&self, record: &LessonRecord) -> Result<PathBuf> {
        lesson::save_lesson(&self.dir.join("lessons"), record)
    }

    /// The practice problems, newest first.
    pub fn problems(&self) -> Result<Vec<Problem>> {
        problem::read_problems(&self.dir.join("problems"))
    }

    /// Write one practice problem.
    pub fn save_problem(&self, problem: &Problem) -> Result<PathBuf> {
        problem::save_problem(&self.dir.join("problems"), problem)
    }

    /// Record how a problem ended, revealing its committed solution.
    pub fn conclude_problem(
        &self,
        id: &str,
        outcome: ProblemOutcome,
        notes: Option<&str>,
    ) -> Result<Problem> {
        let now = date::now_rfc3339();
        self.conclude_problem_at(id, outcome, notes, &now)
    }

    /// [`Objective::conclude_problem`] with the conclusion stamped at `now` (RFC 3339).
    pub fn conclude_problem_at(
        &self,
        id: &str,
        outcome: ProblemOutcome,
        notes: Option<&str>,
        now: &str,
    ) -> Result<Problem> {
        problem::conclude_problem_at(&self.dir.join("problems"), id, outcome, notes, now)
    }
}
