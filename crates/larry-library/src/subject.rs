//! `<subject>/`: one subject directory — its curriculum, objectives, graph and sessions.
//!
//! A subject directory doubles as an ACP working directory, so the agent reads the same files Larry
//! does: `AGENTS.md` points at the curriculum and the active objective, and every writer here keeps
//! those files current.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::annotations::{self, Annotation, Annotations};
use crate::course::{self, Course, Feasibility};
use crate::curriculum::{self, Curriculum};
use crate::date;
use crate::error::{Error, Result};
use crate::graph::{self, Chain, Graph, Proposition};
use crate::objective::Objective;
use crate::paths;
use crate::session::{self, SessionInfo};
use crate::skillmap::SkillMap;
use crate::templates;

/// `subject.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubjectMeta {
    /// File format version, always 1 today.
    #[serde(default = "default_version")]
    pub version: u32,
    /// The learner-facing title.
    pub title: String,
    /// The directory name.
    pub slug: String,
    /// When it was created, RFC 3339.
    #[serde(default = "date::now_rfc3339")]
    pub created: String,
    /// A palette key the UI maps to a colour, e.g. `teal`.
    #[serde(default = "default_color")]
    pub color: String,
    /// An icon key the UI maps to a glyph, e.g. `book`.
    #[serde(default = "default_icon")]
    pub icon: String,
    /// The objective the subject opens on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_objective: Option<String>,
    /// The course the subject is taught against (VISION P3): syllabus, exams and deadlines, the
    /// study budget and the subject's own profile. Absent in a `subject.json` written before the
    /// course object existed, so those files parse unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course: Option<Course>,
    /// The tutor (ACP agent id, e.g. `claude`) the app runs for this subject; the app's default
    /// tutor when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The learner's own course folder (notes, textbooks, past exams), when they named one: the
    /// tutor's first session surveys it and brings its sources in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub materials: Option<String>,
    /// Every other key a newer app (or the app's own registry) wrote, kept as it was: a save
    /// rewrites the whole file, and dropping a key it doesn't know lost the learner's tutor and
    /// course folder the first time the tutor set an objective.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn default_version() -> u32 {
    1
}

fn default_color() -> String {
    "teal".to_owned()
}

fn default_icon() -> String {
    "book".to_owned()
}

/// The color keys `create_subject` picks from, in order.
pub const COLORS: [&str; 6] = ["teal", "blue", "violet", "amber", "rose", "green"];

/// The icon keys `create_subject` picks from, in order.
pub const ICONS: [&str; 5] = ["book", "code", "compass", "sigma", "globe"];

/// A source catalog row: `sources/catalog.md`'s first table, header included in [`Sources::header`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceRow {
    /// The row's cells, in column order.
    pub cells: Vec<String>,
}

/// `sources/`: learner materials, and locator indexes over them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    /// `catalog.md`, verbatim.
    pub catalog: String,
    /// `index.md`, verbatim.
    pub index: String,
    /// The first table's header, when the catalog has one.
    pub header: Vec<String>,
    /// The first table's data rows.
    pub rows: Vec<SourceRow>,
}

/// One subject directory.
#[derive(Debug, Clone)]
pub struct Subject {
    dir: PathBuf,
    meta: SubjectMeta,
}

impl Subject {
    /// Open an existing subject directory.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        let meta = paths::read_json_opt::<SubjectMeta>(&dir.join("subject.json"))?
            .ok_or_else(|| Error::NotFound(format!("subject at {}", dir.display())))?;
        Ok(Self { dir, meta })
    }

    /// Create a subject directory and everything a fresh subject needs.
    pub fn create(dir: impl Into<PathBuf>, title: &str, slug: &str) -> Result<Self> {
        let now = date::now_rfc3339();
        Self::create_at(dir, title, slug, &now)
    }

    /// [`Subject::create`] with `subject.json`'s `created` taken from `now` (RFC 3339) instead of the
    /// wall clock, so a fixture can date its own library.
    pub fn create_at(
        dir: impl Into<PathBuf>,
        title: &str,
        slug: &str,
        now: &str,
    ) -> Result<Self> {
        let dir = dir.into();
        paths::ensure_dir(&dir)?;
        let meta = SubjectMeta {
            version: 1,
            title: title.to_owned(),
            slug: slug.to_owned(),
            created: now.to_owned(),
            color: pick(&COLORS, slug),
            icon: pick(&ICONS, slug),
            active_objective: None,
            course: None,
            agent: None,
            materials: None,
            extra: serde_json::Map::new(),
        };
        let subject = Self { dir, meta };
        subject.save()?;
        let curriculum_dir = subject.curriculum_dir();
        paths::ensure_dir(&curriculum_dir)?;
        paths::write_atomic_str(
            &curriculum_dir.join("subject-curriculum.md"),
            &templates::subject_curriculum(title),
        )?;
        paths::write_atomic_str(
            &curriculum_dir.join("curriculum-map.md"),
            &templates::curriculum_map(title),
        )?;
        paths::write_atomic_str(
            &curriculum_dir.join("learner-notes.md"),
            &templates::learner_notes(title),
        )?;
        paths::write_atomic_str(
            &curriculum_dir.join("progress.md"),
            &templates::progress(title),
        )?;
        for name in ["objectives", "sources", "graph", "artifacts", "sessions"] {
            paths::ensure_dir(&subject.dir.join(name))?;
        }
        subject.rewrite_agents_md()?;
        Ok(subject)
    }

    /// The subject's directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `subject.json`.
    pub fn meta(&self) -> &SubjectMeta {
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

    /// Write `subject.json`.
    pub fn save(&self) -> Result<()> {
        paths::write_json(&self.dir.join("subject.json"), &self.meta)
    }

    /// Set the title, update `AGENTS.md`, and write `subject.json`.
    pub fn set_title(&mut self, title: &str) -> Result<()> {
        self.meta.title = title.to_owned();
        self.save()?;
        self.rewrite_agents_md()
    }

    /// Set the colour key and write `subject.json`.
    pub fn set_color(&mut self, color: &str) -> Result<()> {
        self.meta.color = color.to_owned();
        self.save()
    }

    /// Set the icon key and write `subject.json`.
    pub fn set_icon(&mut self, icon: &str) -> Result<()> {
        self.meta.icon = icon.to_owned();
        self.save()
    }

    /// The course, when the subject has one.
    pub fn course(&self) -> Option<&Course> {
        self.meta.course.as_ref()
    }

    /// Set or clear the course and write `subject.json`, checking its dates and budget first.
    pub fn set_course(&mut self, course: Option<Course>) -> Result<()> {
        if let Some(course) = course.as_ref() {
            course.validate()?;
        }
        self.meta.course = course;
        self.save()
    }

    /// Every deadline's feasibility against the skill maps on disk, when there is a course.
    ///
    /// This is [`course::feasibility`] with the subject's objectives filled in; it reads, so nothing
    /// is written. `None` when the subject has no course.
    pub fn feasibility(&self, today: &str) -> Result<Option<Feasibility>> {
        let Some(course) = self.meta.course.as_ref() else {
            return Ok(None);
        };
        let mut maps: Vec<SkillMap> = Vec::new();
        for objective in self.objectives()? {
            maps.push(objective.skill_map()?);
        }
        let refs: Vec<&SkillMap> = maps.iter().collect();
        Ok(Some(course::feasibility(course, &refs, today)))
    }

    /// Regenerate `AGENTS.md` from the current meta.
    pub fn rewrite_agents_md(&self) -> Result<()> {
        paths::write_atomic_str(&self.dir.join("AGENTS.md"), &templates::agents_md(self))
    }

    /// The curriculum directory.
    pub fn curriculum_dir(&self) -> PathBuf {
        self.dir.join("curriculum")
    }

    /// The objectives directory.
    pub fn objectives_dir(&self) -> PathBuf {
        self.dir.join("objectives")
    }

    /// Every objective, sorted by directory name.
    pub fn objectives(&self) -> Result<Vec<Objective>> {
        let mut objectives = Vec::new();
        for dir in paths::subdirs(&self.objectives_dir())? {
            if !dir.join("objective.json").exists() {
                continue;
            }
            if let Ok(objective) = Objective::open(&dir) {
                objectives.push(objective);
            }
        }
        Ok(objectives)
    }

    /// One objective by slug.
    pub fn objective(&self, slug: &str) -> Result<Objective> {
        Objective::open(self.objectives_dir().join(slug))
    }

    /// The active objective, when one is chosen and still on disk.
    pub fn active_objective(&self) -> Option<Objective> {
        let slug = self.meta.active_objective.as_deref()?;
        self.objective(slug).ok()
    }

    /// Create an objective at `objectives/<slugified title>`, and make it active when the subject has
    /// no active objective yet.
    pub fn create_objective(
        &mut self,
        title: &str,
        goal: &str,
        target_level: u8,
    ) -> Result<Objective> {
        let now = date::now_rfc3339();
        self.create_objective_at(title, goal, target_level, &now)
    }

    /// [`Subject::create_objective`] with the objective's files stamped at `now` (RFC 3339).
    pub fn create_objective_at(
        &mut self,
        title: &str,
        goal: &str,
        target_level: u8,
        now: &str,
    ) -> Result<Objective> {
        let title = title.trim();
        if title.is_empty() {
            return Err(Error::Invalid("an objective needs a title".to_owned()));
        }
        let dir = paths::unique_path(&self.objectives_dir(), &paths::slugify(title));
        let objective = Objective::create_at(dir, title, goal, target_level, now)?;
        if self.meta.active_objective.is_none() {
            self.meta.active_objective = Some(objective.slug().to_owned());
            self.save()?;
            self.rewrite_agents_md()?;
        }
        Ok(objective)
    }

    /// Point the subject at an objective.
    pub fn set_active_objective(&mut self, slug: &str) -> Result<()> {
        if !self
            .objectives_dir()
            .join(slug)
            .join("objective.json")
            .exists()
        {
            return Err(Error::NotFound(format!("objective '{slug}'")));
        }
        self.meta.active_objective = Some(slug.to_owned());
        self.save()?;
        self.rewrite_agents_md()
    }

    /// The curriculum files and their parsed tables.
    pub fn curriculum(&self) -> Result<Curriculum> {
        curriculum::read_curriculum(&self.curriculum_dir())
    }

    /// The knowledge graph: propositions, chains, and how many lines were skipped.
    pub fn graph(&self) -> Result<Graph> {
        let dir = self.dir.join("graph");
        let (propositions, skipped_props) =
            graph::read_propositions(&dir.join("propositions.jsonl"))?;
        let (chains, skipped_chains) = graph::read_chains(&dir.join("chains.jsonl"))?;
        Ok(Graph {
            propositions,
            chains,
            skipped: skipped_props + skipped_chains,
        })
    }

    /// Append propositions, deduping on id. Returns how many were added.
    pub fn append_propositions(&self, items: &[Proposition]) -> Result<usize> {
        graph::append_propositions(&self.dir.join("graph").join("propositions.jsonl"), items)
    }

    /// Append chains, deduping on id. Returns how many were added.
    pub fn append_chains(&self, items: &[Chain]) -> Result<usize> {
        graph::append_chains(&self.dir.join("graph").join("chains.jsonl"), items)
    }

    /// The source catalog and index.
    pub fn sources(&self) -> Result<Sources> {
        let dir = self.dir.join("sources");
        let catalog = paths::read_or_empty(&dir.join("catalog.md"))?;
        let index = paths::read_or_empty(&dir.join("index.md"))?;
        let mut tables = curriculum::tables(&catalog);
        let header = tables
            .first()
            .and_then(|table| table.first().cloned())
            .unwrap_or_default();
        let rows = tables
            .first_mut()
            .map(|table| {
                if table.len() > 1 {
                    table.remove(0);
                }
                table
                    .iter()
                    .map(|cells| SourceRow {
                        cells: cells.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Sources {
            catalog,
            index,
            header,
            rows,
        })
    }

    /// The `sources/` directory: the materials, the catalog, the index and the annotations.
    pub fn sources_dir(&self) -> PathBuf {
        self.dir.join("sources")
    }

    /// The learner's and the tutor's annotations of this subject's sources (§13.1).
    pub fn annotations(&self) -> Result<Annotations> {
        Annotations::read(&self.sources_dir())
    }

    /// Append one annotation. An edit is the same call with the same id (§19).
    pub fn append_annotation(&self, annotation: &Annotation) -> Result<()> {
        annotations::append(&self.sources_dir(), annotation)
    }

    /// Append the delete of annotation `id`.
    pub fn delete_annotation(&self, id: &str) -> Result<()> {
        annotations::delete(&self.sources_dir(), id)
    }

    /// The session files, most recently updated first.
    pub fn sessions(&self) -> Result<Vec<SessionInfo>> {
        session::read_sessions(&self.dir.join("sessions"))
    }

    /// The transcript file for a session id.
    pub fn session_path(&self, id: &str) -> PathBuf {
        self.dir
            .join("sessions")
            .join(format!("{}.jsonl", paths::safe_id(id)))
    }

    /// A cheap value that changes when any state file does, for UI polling.
    pub fn fingerprint(&self) -> u64 {
        crate::fingerprint::fingerprint(self)
    }

    /// Every file whose mtime and size feed [`Self::fingerprint`].
    pub fn state_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for name in ["subject.json", "AGENTS.md"] {
            paths.push(self.dir.join(name));
        }
        for dir in [
            "curriculum",
            "graph",
            "sessions",
            "sources",
            "artifacts",
            "objectives",
        ] {
            collect_files(&self.dir.join(dir), 4, &mut paths);
        }
        paths
    }
}

/// Files under `dir`, hidden entries skipped, to `depth` levels.
fn collect_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        let hidden = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            collect_files(&path, depth - 1, out);
        } else {
            out.push(path);
        }
    }
}

fn pick(choices: &[&str], slug: &str) -> String {
    let hash = slug.bytes().fold(0u32, |acc, byte| {
        acc.wrapping_mul(31).wrapping_add(u32::from(byte))
    });
    choices[hash as usize % choices.len().max(1)].to_owned()
}
