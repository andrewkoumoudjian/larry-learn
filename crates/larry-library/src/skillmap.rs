//! `skill-map.json`: the subskill tree, its levels, and the ASCII map the learner sees.
//!
//! Shape and rules come from PLAN.md §3.1 and SOCRATIC.md §3.1–§3.2; the rendering matches the
//! socratic-tutor doctrine in `larry-learn-refs/socratic-SKILL.md` (10-cell bars, `n/5`,
//! `* independent`, `<- current focus`). Beyond §3.1 the file carries `ask_seq` (the question
//! counter the spacing rule counts from) and `subskills[].misconceptions`; both are optional, so a
//! §3.1 file still parses.

use serde::{Deserialize, Serialize};

use crate::ask::{Move, Question};
use crate::date;
use crate::error::{Error, Result};
use crate::evidence::{
    self, CHALLENGE_DEFENDED_TAG, Evidence, EvidenceResult, ExplainReason, INTEGRATIVE_TAG,
    LevelChange, REVEALED_TAG, Refusal,
};
use crate::memory::{self, Memory};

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
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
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
    /// Errors the learner actually made, kept so review can attack them (SOCRATIC.md §3.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub misconceptions: Vec<Misconception>,
    /// The FSRS memory state: when this falls due, and how well it is remembered (VISION P2).
    /// Absent until something is graded, so a §3.1 file still parses; `last_reviewed`/`next_review`
    /// above are then a projection of it. A cache of `memory::replay(&evidence)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<Memory>,
}

/// One misconception the learner exposed, and when it was dissolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Misconception {
    /// The wrong idea, in the learner's own terms.
    pub text: String,
    /// The question that exposed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposed_by: Option<String>,
    /// When it was exposed, RFC 3339.
    pub at: String,
    /// When a later check showed it gone, RFC 3339. Absent while it still stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<String>,
}

impl Misconception {
    /// A misconception exposed now by `exposed_by`.
    pub fn new(text: impl Into<String>, exposed_by: Option<String>) -> Self {
        Self {
            text: text.into(),
            exposed_by,
            at: date::now_rfc3339(),
            resolved_at: None,
        }
    }

    /// Whether it still stands.
    pub fn is_open(&self) -> bool {
        self.resolved_at.is_none()
    }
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
            misconceptions: Vec::new(),
            memory: None,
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

    /// The chance the learner still recalls this subskill at `now` (RFC 3339, or `YYYY-MM-DD`).
    ///
    /// This is the memory model's answer, not the level's: a level 4 subskill reviewed a month ago
    /// can sit well under [`memory::DESIRED_RETENTION`] and need another review, while a level 1
    /// one reviewed yesterday does not. `0.0` when nothing was ever graded.
    pub fn retrievability(&self, now: &str) -> f64 {
        match (&self.memory, memory::instant(now)) {
            (Some(memory), Some(now)) => memory.retrievability(now),
            _ => 0.0,
        }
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
    /// The last question number handed out, so a question's `seq` is unique per objective
    /// (SOCRATIC.md §3.1). Missing in a file that predates questions; it starts at 0.
    #[serde(default)]
    pub ask_seq: u64,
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
            ask_seq: 0,
            updated: date::now_rfc3339(),
        }
    }

    /// The next question number for this objective; every `learn_ask` takes one.
    pub fn next_seq(&mut self) -> u64 {
        self.ask_seq = self.ask_seq.saturating_add(1);
        self.updated = date::now_rfc3339();
        self.ask_seq
    }

    /// Whether anything has been graded here. A legacy objective with evidence opens in
    /// `Learning`, not `Diagnosing`.
    pub fn has_graded_evidence(&self) -> bool {
        self.subskills
            .iter()
            .any(|subskill| subskill.evidence.iter().any(|entry| entry.result.is_some()))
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

    /// Subskills whose stored `next_review` day has arrived, oldest due first.
    ///
    /// The date-granularity view older readers use; [`SkillMap::due`] is the memory model's answer
    /// and the one a review queue should ask for. `next_review` is a projection of the memory, so
    /// the two agree on the day unless a subskill has no graded evidence yet.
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

    /// The subskills the memory model says are due at `now`, most overdue first.
    ///
    /// `now` is RFC 3339, or a bare `YYYY-MM-DD` for midnight UTC. This is the FSRS queue: a
    /// subskill falls due when its memory does, and [`Memory::overdue_days`] says how far past that
    /// moment it is (`0` while it is due today). A subskill with no graded evidence has no memory,
    /// so it is new rather than late and is never listed. A map written before the memory model
    /// falls back to its own `next_review` day, so an old file still answers.
    pub fn due(&self, now: &str) -> Vec<&Subskill> {
        let Some(now_secs) = memory::instant(now) else {
            return Vec::new();
        };
        let mut rows: Vec<(&Subskill, i64, i64)> = Vec::new();
        for subskill in &self.subskills {
            let due_secs = match &subskill.memory {
                Some(memory) => memory.due_secs(),
                None => subskill
                    .next_review
                    .as_deref()
                    .and_then(date::parse_ymd)
                    .map(|day| day * memory::SECS_PER_DAY),
            };
            let Some(due_secs) = due_secs.filter(|due| *due <= now_secs) else {
                continue;
            };
            rows.push((
                subskill,
                (now_secs - due_secs) / memory::SECS_PER_DAY,
                due_secs,
            ));
        }
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)).then(a.0.id.cmp(&b.0.id)));
        rows.into_iter().map(|(subskill, _, _)| subskill).collect()
    }

    /// Record an attempt and apply the review rule: a failed `review` lowers the level by one.
    ///
    /// The entry is also folded into the subskill's memory ([`memory::refresh`]): a graded entry
    /// moves the FSRS card and sets the review dates, while a `told` or imported entry leaves memory
    /// exactly where it was. A subskill with no graded evidence keeps the legacy interval for its
    /// level until the first check lands.
    pub fn apply_evidence(&mut self, subskill_id: &str, entry: Evidence) -> Result<LevelChange> {
        let today = date::today();
        let subskill = self
            .subskill_mut(subskill_id)
            .ok_or_else(|| Error::NotFound(format!("subskill '{subskill_id}'")))?;
        let from = subskill.level;
        let lowers = entry.kind == evidence::EvidenceKind::Review
            && entry.result == Some(evidence::EvidenceResult::Fail);
        if lowers {
            subskill.level = subskill.level.saturating_sub(1);
            subskill.last_level_change = Some(entry.at.clone());
        }
        subskill.evidence.push(entry);
        memory::refresh(subskill);
        if subskill.next_review.is_none() {
            subskill.last_reviewed = Some(today.clone());
            subskill.next_review = evidence::next_review_date(subskill.level, &today);
        }
        let to = subskill.level;
        self.updated = date::now_rfc3339();
        Ok(LevelChange { from, to })
    }

    /// Place a subskill at the level the placement diagnostic showed, recording that diagnostic as
    /// the evidence behind it (SOCRATIC.md §1.6, §3.3).
    ///
    /// **This is the only way a starting level above 0 is set.** A level that no question earned is
    /// a number the tutor answers to nobody, so a start above 0 carries a `diagnostic` entry: `note`
    /// says what the diagnostic showed and `session` where it was asked, and the entry is recorded
    /// with the level.
    ///
    /// The door closes as soon as the subskill has one graded check that is not a placement
    /// diagnostic ([`evidence::placement_open`]). From then on its level is earned, and only
    /// [`SkillMap::record_grade`] (a failed review) or [`SkillMap::request_raise`] may move it. Until
    /// then the level is still a start rather than a result, so a later diagnostic may correct it up
    /// or down, and a level carried in from a save-state block can be placed again.
    ///
    /// Level 0 records nothing: it is where every subskill starts, and a diagnostic `fail` there
    /// would count as a miss in a row and open the elenchus gate before the first real question.
    ///
    /// A placement is the record of the start, not a check at the new level:
    /// [`evidence::is_countable_pass`] never counts a diagnostic, so the raise to `level + 1` still
    /// needs two independent checks met after this moment.
    pub fn place(
        &mut self,
        subskill_id: &str,
        level: u8,
        note: Option<&str>,
        session: Option<&str>,
    ) -> Result<Placement> {
        if level > 5 {
            return Err(Error::Invalid(format!("level {level} is outside 0-5")));
        }
        let subskill = self
            .subskill_mut(subskill_id)
            .ok_or_else(|| Error::NotFound(format!("subskill '{subskill_id}'")))?;
        if !evidence::placement_open(subskill) {
            return Err(Error::Invalid(format!(
                "'{subskill_id}' has graded checks, so its level is earned now and cannot be placed again: earn the next level with request_raise, or record the failed check with record_grade"
            )));
        }
        if level == 0 {
            subskill.level = 0;
            self.updated = date::now_rfc3339();
            return Ok(Placement {
                level,
                evidence: None,
            });
        }
        let today = date::today();
        let mut entry = Evidence::new(
            evidence::EvidenceKind::Diagnostic,
            EvidenceResult::Pass,
            false,
        )
        .with_note(
            note.map(str::to_owned)
                .unwrap_or_else(|| format!("placement: started at level {level}")),
        );
        entry.session = session.map(str::to_owned);
        subskill.level = level;
        subskill.last_level_change = Some(entry.at.clone());
        subskill.evidence.push(entry.clone());
        memory::refresh(subskill);
        if subskill.next_review.is_none() {
            subskill.last_reviewed = Some(today.clone());
            subskill.next_review = evidence::next_review_date(level, &today);
        }
        self.updated = date::now_rfc3339();
        Ok(Placement {
            level,
            evidence: Some(entry),
        })
    }

    /// Raise a subskill to `to`, if the evidence earns it (see [`evidence::can_raise`]).
    ///
    /// A raise is a level event, not a memory event: the memory model is untouched (no new evidence
    /// was recorded), only its date projection is kept in step. A subskill with no memory falls back
    /// to the legacy interval for its new level.
    pub fn raise(&mut self, subskill_id: &str, to: u8) -> std::result::Result<(), Refusal> {
        let now = date::now_rfc3339();
        let today = date::today();
        let subskill = self
            .subskill_mut(subskill_id)
            .ok_or_else(|| Refusal::UnknownSubskill(subskill_id.to_owned()))?;
        evidence::can_raise(subskill, to)?;
        subskill.level = to;
        subskill.last_level_change = Some(now);
        memory::refresh(subskill);
        if subskill.next_review.is_none() {
            subskill.last_reviewed = Some(today.clone());
            subskill.next_review = evidence::next_review_date(to, &today);
        }
        self.updated = date::now_rfc3339();
        Ok(())
    }

    /// Request ONE level of raise for a subskill: exactly the level above the current one, earned by
    /// the evidence (SOCRATIC.md §3.2–§3.3).
    ///
    /// This is the whole of the raise rule, so every caller shares it. `to` must be `current + 1`:
    /// the current level is [`Refusal::NotHigher`] (asking again is not a raise) and anything else is
    /// [`Refusal::OneStepAtATime`]. A raise therefore never lowers a level, and lowering is not
    /// representable here at all — a level goes down only inside [`SkillMap::record_grade`], where a
    /// failed review costs the level it failed to prove. What is left is [`evidence::can_raise`],
    /// whose refusal names the pass or check still missing.
    ///
    /// `_session` names the sitting that asked. A raise writes no evidence — a `told`-like entry for
    /// it would anchor the spacing rule and make the next pass look prompted — so there is nowhere to
    /// stamp it; it stays in the signature because every level event is asked for from a sitting, and
    /// a caller must not be able to drop the sitting from the call.
    pub fn request_raise(
        &mut self,
        subskill_id: &str,
        to: u8,
        _session: Option<&str>,
    ) -> std::result::Result<LevelChange, Refusal> {
        let from = self
            .subskill(subskill_id)
            .ok_or_else(|| Refusal::UnknownSubskill(subskill_id.to_owned()))?
            .level;
        if to <= from {
            return Err(Refusal::NotHigher { from, to });
        }
        if to != from + 1 {
            return Err(Refusal::OneStepAtATime { from, to });
        }
        self.raise(subskill_id, to)?;
        Ok(LevelChange { from, to })
    }

    /// Record the evidence for one graded question, and apply the review rule.
    ///
    /// The move chooses the evidence kind; `prompted` is computed by [`evidence::is_spaced`], never
    /// taken from the caller; a challenge that survived the push is tagged `challenge_defended` and
    /// the assessment's integrative problem `integrative`. A failed `review` lowers the level by one,
    /// and an exposed misconception is logged (SOCRATIC.md §3.1–§3.2). The entry also moves the
    /// subskill's memory once ([`memory::refresh`]), so the level and the review date are decided
    /// from the same question.
    pub fn record_grade(
        &mut self,
        question: &Question,
        result: EvidenceResult,
        note: Option<&str>,
        misconception: Option<&str>,
        session: Option<&str>,
    ) -> Result<GradeOutcome> {
        let subskill = self
            .subskill(&question.subskill)
            .ok_or_else(|| Error::NotFound(format!("subskill '{}'", question.subskill)))?;
        let mut entry = Evidence::new(question.r#move.evidence_kind(), result, false)
            .with_question(&question.question_id, question.seq, question.r#move);
        if let Some(note) = note {
            entry.note = Some(note.to_owned());
        }
        entry.session = session.map(str::to_owned);
        if question.r#move == Move::Integrative {
            entry.tags.push(INTEGRATIVE_TAG.to_owned());
        }
        if question.r#move == Move::Challenge && result == EvidenceResult::Pass {
            entry.tags.push(CHALLENGE_DEFENDED_TAG.to_owned());
        }
        let spaced = entry.seq.is_some() && evidence::is_spaced(subskill, &entry);
        entry.prompted = !spaced;
        let level_change = self.apply_evidence(&question.subskill, entry.clone())?;
        if let Some(text) = misconception {
            let subskill = self
                .subskill_mut(&question.subskill)
                .ok_or_else(|| Error::NotFound(format!("subskill '{}'", question.subskill)))?;
            subskill
                .misconceptions
                .push(Misconception::new(text, Some(question.question_id.clone())));
        }
        let map_ascii = self.render_ascii();
        let memory = self
            .subskill(&question.subskill)
            .and_then(|subskill| subskill.memory.clone());
        Ok(GradeOutcome {
            evidence: entry,
            level_change,
            memory,
            map_ascii,
        })
    }

    /// Record that the tutor told the learner this, or that the learner pressed *Just tell me*.
    ///
    /// A telling is not graded and changes no level; it is the anchor the spacing rule counts from.
    /// `seq` comes from [`SkillMap::next_seq`], so it takes a place in the question stream.
    pub fn record_told(
        &mut self,
        subskill_id: &str,
        reason: ExplainReason,
        summary: &str,
        session: Option<&str>,
        seq: u64,
    ) -> Result<Evidence> {
        let mut entry = Evidence::told(reason, summary);
        entry.seq = (seq > 0).then_some(seq);
        entry.session = session.map(str::to_owned);
        if reason == ExplainReason::LearnerRequested {
            entry.tags.push(REVEALED_TAG.to_owned());
        }
        let subskill = self
            .subskill_mut(subskill_id)
            .ok_or_else(|| Error::NotFound(format!("subskill '{subskill_id}'")))?;
        subskill.evidence.push(entry.clone());
        self.updated = date::now_rfc3339();
        Ok(entry)
    }

    /// Record *Just tell me*: the learner asked to be told the answer to `question` instead of
    /// answering it (SOCRATIC.md §3.4).
    ///
    /// The record is a `told` entry at the question's own `seq`, tagged `revealed` and carrying what
    /// was told, so the spacing rule counts the telling from where the question stood and no later
    /// pass is mistaken for unprompted recall (§3.2). It is not graded and moves no level.
    pub fn record_reveal(&mut self, question: &Question, session: Option<&str>) -> Result<Evidence> {
        let summary = format!("just tell me: {}", question.revealed_summary());
        self.record_told(
            &question.subskill,
            ExplainReason::LearnerRequested,
            &summary,
            session,
            question.seq,
        )
    }

    /// Consecutive misses on a subskill, counting back from the newest entry.
    ///
    /// A telling or an imported entry is neither a miss nor a pass, so it is skipped; a pass ends
    /// the run. `may_explain` opens at two (`larry_mcp::learn_explain` enforces it).
    pub fn misses_in_a_row(&self, subskill_id: &str) -> u32 {
        let Some(subskill) = self.subskill(subskill_id) else {
            return 0;
        };
        let mut misses = 0;
        for entry in subskill.evidence.iter().rev() {
            match entry.result {
                Some(EvidenceResult::Pass) => break,
                Some(EvidenceResult::Partial | EvidenceResult::Fail) => misses += 1,
                None => {}
            }
        }
        misses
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

/// What a placement did: the level the subskill now starts at, and the diagnostic entry recorded for
/// it.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    /// The level the subskill now starts at, 0-5.
    pub level: u8,
    /// The diagnostic entry behind a start above 0; absent for level 0, which records nothing.
    pub evidence: Option<Evidence>,
}

/// What one graded question did to the map: the evidence as recorded, the level move, the memory it
/// left behind, and the re-rendered ASCII map for the tool result and the UI.
#[derive(Debug, Clone, PartialEq)]
pub struct GradeOutcome {
    /// The entry, with its computed `prompted`, its `seq` and its move.
    pub evidence: Evidence,
    /// Level before and after the entry.
    pub level_change: LevelChange,
    /// The subskill's memory after the entry, absent only when nothing was ever graded.
    pub memory: Option<Memory>,
    /// The map, re-rendered after the entry.
    pub map_ascii: String,
}

impl GradeOutcome {
    /// Whether the level moved (a review fail is the only automatic move).
    pub fn changed(&self) -> bool {
        self.level_change.changed()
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
