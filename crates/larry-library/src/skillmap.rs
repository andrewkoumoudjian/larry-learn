//! `skill-map.json`: the subskill tree, its levels, and the ASCII map the learner sees.
//!
//! Shape and rules come from PLAN.md §3.1; the rendering matches the socratic-tutor doctrine in
//! `larry-learn-refs/socratic-SKILL.md` (10-cell bars, `n/5`, `* independent`, `<- current focus`).

use serde::{Deserialize, Serialize};

use crate::date;
use crate::error::{Error, Result};
use crate::evidence::{self, Evidence, LevelChange, Refusal};

/// Level names, indexed by level. The doctrine's own wording.
pub const LEVEL_LABELS: [&str; 6] = [
    "unaware",
    "heard of it",
    "can follow along",
    "can do with help",
    "can do independently",
    "can teach it / handle edge cases",
];

/// The name of a level, 0-5.
pub fn level_label(level: u8) -> &'static str {
    LEVEL_LABELS[usize::from(level.min(5))]
}

/// One subskill of the objective, at the level the evidence supports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subskill {
    /// Stable id inside the map, used by every writer.
    pub id: String,
    /// The learner-facing name.
    pub name: String,
    /// The parent subskill's id, for a two-level tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Level 0-5.
    pub level: u8,
    /// Every recorded attempt, oldest first.
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    /// The last day this was tested, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reviewed: Option<String>,
    /// The next day it falls due, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_review: Option<String>,
    /// When the level last moved, RFC 3339. Only evidence after it can earn the next level.
    /// Added to PLAN.md §3.1, which has no such field and no other way to mean "after the last
    /// level change"; the value stays absent in a file that predates it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_level_change: Option<String>,
}

impl Subskill {
    /// A subskill at level 0 with no evidence.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            parent: None,
            level: 0,
            evidence: Vec::new(),
            last_reviewed: None,
            next_review: None,
            last_level_change: None,
        }
    }

    /// Place the subskill under a parent.
    pub fn with_parent(mut self, parent: impl Into<String>) -> Self {
        self.parent = Some(parent.into());
        self
    }

    /// Whether the subskill has reached `target`.
    pub fn is_mastered(&self, target: u8) -> bool {
        self.level >= target
    }
}

/// The objective's skill map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillMap {
    /// File format version, always 1 today.
    #[serde(default = "default_version")]
    pub version: u32,
    /// The objective's topic, as shown in the map header.
    pub topic: String,
    /// The level every subskill has to reach, default 4.
    #[serde(default = "default_target_level")]
    pub target_level: u8,
    /// The subskills, in display order.
    #[serde(default)]
    pub subskills: Vec<Subskill>,
    /// Last write, RFC 3339.
    #[serde(default = "date::now_rfc3339")]
    pub updated: String,
}

fn default_version() -> u32 {
    1
}

fn default_target_level() -> u8 {
    4
}

impl SkillMap {
    /// An empty map for `topic`.
    pub fn new(topic: impl Into<String>, target_level: u8) -> Self {
        Self {
            version: 1,
            topic: topic.into(),
            target_level: target_level.min(5),
            subskills: Vec::new(),
            updated: date::now_rfc3339(),
        }
    }

    /// A subskill by id.
    pub fn subskill(&self, id: &str) -> Option<&Subskill> {
        self.subskills.iter().find(|subskill| subskill.id == id)
    }

    /// A mutable subskill by id.
    pub fn subskill_mut(&mut self, id: &str) -> Option<&mut Subskill> {
        self.subskills.iter_mut().find(|subskill| subskill.id == id)
    }

    /// Add a subskill at level 0. Duplicate ids and unknown parents are rejected.
    pub fn add_subskill(
        &mut self,
        id: &str,
        name: &str,
        parent: Option<&str>,
    ) -> Result<&mut Subskill> {
        if self.subskill(id).is_some() {
            return Err(Error::Invalid(format!(
                "subskill '{id}' already in the map"
            )));
        }
        if let Some(parent) = parent
            && self.subskill(parent).is_none()
        {
            return Err(Error::Invalid(format!(
                "parent subskill '{parent}' is not in the map"
            )));
        }
        let mut subskill = Subskill::new(id, name);
        subskill.parent = parent.map(str::to_owned);
        self.subskills.push(subskill);
        self.updated = date::now_rfc3339();
        self.subskills
            .last_mut()
            .ok_or_else(|| Error::Invalid("subskill push did not land".to_owned()))
    }

    /// The mean level as a percentage of level 5, rounded. An empty map is 0.
    pub fn overall_percent(&self) -> u32 {
        if self.subskills.is_empty() {
            return 0;
        }
        let sum: u32 = self
            .subskills
            .iter()
            .map(|subskill| u32::from(subskill.level.min(5)))
            .sum();
        let total = 5 * self.subskills.len() as u32;
        (sum * 100 + total / 2) / total
    }

    /// Whether every subskill has reached the target level.
    pub fn is_mastered(&self) -> bool {
        !self.subskills.is_empty()
            && self
                .subskills
                .iter()
                .all(|subskill| subskill.is_mastered(self.target_level))
    }

    /// Subskills whose review is due on or before `today`, oldest due first.
    pub fn due_reviews(&self, today: &str) -> Vec<&Subskill> {
        let mut due: Vec<&Subskill> = self
            .subskills
            .iter()
            .filter(|subskill| {
                subskill
                    .next_review
                    .as_deref()
                    .is_some_and(|next| next <= today)
            })
            .collect();
        due.sort_by(|a, b| a.next_review.cmp(&b.next_review));
        due
    }

    /// Record an attempt and apply the review rule: a failed `review` lowers the level by one.
    ///
    /// `last_reviewed` becomes today and `next_review` follows the interval for the resulting level.
    pub fn apply_evidence(&mut self, subskill_id: &str, entry: Evidence) -> Result<LevelChange> {
        let today = date::today();
        let subskill = self
            .subskill_mut(subskill_id)
            .ok_or_else(|| Error::NotFound(format!("subskill '{subskill_id}'")))?;
        let from = subskill.level;
        let lowers = entry.kind == evidence::EvidenceKind::Review
            && entry.result == evidence::EvidenceResult::Fail;
        if lowers {
            subskill.level = subskill.level.saturating_sub(1);
            subskill.last_level_change = Some(entry.at.clone());
        }
        subskill.evidence.push(entry);
        subskill.last_reviewed = Some(today.clone());
        subskill.next_review = evidence::next_review_date(subskill.level, &today);
        let to = subskill.level;
        self.updated = date::now_rfc3339();
        Ok(LevelChange { from, to })
    }

    /// Raise a subskill to `to`, if the evidence earns it (see [`evidence::can_raise`]).
    pub fn raise(&mut self, subskill_id: &str, to: u8) -> std::result::Result<(), Refusal> {
        let now = date::now_rfc3339();
        let today = date::today();
        let subskill = self
            .subskill_mut(subskill_id)
            .ok_or_else(|| Refusal::UnknownSubskill(subskill_id.to_owned()))?;
        evidence::can_raise(subskill, to)?;
        subskill.level = to;
        subskill.last_level_change = Some(now);
        subskill.last_reviewed = Some(today.clone());
        subskill.next_review = evidence::next_review_date(to, &today);
        self.updated = date::now_rfc3339();
        Ok(())
    }

    /// The map in the socratic doctrine's ASCII form.
    ///
    /// Ten cells per bar (`█` done, `░` to go), level as `n/5`, `* independent` once a subskill is
    /// at level 4 or above, and `<- current focus` on the first subskill below the target level.
    pub fn render_ascii(&self) -> String {
        let rule = "-".repeat(65);
        let mut out = String::new();
        let header = format!("Topic: {}", self.topic);
        out.push_str(&format!(
            "{:<40} overall: {} {:>3}%\n",
            truncate(&header, 40),
            bar(self.overall_percent()),
            self.overall_percent()
        ));
        out.push_str(&rule);
        out.push('\n');
        let focus = self
            .subskills
            .iter()
            .find(|subskill| subskill.level < self.target_level)
            .map(|subskill| subskill.id.as_str());
        for subskill in &self.subskills {
            let cells = usize::from(subskill.level.min(5)) * 2;
            let mut line = format!(
                "{:<21}  {}  {}/5",
                truncate(&subskill.name, 21),
                bracketed(cells),
                subskill.level.min(5)
            );
            if subskill.level >= 4 {
                line.push_str("  * independent");
            }
            if focus == Some(subskill.id.as_str()) {
                line.push_str("  <- current focus");
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out.push_str(&rule);
        out.push('\n');
        out.push_str("0 unaware · 1 heard of it · 2 can follow along · 3 can do with help\n");
        out.push_str("4 can do independently · 5 can teach it / handle edge cases\n");
        out
    }
}

/// A percentage as a ten-cell bar, unbracketed: the overall header's shape.
pub fn bar(percent: u32) -> String {
    bar_cells((percent.min(100) as usize + 5) / 10)
}

/// The same bar inside brackets: a subskill row's shape.
fn bracketed(filled: usize) -> String {
    format!("[{}]", bar_cells(filled))
}

fn bar_cells(filled: usize) -> String {
    let filled = filled.min(10);
    format!("{}{}", "█".repeat(filled), "░".repeat(10 - filled))
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(width.saturating_sub(1)).collect();
    cut.push('…');
    cut
}
