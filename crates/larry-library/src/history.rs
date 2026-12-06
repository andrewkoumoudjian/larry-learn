//! The writers that take the instant as a parameter: one `_at` variant per level event, so a
//! recorded history can be replayed or authored deterministically (`docs/larry/LIBRARY_FORMAT.md`
//! §2).
//!
//! The plain method on [`SkillMap`] is the one the tools call and passes `date::now_rfc3339()`; the
//! `_at` variant is what a fixture, an import or a replay passes its own clock to. They live here,
//! apart from the level rules, so the rules read as rules and the clock reads as the clock. Every
//! instant a writer stamps comes from `now`, never from a second clock read, so two entries written
//! by one call cannot straddle a second boundary.

use crate::ask::{Move, Question};
use crate::date;
use crate::error::{Error, Result};
use crate::evidence::{
    self, CHALLENGE_DEFENDED_TAG, EDGE_CASE_TAG, Evidence, EvidenceResult, ExplainReason,
    INTEGRATIVE_TAG, LevelChange, REVEALED_TAG, Refusal,
};
use crate::memory;
use crate::skillmap::{GradeOutcome, Grading, Misconception, Placement, SkillMap};

impl SkillMap {
    /// [`SkillMap::apply_evidence`] with the write stamped at `now` (RFC 3339) instead of the wall
    /// clock, so a history recorded in the past replays deterministically.
    pub fn apply_evidence_at(
        &mut self,
        subskill_id: &str,
        entry: Evidence,
        now: &str,
    ) -> Result<LevelChange> {
        let today = day_of(now);
        let previous = self
            .subskill(subskill_id)
            .and_then(|subskill| subskill.last_level_change_seq)
            .unwrap_or(0);
        let change_seq = Some(
            entry
                .seq
                .unwrap_or_else(|| met_seq(self))
                .max(previous),
        );
        let subskill = self
            .subskill_mut(subskill_id)
            .ok_or_else(|| Error::NotFound(format!("subskill '{subskill_id}'")))?;
        let from = subskill.level;
        let lowers = entry.kind == evidence::EvidenceKind::Review
            && entry.result == Some(evidence::EvidenceResult::Fail);
        if lowers {
            subskill.level = subskill.level.saturating_sub(1);
            subskill.last_level_change = Some(entry.at.clone());
            subskill.last_level_change_seq = change_seq;
        }
        subskill.evidence.push(entry);
        memory::refresh(subskill);
        if subskill.next_review.is_none() {
            subskill.last_reviewed = Some(today.clone());
            subskill.next_review = evidence::next_review_date(subskill.level, &today);
        }
        let to = subskill.level;
        self.updated = now.to_owned();
        Ok(LevelChange { from, to })
    }

    /// [`SkillMap::place`] with the diagnostic and the level change stamped at `now` (RFC 3339)
    /// instead of the wall clock.
    pub fn place_at(
        &mut self,
        subskill_id: &str,
        level: u8,
        note: Option<&str>,
        session: Option<&str>,
        now: &str,
    ) -> Result<Placement> {
        if level > 5 {
            return Err(Error::Invalid(format!("level {level} is outside 0-5")));
        }
        let edge = met_seq(self);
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
            self.updated = now.to_owned();
            return Ok(Placement {
                level,
                evidence: None,
            });
        }
        let today = day_of(now);
        let mut entry = Evidence::new_at(
            evidence::EvidenceKind::Diagnostic,
            EvidenceResult::Pass,
            false,
            now,
        )
        .with_note(
            note.map(str::to_owned)
                .unwrap_or_else(|| format!("placement: started at level {level}")),
        );
        entry.session = memory::sitting(session).map(str::to_owned);
        // The diagnostic sits at the change's own position in the question stream, so the level it
        // earned can never be raised by the evidence that justified it (§3.2): `since_last_change`
        // wants a strictly greater `seq`, and this one is equal.
        entry.seq = Some(edge);
        subskill.level = level;
        subskill.last_level_change = Some(entry.at.clone());
        subskill.last_level_change_seq = Some(edge);
        subskill.evidence.push(entry.clone());
        memory::refresh(subskill);
        if subskill.next_review.is_none() {
            subskill.last_reviewed = Some(today.clone());
            subskill.next_review = evidence::next_review_date(level, &today);
        }
        self.updated = now.to_owned();
        Ok(Placement {
            level,
            evidence: Some(entry),
        })
    }

    /// [`SkillMap::raise`] with the level change stamped at `now` (RFC 3339) instead of the wall
    /// clock.
    pub fn raise_at(
        &mut self,
        subskill_id: &str,
        to: u8,
        now: &str,
    ) -> std::result::Result<(), Refusal> {
        let today = day_of(now);
        let edge = met_seq(self);
        let subskill = self
            .subskill_mut(subskill_id)
            .ok_or_else(|| Refusal::UnknownSubskill(subskill_id.to_owned()))?;
        evidence::can_raise(subskill, to)?;
        subskill.level = to;
        subskill.last_level_change = Some(now.to_owned());
        subskill.last_level_change_seq = Some(edge);
        memory::refresh(subskill);
        if subskill.next_review.is_none() {
            subskill.last_reviewed = Some(today.clone());
            subskill.next_review = evidence::next_review_date(to, &today);
        }
        self.updated = now.to_owned();
        Ok(())
    }

    /// [`SkillMap::request_raise`] with the level change stamped at `now` (RFC 3339).
    pub fn request_raise_at(
        &mut self,
        subskill_id: &str,
        to: u8,
        _session: Option<&str>,
        now: &str,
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
        self.raise_at(subskill_id, to, now)?;
        Ok(LevelChange { from, to })
    }

    /// [`SkillMap::record_grade`] with the entry stamped at `now` (RFC 3339), and with the
    /// adversarial `edge_case` tag among the grade's own inputs instead of a field a caller patches
    /// onto the entry afterwards.
    ///
    /// The tags a move implies stay the map's business: a `challenge` that passed is
    /// `challenge_defended`, the assessment's integrative problem `integrative`. What the tutor saw —
    /// the result, the note, the misconception, whether this was the edge case — is the caller's,
    /// and it arrives as one [`Grading`] rather than as six loose arguments.
    pub fn record_grade_at(
        &mut self,
        question: &Question,
        grading: &Grading<'_>,
        session: Option<&str>,
        now: &str,
    ) -> Result<GradeOutcome> {
        let subskill = self
            .subskill(&question.subskill)
            .ok_or_else(|| Error::NotFound(format!("subskill '{}'", question.subskill)))?;
        let mut entry = Evidence::new_at(
            question.r#move.evidence_kind(),
            grading.result,
            false,
            now,
        )
        .with_question(&question.question_id, question.seq, question.r#move);
        if let Some(note) = grading.note {
            entry.note = Some(note.to_owned());
        }
        entry.session = memory::sitting(session).map(str::to_owned);
        if question.r#move == Move::Integrative {
            entry.tags.push(INTEGRATIVE_TAG.to_owned());
        }
        if question.r#move == Move::Challenge && grading.result == EvidenceResult::Pass {
            entry.tags.push(CHALLENGE_DEFENDED_TAG.to_owned());
        }
        if grading.edge_case {
            entry.tags.push(EDGE_CASE_TAG.to_owned());
        }
        let spaced = entry.seq.is_some() && evidence::is_spaced(subskill, &entry);
        entry.prompted = !spaced;
        let level_change = self.apply_evidence_at(&question.subskill, entry.clone(), now)?;
        if let Some(text) = grading.misconception {
            let subskill = self
                .subskill_mut(&question.subskill)
                .ok_or_else(|| Error::NotFound(format!("subskill '{}'", question.subskill)))?;
            subskill
                .misconceptions
                .push(Misconception::new_at(text, Some(question.question_id.clone()), now));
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

    /// [`SkillMap::record_told`] with the telling stamped at `now` (RFC 3339) instead of the wall
    /// clock.
    ///
    /// *Just tell me* is the one telling that moves memory: the learner said they could not get
    /// there, which FSRS rates `Again` ([`memory::ReviewRating::of`]). The card therefore moves here,
    /// with the entry that moved it — otherwise the trail would hold a rated `told` while the stored
    /// [`memory::Memory`] and the review dates beside it still described the state before the reveal,
    /// and the next `refresh` would silently disagree with the file. `refresh` also re-points
    /// `last_reviewed`/`next_review` at the recomputed schedule, so the review queue sees the lapse at
    /// once instead of after the next graded answer. An ordinary telling stays out of the model: an
    /// explanation must never buy stability.
    pub fn record_told_at(
        &mut self,
        subskill_id: &str,
        reason: ExplainReason,
        summary: &str,
        session: Option<&str>,
        seq: u64,
        now: &str,
    ) -> Result<Evidence> {
        let mut entry = Evidence::told_at(reason, summary, now);
        entry.seq = (seq > 0).then_some(seq);
        entry.session = memory::sitting(session).map(str::to_owned);
        if reason == ExplainReason::LearnerRequested {
            entry.tags.push(REVEALED_TAG.to_owned());
        }
        let subskill = self
            .subskill_mut(subskill_id)
            .ok_or_else(|| Error::NotFound(format!("subskill '{subskill_id}'")))?;
        subskill.evidence.push(entry.clone());
        if entry.has_tag(REVEALED_TAG) {
            memory::refresh(subskill);
        }
        self.updated = now.to_owned();
        Ok(entry)
    }

    /// [`SkillMap::record_reveal`] stamped at `now` (RFC 3339).
    ///
    /// A reveal is a `told` entry tagged `revealed` at the question's own position in the stream, so
    /// [`SkillMap::record_told_at`] owns the write — including the memory step the `Again` rating
    /// earns.
    pub fn record_reveal_at(
        &mut self,
        question: &Question,
        session: Option<&str>,
        now: &str,
    ) -> Result<Evidence> {
        let summary = format!("just tell me: {}", question.revealed_summary());
        self.record_told_at(
            &question.subskill,
            ExplainReason::LearnerRequested,
            &summary,
            session,
            question.seq,
            now,
        )
    }

    /// Close a misconception a later check dissolved (SOCRATIC.md §3.1): the answer to
    /// `by_question` showed that the idea `exposed_by` named no longer stands.
    ///
    /// The pair of ids is what makes the record checkable — `exposed_by` is the question that
    /// exposed the idea and `by_question` the one that dissolved it, so both can be read out of the
    /// trail. Only an open misconception can be closed, and only through the id that exposed it:
    /// `Misconception::resolved_at` had no writer before this.
    pub fn resolve_misconception(
        &mut self,
        subskill_id: &str,
        exposed_by: &str,
        by_question: &str,
        now: &str,
    ) -> Result<()> {
        let subskill = self
            .subskill_mut(subskill_id)
            .ok_or_else(|| Error::NotFound(format!("subskill '{subskill_id}'")))?;
        let Some(misconception) = subskill
            .misconceptions
            .iter_mut()
            .find(|misconception| {
                misconception.is_open() && misconception.exposed_by.as_deref() == Some(exposed_by)
            })
        else {
            return Err(Error::Invalid(format!(
                "no open misconception on '{subskill_id}' was exposed by '{exposed_by}'"
            )));
        };
        misconception.resolve_at(by_question, now);
        self.updated = now.to_owned();
        Ok(())
    }
}

/// The newest question the learner has met: the objective's counter, or the newest `seq` in the
/// trail, whichever is further along.
///
/// The counter is the honest answer for a library-written history ([`crate::SkillMap::next_seq`]
/// hands out every question). The trail keeps a caller that builds its evidence by hand — a fixture,
/// an import, a replay — from opening the window by forgetting to advance the counter: a level
/// change still lands after everything already recorded.
fn met_seq(map: &SkillMap) -> u64 {
    let trail = map
        .subskills
        .iter()
        .flat_map(|subskill| &subskill.evidence)
        .filter_map(|entry| entry.seq)
        .max()
        .unwrap_or(0);
    map.ask_seq.max(trail)
}

/// `YYYY-MM-DD` for an RFC 3339 instant: the day-granular dates a review schedule is kept in.
fn day_of(now: &str) -> String {
    date::parse_rfc3339_secs(now)
        .map(|secs| date::ymd_from_days(secs.div_euclid(memory::SECS_PER_DAY)))
        .unwrap_or_else(date::today)
}
