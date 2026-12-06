//! Bringing a learner's existing record into a Larry subject.
//!
//! Two tools people already used keep learning state Larry can read: LearnHarness (a data folder of
//! session records and a proposition/chains graph) and codex-learn (a workspace of `curricula/`
//! folders with `progress.md`, `curriculum-map.md`, `learner-notes.md` and lesson records). An
//! import turns that record into the subject's files — `objectives/<slug>/skill-map.json` levels,
//! marked evidence, lesson records, practice problems, the graph, the curriculum tables and the
//! learner profile — and never rewrites what the learner already has here.
//!
//! **Doctrine (SOCRATIC.md §3.2).** A level is earned, never granted. So nothing imported is
//! treated as a check Larry observed: every entry arrives as [`EvidenceKind::Imported`] with a
//! `source` naming where it came from (it can never count toward a raise), and the levels an
//! import writes are starting estimates capped at 3/5 — the tutor re-checks them. `progress.md`
//! says so in the learner's own file.
//!
//! ```text
//! detect(path) ─► Source ─► read (learnharness.rs | codex_learn.rs) ─► Bundle
//!                                                                       │
//!   skill-map levels ◄── merge ────────────────────────────────────────┤
//!   progress.md rows ◄── merge (existing rows kept) ────────────────────┤
//!   lessons/, problems/, graph/, curriculum/ ◄── written when absent ───┘
//! ```
//!
//! The mapping, source field by source field, is `docs/larry/IMPORT.md`.

mod codex_learn;
mod learnharness;
mod markdown;
mod write;

use std::fmt;
use std::path::Path;

use crate::error::{Error, Result};
use crate::graph::{Chain, Proposition};
use crate::lesson::LessonRecord;
use crate::library::Library;
use crate::plan::PlanNode;
use crate::problem::Problem;

/// Where an import comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A LearnHarness data folder (`chats/`, `graph/`).
    LearnHarness,
    /// A codex-learn workspace (`curricula/`, `lessons/`, `learner-profile.md`).
    CodexLearn,
}

impl Source {
    /// The id written into `evidence[].source` and the progress note's marker.
    pub fn id(self) -> &'static str {
        match self {
            Self::LearnHarness => "learnharness",
            Self::CodexLearn => "codex-learn",
        }
    }

    /// The name to show a person.
    pub fn label(self) -> &'static str {
        match self {
            Self::LearnHarness => "LearnHarness",
            Self::CodexLearn => "codex-learn",
        }
    }

    /// The value of `evidence[].source` on every entry this import records.
    pub fn evidence_source(self) -> &'static str {
        match self {
            Self::LearnHarness => "learnharness-import",
            Self::CodexLearn => "codex-learn-import",
        }
    }

    /// The line at the head of every lesson record and problem this import writes.
    pub fn credit(self) -> &'static str {
        match self {
            Self::LearnHarness => "Imported from LearnHarness",
            Self::CodexLearn => "Imported from codex-learn",
        }
    }

    /// The comment that marks a file this import has already touched.
    fn marker(self) -> String {
        format!("<!-- larry-import:{} -->", self.id())
    }
}

/// Recognise what `path` holds, or nothing when it is neither source's directory.
///
/// The folder a learner picks is usually the one the other tool shows them: a LearnHarness `data`
/// folder (or the folder above it), or a codex-learn workspace (or one `curricula/<subject>`
/// folder inside it).
pub fn detect(path: &Path) -> Option<Source> {
    if learnharness::root(path).is_some() {
        return Some(Source::LearnHarness);
    }
    codex_learn::root(path).map(|_| Source::CodexLearn)
}

/// One count of what an import wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    /// What it was, as a plural noun (`subskills`, `lesson records`).
    pub what: String,
    /// How many were written.
    pub count: usize,
    /// Where they landed, or what they now say.
    pub detail: String,
}

/// One thing an import left alone, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// What it was.
    pub what: String,
    /// Why it was not imported.
    pub why: String,
}

/// What an import did: what it wrote, what it merged, and what it left alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportReport {
    source: Source,
    subject: String,
    imported: Vec<Imported>,
    skipped: Vec<Skipped>,
    notes: Vec<String>,
    /// Why the folder could not be imported at all, when the reader refused it rather than finding
    /// nothing new. A refusal is not "nothing new": the learner has to pick something else.
    refused: Option<String>,
}

impl ImportReport {
    fn new(source: Source, subject: &str) -> Self {
        Self {
            source,
            subject: subject.to_owned(),
            imported: Vec::new(),
            skipped: Vec::new(),
            notes: Vec::new(),
            refused: None,
        }
    }

    /// Why the folder could not be imported at all, when the reader refused it.
    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// Which record the import read.
    pub fn source(&self) -> Source {
        self.source
    }

    /// The subject slug it wrote into.
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// What it wrote, by kind.
    pub fn imported(&self) -> &[Imported] {
        &self.imported
    }

    /// What it left alone, and why.
    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }

    /// Where the import merged instead of writing, and other statements a count cannot carry.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// Whether the import wrote nothing at all.
    pub fn is_empty(&self) -> bool {
        self.imported.is_empty()
    }

    /// One line for a toast.
    ///
    /// A refusal says why — this line is all a toast shows, and "3 items left alone" leaves the
    /// learner with no next step. A run that found nothing new says so, with its count.
    pub fn summary(&self) -> String {
        if let Some(why) = &self.refused {
            return format!("Nothing imported from {} — {why}", self.source.label());
        }
        if self.imported.is_empty() {
            let left = self.skipped.len();
            if left == 0 {
                return format!(
                    "Nothing imported from {} — nothing in it mapped onto a subject.",
                    self.source.label()
                );
            }
            return format!(
                "Nothing new from {} — {left} item{} left alone.",
                self.source.label(),
                if left == 1 { "" } else { "s" }
            );
        }
        let counts: Vec<String> = self
            .imported
            .iter()
            .map(|item| format!("{} {}", item.count, item.what))
            .collect();
        let mut line = format!(
            "Imported {} from {} into {}.",
            counts.join(", "),
            self.source.label(),
            self.subject
        );
        if !self.skipped.is_empty() {
            line.push_str(&format!(
                " {} item{} left alone.",
                self.skipped.len(),
                if self.skipped.len() == 1 { "" } else { "s" }
            ));
        }
        line
    }

    /// Count what was written, with both spellings of its name so a report reads as prose.
    fn note(&mut self, count: usize, one: &str, many: &str, detail: &str) {
        if count == 0 {
            return;
        }
        self.imported.push(Imported {
            what: if count == 1 { one } else { many }.to_owned(),
            count,
            detail: detail.to_owned(),
        });
    }

    fn skip(&mut self, what: impl Into<String>, why: impl Into<String>) {
        self.skipped.push(Skipped {
            what: what.into(),
            why: why.into(),
        });
    }

    fn say(&mut self, note: impl Into<String>) {
        self.notes.push(note.into());
    }

    /// Record that the folder could not be imported at all, and why. The first reason wins: it is
    /// the one the reader stopped on.
    fn refuse(&mut self, why: impl Into<String>) {
        if self.refused.is_none() {
            self.refused = Some(why.into());
        }
    }
}

impl fmt::Display for ImportReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.summary())?;
        for item in &self.imported {
            writeln!(f, "  wrote {} {}: {}", item.count, item.what, item.detail)?;
        }
        for note in &self.notes {
            writeln!(f, "  {note}")?;
        }
        for item in &self.skipped {
            writeln!(f, "  skipped {} — {}", item.what, item.why)?;
        }
        Ok(())
    }
}

/// What one source's reader found, before it is written.
pub(crate) struct Bundle {
    /// The folder the record was read from, for the note the learner reads.
    pub origin: String,
    /// The objective title to use when the subject has none yet; empty means the subject's own.
    pub objective_title: String,
    /// The objective's goal, when the record states one.
    pub goal: String,
    /// One entry per subskill.
    pub concepts: Vec<Concept>,
    /// Lesson records, oldest first.
    pub lessons: Vec<LessonRecord>,
    /// Practice problems, with their committed solutions.
    pub problems: Vec<Problem>,
    /// `graph/propositions.jsonl` rows.
    pub propositions: Vec<Proposition>,
    /// `graph/chains.jsonl` rows.
    pub chains: Vec<Chain>,
    /// `plan.json` nodes, when the record carries a dependency structure.
    pub plan: Vec<PlanNode>,
    /// `curriculum-map.md` rows: unit, depends on, learner outcome, evidence of use.
    pub map_rows: Vec<[String; 4]>,
    /// `learner-notes.md`, when the record has one.
    pub learner_notes: Option<String>,
    /// `subject-curriculum.md`, when the record has one.
    pub subject_curriculum: Option<String>,
    /// `learner-profile.md`, when the record has one.
    pub learner_profile: Option<String>,
}

impl Bundle {
    fn new(origin: &Path, objective_title: &str) -> Self {
        Self {
            origin: origin.display().to_string(),
            objective_title: objective_title.to_owned(),
            goal: String::new(),
            concepts: Vec::new(),
            lessons: Vec::new(),
            problems: Vec::new(),
            propositions: Vec::new(),
            chains: Vec::new(),
            plan: Vec::new(),
            map_rows: Vec::new(),
            learner_notes: None,
            subject_curriculum: None,
            learner_profile: None,
        }
    }
}

/// One subskill the record knows about, at the level the record suggests.
pub(crate) struct Concept {
    /// The learner-facing name; its slug is the subskill id.
    pub name: String,
    /// The starting level, 0-3: an estimate the tutor re-checks.
    pub level: u8,
    /// The `Status` cell of the progress row (`3/5 imported`).
    pub status: String,
    /// The `Observed evidence` cell of the progress row.
    pub evidence_summary: String,
    /// The day the record dates it, `YYYY-MM-DD`.
    pub date: String,
    /// The `Next action` cell of the progress row.
    pub next: String,
    /// The evidence entries behind the level.
    pub detail: Vec<Detail>,
}

/// One evidence entry an import records, before it becomes [`Evidence`].
#[derive(Clone)]
pub(crate) struct Detail {
    /// When the other tool recorded it, RFC 3339.
    pub at: String,
    /// What it says, in Larry's words, with the origin named.
    pub note: String,
    /// The session it came from, when the record names one.
    pub session: Option<String>,
}

/// The lowest level an import writes: never above 3/5, the tutor's re-check earns the rest.
pub(crate) const IMPORT_LEVEL_CAP: u8 = 3;

/// Read `path` and write what it holds into `subject`, returning what was written and what was not.
///
/// Nothing that exists is overwritten: the skill map only gains subskills (an existing one only
/// gains evidence it does not already carry), `progress.md` and `curriculum-map.md` only gain rows,
/// and a lesson record or problem file that is already there is left as it is.
pub fn import(library: &Library, subject: &str, path: &Path) -> Result<ImportReport> {
    let source = detect(path).ok_or_else(|| {
        Error::Invalid(format!(
            "{} is neither a LearnHarness data folder nor a codex-learn workspace",
            path.display()
        ))
    })?;
    let mut report = ImportReport::new(source, subject);
    let bundle = match source {
        Source::LearnHarness => learnharness::read(path, &mut report)?,
        Source::CodexLearn => codex_learn::read(path, &mut report)?,
    };
    let Some(bundle) = bundle else {
        return Ok(report);
    };
    let mut subject = library.subject(subject)?;
    let objective = write::target(&mut subject, &bundle, &mut report)?;
    write::merge_skill_map(&objective, &bundle, source, &mut report)?;
    write::merge_plan(&objective, &bundle, &mut report)?;
    write::write_lessons(&objective, &bundle, source, &mut report)?;
    write::write_problems(&objective, &bundle, &mut report)?;
    write::write_graph(&subject, &bundle, &mut report)?;
    write::merge_curriculum(&subject, &bundle, source, &mut report)?;
    write::write_learner_profile(library, &bundle, &mut report)?;
    write::write_progress(&subject, &bundle, source, &mut report)?;
    Ok(report)
}

/// `n` with its noun, singular when it is one.
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

