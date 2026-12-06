//! `<root>/library.json` and the learner profile: the root of the whole library.
//!
//! `library.json` holds ordering and nothing else — a `version` and the subject slugs in the order the
//! sidebar shows them. Every subject's own state lives in its directory (`subject.json`), so a
//! library.json that lost an entry can be repaired by reading the directories.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::date;
use crate::error::{Error, Result};
use crate::paths;
use crate::subject::Subject;

/// `library.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryFile {
    /// File format version, always 1 today.
    #[serde(default = "default_version")]
    pub version: u32,
    /// Subject directory names, in display order.
    #[serde(default)]
    pub subjects: Vec<String>,
}

fn default_version() -> u32 {
    1
}

impl Default for LibraryFile {
    fn default() -> Self {
        Self {
            version: 1,
            subjects: Vec::new(),
        }
    }
}

/// The library root and its `library.json`.
#[derive(Debug, Clone)]
pub struct Library {
    root: PathBuf,
    file: LibraryFile,
}

impl Library {
    /// `$HOME/LarryLearn`, the default root.
    pub fn default_root() -> PathBuf {
        paths::default_root()
    }

    /// Open the library at the default root, creating it if needed.
    pub fn open_default() -> Result<Self> {
        Self::open(Self::default_root())
    }

    /// Open (and create) the library at `root`.
    ///
    /// Creates the root, `learner-profile.md` from the codex-learn template, and `library.json`. An
    /// existing profile and an existing ordering are never overwritten.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        paths::ensure_dir(&root)?;
        let profile = root.join("learner-profile.md");
        if !profile.exists() {
            paths::write_atomic_str(&profile, crate::templates::LEARNER_PROFILE)?;
        }
        let path = root.join("library.json");
        let file = match paths::read_json_opt::<LibraryFile>(&path)? {
            Some(file) => file,
            None => {
                let file = LibraryFile::default();
                paths::write_json(&path, &file)?;
                file
            }
        };
        Ok(Self { root, file })
    }

    /// The root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `library.json`.
    pub fn file(&self) -> &LibraryFile {
        &self.file
    }

    /// The subjects in display order: the ones `library.json` lists first, then any directory that
    /// has a `subject.json` but is not listed (a subject added by hand still shows up).
    pub fn subjects(&self) -> Result<Vec<Subject>> {
        let mut subjects = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for slug in &self.file.subjects {
            if seen.iter().any(|known| known == slug) {
                continue;
            }
            let dir = self.root.join(slug);
            if !dir.join("subject.json").exists() {
                continue;
            }
            if let Ok(subject) = Subject::open(&dir) {
                seen.push(slug.clone());
                subjects.push(subject);
            }
        }
        for dir in paths::subdirs(&self.root)? {
            let Some(slug) = dir.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if seen.iter().any(|known| known == slug) || !dir.join("subject.json").exists() {
                continue;
            }
            if let Ok(subject) = Subject::open(&dir) {
                seen.push(slug.to_owned());
                subjects.push(subject);
            }
        }
        Ok(subjects)
    }

    /// One subject by slug.
    pub fn subject(&self, slug: &str) -> Result<Subject> {
        Subject::open(self.root.join(slug))
    }

    /// Create a subject directory: `subject.json`, `AGENTS.md`, the four curriculum files, and the
    /// empty `objectives/`, `sources/`, `graph/`, `artifacts/` and `sessions/`.
    pub fn create_subject(&mut self, title: &str) -> Result<Subject> {
        let now = date::now_rfc3339();
        self.create_subject_at(title, &now)
    }

    /// [`Library::create_subject`] with `subject.json`'s `created` taken from `now` (RFC 3339).
    pub fn create_subject_at(&mut self, title: &str, now: &str) -> Result<Subject> {
        let title = title.trim();
        if title.is_empty() {
            return Err(Error::Invalid("a subject needs a title".to_owned()));
        }
        let slug = paths::slugify(title);
        let dir = paths::unique_path(&self.root, &slug);
        let slug = dir
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
            .unwrap_or(slug);
        let subject = Subject::create_at(&dir, title, &slug, now)?;
        self.file.subjects.push(slug);
        self.save()?;
        Ok(subject)
    }

    /// Rename a subject's title. The directory name (its slug) is deliberately kept: sessions, recent
    /// lists and ACP working directories all point at the path.
    pub fn rename_subject(&mut self, slug: &str, new_title: &str) -> Result<Subject> {
        let new_title = new_title.trim();
        if new_title.is_empty() {
            return Err(Error::Invalid("a subject needs a title".to_owned()));
        }
        let mut subject = self.subject(slug)?;
        subject.set_title(new_title)?;
        Ok(subject)
    }

    /// Set the display order. Slugs the library still has keep their relative order after the ones
    /// given; unknown slugs are dropped.
    pub fn reorder_subjects(&mut self, order: &[String]) -> Result<()> {
        let existing: Vec<String> = self
            .subjects()?
            .iter()
            .map(|subject| subject.slug().to_owned())
            .collect();
        let mut next: Vec<String> = Vec::new();
        for slug in order {
            if existing.iter().any(|known| known == slug) && !next.iter().any(|known| known == slug)
            {
                next.push(slug.clone());
            }
        }
        for slug in &existing {
            if !next.iter().any(|known| known == slug) {
                next.push(slug.clone());
            }
        }
        self.file.subjects = next;
        self.save()
    }

    /// Move a subject directory into `<root>/.archive/` and take it out of `library.json`. Nothing is
    /// ever deleted.
    pub fn archive_subject(&mut self, slug: &str) -> Result<PathBuf> {
        let dir = self.root.join(slug);
        if !dir.join("subject.json").exists() {
            return Err(Error::NotFound(format!("subject '{slug}'")));
        }
        let archive = self.root.join(".archive");
        paths::ensure_dir(&archive)?;
        let stamp = date::now_rfc3339()
            .chars()
            .filter(|ch| ch.is_ascii_digit())
            .collect::<String>();
        let target = paths::unique_path(&archive, &format!("{slug}-{stamp}"));
        std::fs::rename(&dir, &target).map_err(|e| Error::io(&dir, e))?;
        self.file.subjects.retain(|listed| listed != slug);
        self.save()?;
        Ok(target)
    }

    /// The learner profile markdown.
    pub fn learner_profile(&self) -> Result<String> {
        paths::read_or_empty(&self.root.join("learner-profile.md"))
    }

    /// Replace the learner profile.
    pub fn save_learner_profile(&self, text: &str) -> Result<()> {
        paths::write_atomic_str(&self.root.join("learner-profile.md"), text)
    }

    /// A subject that is not in `library.json` yet but exists on disk.
    pub fn adopt(&mut self, slug: &str) -> Result<()> {
        if !self.file.subjects.iter().any(|listed| listed == slug) {
            self.file.subjects.push(slug.to_owned());
            self.save()?;
        }
        Ok(())
    }

    /// Write `library.json`.
    pub fn save(&self) -> Result<()> {
        paths::write_json(&self.root.join("library.json"), &self.file)
    }
}
