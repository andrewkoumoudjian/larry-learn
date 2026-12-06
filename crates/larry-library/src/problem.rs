//! `problems/<id>.json`: practice problems, with the solution committed before the attempt.
//!
//! The point of the file is the order: `solution` is written when the problem is set, and `outcome`
//! stays `pending` until the learner has tried it. Revealing early would turn practice into reading.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::date;
use crate::error::{Error, Result};
use crate::paths;

/// How a problem ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProblemOutcome {
    /// Set, not yet attempted.
    Pending,
    /// Solved unaided.
    Passed,
    /// Solved with help, or partly.
    Partial,
    /// Not solved.
    Failed,
}

impl ProblemOutcome {
    /// The wire name, as the file writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Passed => "passed",
            Self::Partial => "partial",
            Self::Failed => "failed",
        }
    }

    /// Whether the problem is still open.
    pub fn is_pending(self) -> bool {
        self == Self::Pending
    }
}

/// One practice problem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    /// Stable id, also the file name stem.
    pub id: String,
    /// The problem as the learner sees it.
    pub statement: String,
    /// The solution, committed when the problem was set.
    pub solution: String,
    /// Where it stands.
    #[serde(default = "default_outcome")]
    pub outcome: ProblemOutcome,
    /// When it was set, RFC 3339.
    #[serde(default = "date::now_rfc3339")]
    pub created: String,
    /// When it was concluded, RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concluded: Option<String>,
    /// What the attempt showed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// The subskill it trains, when it maps to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subskill: Option<String>,
}

fn default_outcome() -> ProblemOutcome {
    ProblemOutcome::Pending
}

impl Problem {
    /// A pending problem, recorded now.
    pub fn new(
        id: impl Into<String>,
        statement: impl Into<String>,
        solution: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            statement: statement.into(),
            solution: solution.into(),
            outcome: ProblemOutcome::Pending,
            created: date::now_rfc3339(),
            concluded: None,
            notes: None,
            subskill: None,
        }
    }

    /// Tie the problem to a subskill.
    pub fn for_subskill(mut self, subskill: impl Into<String>) -> Self {
        self.subskill = Some(subskill.into());
        self
    }

    /// Whether the problem is still open.
    pub fn is_pending(&self) -> bool {
        self.outcome.is_pending()
    }
}

/// Every problem in `dir`, newest first.
pub fn read_problems(dir: &Path) -> Result<Vec<Problem>> {
    let mut problems = Vec::new();
    for path in paths::read_dir_sorted(dir)? {
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        if let Some(problem) = paths::read_json_opt::<Problem>(&path)? {
            problems.push(problem);
        }
    }
    problems.sort_by(|a, b| b.created.cmp(&a.created));
    Ok(problems)
}

/// Write a problem to `<dir>/<id>.json`, atomically.
pub fn save_problem(dir: &Path, problem: &Problem) -> Result<PathBuf> {
    if problem.id.trim().is_empty() {
        return Err(Error::Invalid("a problem needs an id".to_owned()));
    }
    paths::ensure_dir(dir)?;
    let path = dir.join(format!("{}.json", problem.id));
    paths::write_json(&path, problem)?;
    Ok(path)
}

/// Mark a problem concluded and write it back.
pub fn conclude_problem(
    dir: &Path,
    id: &str,
    outcome: ProblemOutcome,
    notes: Option<&str>,
) -> Result<Problem> {
    let now = date::now_rfc3339();
    conclude_problem_at(dir, id, outcome, notes, &now)
}

/// [`conclude_problem`] with the conclusion stamped at `now` (RFC 3339).
pub fn conclude_problem_at(
    dir: &Path,
    id: &str,
    outcome: ProblemOutcome,
    notes: Option<&str>,
    now: &str,
) -> Result<Problem> {
    let path = dir.join(format!("{id}.json"));
    let mut problem = paths::read_json_opt::<Problem>(&path)?
        .ok_or_else(|| Error::NotFound(format!("problem '{id}'")))?;
    problem.outcome = outcome;
    problem.concluded = Some(now.to_owned());
    if let Some(notes) = notes {
        problem.notes = Some(notes.to_owned());
    }
    paths::write_json(&path, &problem)?;
    Ok(problem)
}
