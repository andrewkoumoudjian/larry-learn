//! The question types `learn_ask` serves and the question dock renders (SOCRATIC.md §3.3–§3.4).
//!
//! One question at a time, one answer. The learner only ever sees [`QuestionView`], the projection
//! [`Question::view`] builds: no subskill, no committed answer, no rubric and no move — only the
//! four labels that tell them what kind of task they are being asked, and nothing that cues an
//! answer (SOCRATIC.md §3.4). Choice options are shuffled deterministically from the `question_id`,
//! so the same question always renders in the same order and a re-render never jumps.

use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::evidence::{EvidenceKind, EvidenceResult};

/// How many misses in a row unlock a direct explanation (`may_explain`), per SOCRATIC.md §3.3.
pub const MAY_EXPLAIN_AFTER: u32 = 2;

/// The Socratic move a question makes (SOCRATIC.md §3.3).
///
/// The move is recorded on the evidence and drives the level rules; it is deliberately absent from
/// [`QuestionView`], because a learner who sees "review" is no longer being tested cold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Move {
    /// Placement probing before any teaching.
    Diagnostic,
    /// Commit to an answer before seeing the mechanism.
    Predict,
    /// Say why, not just what.
    ExplainWhy,
    /// Find the flaw in a claim or a piece of code.
    FindFlaw,
    /// Use the idea on a concrete case.
    Apply,
    /// Link this to something already known.
    Connect,
    /// Defend the answer against a devil's advocate.
    Challenge,
    /// Recall cold, with nothing in front of them.
    Recall,
    /// An unannounced spaced re-test.
    Review,
    /// Teach it back as if the learner were the tutor.
    Teachback,
    /// The final mixed assessment, one question per subskill.
    Assessment,
    /// The mixed assessment's integrative problem, which spans the subskills.
    Integrative,
}

impl Move {
    /// The wire name, as `skill-map.json` evidence and the `learn_ask` input write it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Diagnostic => "diagnostic",
            Self::Predict => "predict",
            Self::ExplainWhy => "explain_why",
            Self::FindFlaw => "find_flaw",
            Self::Apply => "apply",
            Self::Connect => "connect",
            Self::Challenge => "challenge",
            Self::Recall => "recall",
            Self::Review => "review",
            Self::Teachback => "teachback",
            Self::Assessment => "assessment",
            Self::Integrative => "integrative",
        }
    }

    /// The label the learner may see, and `None` where naming the move would itself be a hint.
    ///
    /// Only the four moves whose task is not obvious to the learner from the prompt alone get a
    /// label (SOCRATIC.md §3.4).
    pub fn learner_label(self) -> Option<&'static str> {
        match self {
            Self::Predict => Some("Predict"),
            Self::FindFlaw => Some("Find the flaw"),
            Self::Teachback => Some("Explain it back"),
            Self::Apply => Some("Apply it"),
            Self::Diagnostic
            | Self::ExplainWhy
            | Self::Connect
            | Self::Challenge
            | Self::Recall
            | Self::Review
            | Self::Assessment
            | Self::Integrative => None,
        }
    }

    /// The evidence kind a graded answer to this move records.
    pub fn evidence_kind(self) -> EvidenceKind {
        match self {
            Self::Diagnostic => EvidenceKind::Diagnostic,
            Self::Recall => EvidenceKind::Recall,
            Self::Review => EvidenceKind::Review,
            Self::Teachback => EvidenceKind::Teachback,
            Self::Assessment => EvidenceKind::Assessment,
            Self::Integrative => EvidenceKind::Integrative,
            Self::Predict
            | Self::ExplainWhy
            | Self::FindFlaw
            | Self::Apply
            | Self::Connect
            | Self::Challenge => EvidenceKind::Check,
        }
    }
}

impl FromStr for Move {
    type Err = crate::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.trim() {
            "diagnostic" => Ok(Self::Diagnostic),
            "predict" => Ok(Self::Predict),
            "explain_why" => Ok(Self::ExplainWhy),
            "find_flaw" => Ok(Self::FindFlaw),
            "apply" => Ok(Self::Apply),
            "connect" => Ok(Self::Connect),
            "challenge" => Ok(Self::Challenge),
            "recall" => Ok(Self::Recall),
            "review" => Ok(Self::Review),
            "teachback" => Ok(Self::Teachback),
            "assessment" => Ok(Self::Assessment),
            "integrative" => Ok(Self::Integrative),
            other => Err(crate::Error::Invalid(format!("unknown move '{other}'"))),
        }
    }
}

/// The answer control the dock shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskKind {
    /// Pick from `options`; `correct` decides the automatic result.
    Choice,
    /// Free text, graded by the tutor.
    Free,
    /// A confidence rating on its own, asked before or beside another question.
    Confidence,
}

impl AskKind {
    /// The wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Choice => "choice",
            Self::Free => "free",
            Self::Confidence => "confidence",
        }
    }
}

impl FromStr for AskKind {
    type Err = crate::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.trim() {
            "choice" => Ok(Self::Choice),
            "free" => Ok(Self::Free),
            "confidence" => Ok(Self::Confidence),
            other => Err(crate::Error::Invalid(format!("unknown ask kind '{other}'"))),
        }
    }
}

/// One choice, as the learner sees it. `id` is what comes back in [`Answer::selected`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoiceOption {
    /// Stable id, unique inside the question.
    pub id: String,
    /// The rendered text.
    pub text: String,
}

impl ChoiceOption {
    /// An option with an id and its text.
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
        }
    }
}

/// One place in the subject's sources that a question points at: a short label the learner reads
/// (`§3.6 The Chain Rule, p. 278`) and the `larry-src:` link it opens
/// ([`crate::SourceTarget::to_link`]).
///
/// Pointing is not telling (`SOCRATIC.md` §1: what the tutor refuses to hand over is the answer,
/// not the place to read it). A reference under a question says *where* to look, so a learner who
/// is stuck reads the book instead of waiting for the tutor to lecture.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    /// What the chip says.
    pub label: String,
    /// The `larry-src:` link it opens.
    pub link: String,
}

impl Reference {
    /// A reference with its label and its link.
    pub fn new(label: impl Into<String>, link: impl Into<String>) -> Self {
        Self { label: label.into(), link: link.into() }
    }
}

/// One question, with the answer and the rubric committed before the learner sees it.
///
/// The whole struct is the tutor's record and the MCP result's source; the learner only ever gets
/// [`Question::view`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Question {
    /// Unique inside the objective; the id `learn_grade` is called with.
    pub question_id: String,
    /// Position in the objective's question stream, from [`crate::SkillMap::next_seq`]. The spacing
    /// rule counts from it.
    pub seq: u64,
    /// The subskill the question is about. Never shown to the learner.
    pub subskill: String,
    /// The Socratic move.
    #[serde(rename = "move")]
    pub r#move: Move,
    /// The answer control.
    pub kind: AskKind,
    /// The question itself, one question only.
    pub prompt: String,
    /// The choices, for [`AskKind::Choice`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ChoiceOption>,
    /// The ids of the correct options, for [`AskKind::Choice`]. Never shown to the learner.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub correct: Vec<String>,
    /// The model answer for a free-recall question, committed before the answer. Never shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_answer: Option<String>,
    /// What earns a pass on a free-recall question. Never shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rubric: Option<String>,
    /// An optional learner-facing widget (a code block, a diagram) for the dock to render.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget: Option<Value>,
    /// Where in the subject's sources the learner can read about this, as quiet chips under the
    /// prompt. Optional, and absent from every question written before it existed, so an old
    /// `skill-map.json` parses unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<Reference>,
}

impl Question {
    /// The id of the question posed as number `seq` of `objective_slug`: `<objective>-q<seq>`.
    ///
    /// `seq` is per objective ([`crate::SkillMap::next_seq`]), while a server remembers posed
    /// questions by id across every objective it serves, so the slug is part of the id. Every caller
    /// forms the id here, so the format is one thing rather than one per tool.
    pub fn id_for(objective_slug: &str, seq: u64) -> String {
        format!("{objective_slug}-q{seq}")
    }

    /// What the learner was told when they pressed *Just tell me*: the answer this question had
    /// committed before it was posed.
    ///
    /// It is the note the reveal is recorded with (SOCRATIC.md §3.4), so it reads as a telling in the
    /// evidence trail and in the save-state block: the free-text model answer, else the text of the
    /// correct choices, else only that an answer was given.
    pub fn revealed_summary(&self) -> String {
        self.reference_answer
            .clone()
            .or_else(|| {
                (!self.correct.is_empty()).then(|| {
                    self.options
                        .iter()
                        .filter(|option| self.correct.contains(&option.id))
                        .map(|option| option.text.clone())
                        .collect::<Vec<_>>()
                        .join("; ")
                })
            })
            .unwrap_or_else(|| "the answer was given".to_owned())
    }

    /// A question with the fields every caller must supply.
    pub fn new(
        question_id: impl Into<String>,
        seq: u64,
        subskill: impl Into<String>,
        r#move: Move,
        kind: AskKind,
        prompt: impl Into<String>,
    ) -> Self {
        Self {
            question_id: question_id.into(),
            seq,
            subskill: subskill.into(),
            r#move,
            kind,
            prompt: prompt.into(),
            options: Vec::new(),
            correct: Vec::new(),
            reference_answer: None,
            rubric: None,
            widget: None,
            refs: Vec::new(),
        }
    }

    /// Attach the choices.
    pub fn with_options(mut self, options: Vec<ChoiceOption>) -> Self {
        self.options = options;
        self
    }

    /// Attach the correct option ids.
    pub fn with_correct(mut self, correct: Vec<String>) -> Self {
        self.correct = correct;
        self
    }

    /// Commit the model answer for a free-recall question.
    pub fn with_reference_answer(mut self, answer: impl Into<String>) -> Self {
        self.reference_answer = Some(answer.into());
        self
    }

    /// Commit what earns a pass on a free-recall question.
    pub fn with_rubric(mut self, rubric: impl Into<String>) -> Self {
        self.rubric = Some(rubric.into());
        self
    }

    /// Attach the learner-facing widget.
    pub fn with_widget(mut self, widget: Value) -> Self {
        self.widget = Some(widget);
        self
    }

    /// Attach the places in the sources this question points at.
    pub fn with_refs(mut self, refs: Vec<Reference>) -> Self {
        self.refs = refs;
        self
    }

    /// The learner-safe projection: no subskill, no answer, no rubric, options shuffled.
    pub fn view(&self) -> QuestionView {
        QuestionView {
            question_id: self.question_id.clone(),
            seq: self.seq,
            label: self.r#move.learner_label().map(str::to_owned),
            kind: self.kind,
            prompt: self.prompt.clone(),
            options: shuffle(&self.question_id, &self.options),
            widget: self.widget.clone(),
            refs: self.refs.clone(),
        }
    }

    /// The automatic result of a choice answer, or `None` where a tutor has to grade it.
    ///
    /// All of the correct options and nothing else is a pass; a partly right choice is `Partial`,
    /// never `Pass` (a vague answer earns nothing, SOCRATIC.md §1.4).
    pub fn auto_result(&self, answer: &Answer) -> Option<EvidenceResult> {
        if self.kind != AskKind::Choice || self.correct.is_empty() || answer.selected.is_empty() {
            return None;
        }
        let chosen = &answer.selected;
        if chosen.len() == self.correct.len() && chosen.iter().all(|id| self.correct.contains(id)) {
            Some(EvidenceResult::Pass)
        } else if chosen.iter().any(|id| self.correct.contains(id)) {
            Some(EvidenceResult::Partial)
        } else {
            Some(EvidenceResult::Fail)
        }
    }
}

/// What the dock renders: one question, and nothing that could cue the answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionView {
    /// The id the answer comes back with.
    pub question_id: String,
    /// Position in the question stream, for ordering only.
    pub seq: u64,
    /// "Predict", "Find the flaw", "Explain it back", "Apply it", or nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Which control to show.
    pub kind: AskKind,
    /// The question.
    pub prompt: String,
    /// The choices, already shuffled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ChoiceOption>,
    /// The optional widget to render beside the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget: Option<Value>,
    /// Where to read about it, as quiet chips under the prompt. A place is not the answer: the
    /// tutor may always say where in the book to look (SOCRATIC.md §1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<Reference>,
}

/// The learner's answer to one question.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    /// The question answered.
    #[serde(default)]
    pub question_id: String,
    /// The free-text answer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The chosen option ids, in the order they were picked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected: Vec<String>,
    /// Working out, kept as the learner wrote it; never graded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    /// 1-5 confidence, when asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<u8>,
    /// "Just tell me": the learner asked to be told this one instead of answering it.
    #[serde(default)]
    pub revealed: bool,
}

impl Answer {
    /// An empty answer to `question_id`.
    pub fn new(question_id: impl Into<String>) -> Self {
        Self {
            question_id: question_id.into(),
            ..Self::default()
        }
    }

    /// The free-text answer.
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    /// The chosen options.
    pub fn with_selected(mut self, selected: Vec<String>) -> Self {
        self.selected = selected;
        self
    }

    /// The working out.
    pub fn with_thinking(mut self, thinking: impl Into<String>) -> Self {
        self.thinking = Some(thinking.into());
        self
    }

    /// The stated confidence, clamped to 1-5.
    pub fn with_confidence(mut self, confidence: u8) -> Self {
        self.confidence = Some(confidence.clamp(1, 5));
        self
    }

    /// The learner pressed *Just tell me*.
    pub fn revealed(mut self) -> Self {
        self.revealed = true;
        self
    }
}

/// What `learn_ask` returns once the learner has answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskOutcome {
    /// The question that was answered.
    pub question_id: String,
    /// Its position in the question stream.
    pub seq: u64,
    /// The answer, including the thinking field and confidence.
    pub answer: Answer,
    /// The automatic result of a choice answer, when the question had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_result: Option<EvidenceResult>,
    /// Consecutive non-passes on this subskill, counting this answer.
    #[serde(default)]
    pub misses_in_a_row: u32,
    /// Whether a direct explanation is now allowed: two misses in a row (elenchus, enforced).
    pub may_explain: bool,
}

impl AskOutcome {
    /// Build the outcome and compute `may_explain` from the misses.
    pub fn new(
        question: &Question,
        answer: Answer,
        auto_result: Option<EvidenceResult>,
        misses_in_a_row: u32,
    ) -> Self {
        Self {
            question_id: question.question_id.clone(),
            seq: question.seq,
            answer,
            auto_result,
            misses_in_a_row,
            may_explain: misses_in_a_row >= MAY_EXPLAIN_AFTER,
        }
    }
}

/// Shuffle the options deterministically from the question id: same question, same order.
fn shuffle(question_id: &str, options: &[ChoiceOption]) -> Vec<ChoiceOption> {
    let mut ordered: Vec<(u64, usize, &ChoiceOption)> = options
        .iter()
        .enumerate()
        .map(|(index, option)| (fnv1a(question_id, &option.id), index, option))
        .collect();
    ordered.sort_by_key(|(key, index, _)| (*key, *index));
    ordered
        .into_iter()
        .map(|(_, _, option)| option.clone())
        .collect()
}

/// FNV-1a over `<question_id>\0<option_id>`, so an option keeps its place for a question and moves
/// for a different one.
fn fnv1a(question_id: &str, option_id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in question_id.bytes().chain([0u8]).chain(option_id.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
