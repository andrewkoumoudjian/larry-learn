//! `learn_ask`: pose ONE Socratic question and block until the learner answers in Larry's dock
//! (SOCRATIC.md §3.3). The answer and the rubric are committed before they see the question; the
//! learner only ever sees the safe view.

use std::time::Duration;

use larry_library::ask::{AskKind, ChoiceOption, Move, Question};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool, skill_map_json};
use crate::ask::Settled;
use crate::error::{Error, Result};

pub const TOOL: Tool = Tool {
    name: "learn_ask",
    title: "Ask the learner",
    description: "Ask the learner ONE question and block until they answer in Larry's dock. Pick the \
                  `move` (diagnostic, predict, explain_why, find_flaw, apply, connect, challenge, \
                  recall, review, teachback, assessment, integrative), the `kind` (choice, free, \
                  confidence) and the `subskill` it tests. Commit the answer BEFORE asking: `correct` \
                  for a choice, `reference_answer` and `rubric` for a free question — the dock hides \
                  them until they answer. One question only, no hints, no example answer, nothing \
                  after it. `refs` is optional: when the question is about a place in the book, pass \
                  `[{ label, link }]` from the `link` learn_source_search returned, and the dock \
                  shows a quiet chip under the prompt that opens that page. It points at where to \
                  read, never at the answer. Returns the answer, their thinking and confidence, the \
                  automatic result for a choice, the streak of misses, and `may_explain`: after two \
                  misses in a row a direct explanation is allowed, and only then. Grade every answer \
                  with learn_grade.",
    schema,
    run,
    read_only: false,
};

fn schema() -> Value {
    super::schema_of::<Args>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OptionArg {
    /// Stable id returned in the answer; unique inside the question.
    id: String,
    /// The option as the learner reads it: a bare claim, no reasoning.
    text: String,
}

/// One place in the subject's sources the question points at: what the chip says, and the
/// `larry-src:` link it opens (the `link` `learn_source_search` returns).
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RefArg {
    /// What the chip says: `§3.6 The Chain Rule, p. 278`.
    label: String,
    /// The `larry-src:` link it opens.
    link: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Args {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The skill-map subskill this question tests.
    subskill: String,
    /// diagnostic | predict | explain_why | find_flaw | apply | connect | challenge | recall | \
    /// review | teachback | assessment | integrative
    #[serde(rename = "move")]
    move_: String,
    /// choice | free | confidence
    kind: String,
    /// The one question. No answer, no hint, no example.
    prompt: String,
    /// 2-10 options for a choice question.
    #[serde(default)]
    options: Vec<OptionArg>,
    /// The ids of the correct option(s) for a choice question, committed now.
    #[serde(default)]
    correct: Vec<String>,
    /// free: the model answer, committed now and hidden from the learner until they answer.
    #[serde(default)]
    reference_answer: Option<String>,
    /// free: what earns a pass, committed now (the strict reading of the reference answer).
    #[serde(default)]
    rubric: Option<String>,
    /// An optional learner-facing widget: a code block, a table, a diagram.
    #[serde(default)]
    widget: Option<Value>,
    /// Where to read about this, when the question is about a place in the book: `[{ label, link }]`
    /// from a `learn_source_search` hit's own `link`. Optional, and never the answer.
    #[serde(default)]
    refs: Vec<RefArg>,
    /// How long to wait for an answer, in seconds (5-3600; default the app's timeout).
    #[serde(default)]
    timeout_seconds: Option<u64>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_ask";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    let mut map = objective.skill_map().map_err(|e| Error::tool("learn_ask", e))?;
    if map.subskill(&args.subskill).is_none() {
        return Err(Error::new(format!(
            "learn_ask: `{}` is not a subskill of this objective ({}); use one of those ids",
            args.subskill,
            map.subskills.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")
        )));
    }
    let r#move = args.move_.trim().parse::<Move>().map_err(|_| {
        Error::new(format!(
            "learn_ask: `move` is one of diagnostic, predict, explain_why, find_flaw, apply, connect, challenge, recall, review, teachback, assessment, integrative (got `{}`)",
            args.move_
        ))
    })?;
    let kind = args.kind.trim().parse::<AskKind>().map_err(|_| {
        Error::new(format!("learn_ask: `kind` is choice, free or confidence (got `{}`)", args.kind))
    })?;
    if args.prompt.trim().is_empty() {
        return Err(Error::new("learn_ask: `prompt` must not be empty"));
    }
    if args.prompt.chars().count() > 2_000 {
        return Err(Error::new(
            "learn_ask: keep `prompt` under 2000 characters; put supporting material in `widget`",
        ));
    }

    let options: Vec<ChoiceOption> =
        args.options.iter().map(|option| ChoiceOption::new(option.id.trim(), option.text.trim())).collect();
    validate_commitments(kind, &options, &args.correct, args.reference_answer.as_deref(), args.rubric.as_deref())?;

    let seq = map.next_seq();
    objective.save_skill_map(&map).map_err(|e| Error::tool("learn_ask", e))?;
    let question_id = Question::id_for(objective.slug(), seq);
    let mut question = Question::new(question_id.clone(), seq, &args.subskill, r#move, kind, args.prompt.trim());
    if !options.is_empty() {
        question = question.with_options(options);
    }
    if !args.correct.is_empty() {
        question = question.with_correct(args.correct.iter().map(|id| id.trim().to_owned()).collect());
    }
    if let Some(reference) = args.reference_answer.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
        question = question.with_reference_answer(reference);
    }
    if let Some(rubric) = args.rubric.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
        question = question.with_rubric(rubric);
    }
    if let Some(widget) = &args.widget {
        question = question.with_widget(widget.clone());
    }
    let refs = references(&args.refs)?;
    if !refs.is_empty() {
        question = question.with_refs(refs);
    }

    ctx.remember(objective.slug(), &question);
    let timeout = args.timeout_seconds.map(|seconds| Duration::from_secs(seconds.clamp(5, 3_600)));
    let settled = ctx.ask_with(&question, timeout)?;
    let answer = match settled {
        Settled::Answered(answer) => answer,
        Settled::Cancelled => {
            ctx.forget(&question_id);
            return Err(Error::new(format!(
                "learn_ask: the learner dismissed question {question_id} unanswered. Do not re-ask it: ask what made it unclear, or move to something else and come back"
            )));
        }
        Settled::TimedOut => {
            ctx.forget(&question_id);
            return Err(Error::new(format!(
                "learn_ask: no answer to question {question_id} within {}s. The learner may be away: wait for them to write, or continue with something that needs no question",
                timeout.unwrap_or(ctx.ask_timeout()).as_secs()
            )));
        }
    };

    // The automatic result is the tutor's own commitment grading the choice; free answers need
    // learn_grade. A reveal is the learner pressing *Just tell me*: record `told` now so the spacing
    // rule counts from it. Reload the skill map AFTER blocking so concurrent writes are never
    // clobbered by the pre-pose snapshot.
    let auto_result = question.auto_result(&answer);
    ctx.record_auto_result(&question_id, auto_result);
    let mut map = objective.skill_map().map_err(|e| Error::tool("learn_ask", e))?;
    let recorded = map.misses_in_a_row(&args.subskill);
    let misses = match auto_result {
        Some(larry_library::EvidenceResult::Pass) => 0,
        Some(_) => recorded.saturating_add(1),
        None => recorded,
    };
    if answer.revealed {
        map.record_reveal(&question, ctx.non_empty_session_id())
            .map_err(|e| Error::tool("learn_ask", e))?;
        objective.save_skill_map(&map).map_err(|e| Error::tool("learn_ask", e))?;
    }

    let today = ctx.today();
    let map = objective.skill_map().map_err(|e| Error::tool("learn_ask", e))?;
    Ok(Reply::json(json!({
        "status": "answered",
        "question_id": question_id,
        "seq": seq,
        "subskill": args.subskill,
        "move": r#move.as_str(),
        "kind": kind.as_str(),
        "answer": &answer,
        "thinking": &answer.thinking,
        "confidence": answer.confidence,
        "auto_result": auto_result.map(larry_library::EvidenceResult::as_str),
        "revealed": answer.revealed,
        "misses_in_a_row": misses,
        "may_explain": misses >= larry_library::ask::MAY_EXPLAIN_AFTER,
        "skill_map": skill_map_json(&map, &today),
        "next": if answer.revealed {
            "the learner asked to be told: give the answer briefly, then re-test this idea from a new angle at least two questions later"
        } else {
            "grade this answer with learn_grade (result pass|partial|fail); on a wrong answer ask a narrower question, not the answer"
        },
    })))
}

/// The places the question points at: at most four, each needing a label and a `larry-src:` link,
/// so a chip always opens something. A question about a place in the book keeps its prompt to
/// itself and points with these instead; pointing at text is not telling the answer (SOCRATIC.md
/// §1), which is why this is allowed on any kind, mid-question.
fn references(args: &[RefArg]) -> Result<Vec<larry_library::Reference>> {
    if args.is_empty() {
        return Ok(Vec::new());
    }
    if args.len() > 4 {
        return Err(Error::new(format!(
            "learn_ask: at most 4 `refs` (got {}); a question points at one to three places",
            args.len()
        )));
    }
    let mut out = Vec::with_capacity(args.len());
    for (i, reference) in args.iter().enumerate() {
        let label = reference.label.trim();
        let link = reference.link.trim();
        if label.is_empty() {
            return Err(Error::new(format!("learn_ask: `refs[{i}].label` must not be empty")));
        }
        if !larry_library::source_link::is_source_link(link) {
            return Err(Error::new(format!(
                "learn_ask: `refs[{i}].link` must be a source link — `{}…`, as the `link` learn_source_search \
                 returned (got `{link}`)",
                larry_library::source_link::SCHEME
            )));
        }
        if larry_library::SourceTarget::parse(link).is_none() {
            return Err(Error::new(format!(
                "learn_ask: `refs[{i}].link` names no source: `{link}` needs a source after `{}`",
                larry_library::source_link::SCHEME
            )));
        }
        out.push(larry_library::Reference::new(label, link));
    }
    Ok(out)
}

/// The commitments a question cannot be posed without: a choice needs its correct ids, a free
/// question its reference answer and rubric (SOCRATIC.md §3.3).
fn validate_commitments(
    kind: AskKind,
    options: &[ChoiceOption],
    correct: &[String],
    reference_answer: Option<&str>,
    rubric: Option<&str>,
) -> Result<()> {
    match kind {
        AskKind::Choice => {
            if options.len() < 2 {
                return Err(Error::new(
                    "learn_ask: a choice question needs 2 to 10 `options`, each a bare claim",
                ));
            }
            let mut seen: Vec<&str> = Vec::new();
            for option in options {
                if option.id.is_empty() || option.text.is_empty() {
                    return Err(Error::new("learn_ask: every option needs an `id` and a `text`"));
                }
                if seen.contains(&option.id.as_str()) {
                    return Err(Error::new(format!("learn_ask: two options share the id `{}`", option.id)));
                }
                seen.push(&option.id);
            }
            if correct.is_empty() {
                return Err(Error::new(
                    "learn_ask: commit `correct` now — the ids of the right option(s). The dock hides them until the answer",
                ));
            }
            for id in correct {
                if !seen.contains(&id.trim()) {
                    return Err(Error::new(format!(
                        "learn_ask: `correct` names `{id}`, which is not an option id ({})",
                        seen.join(", ")
                    )));
                }
            }
            Ok(())
        }
        AskKind::Free => {
            if reference_answer.map(str::trim).unwrap_or_default().is_empty() {
                return Err(Error::new(
                    "learn_ask: commit `reference_answer` now — the full answer in your own words, reasoning included. The dock hides it until they submit",
                ));
            }
            if rubric.map(str::trim).unwrap_or_default().is_empty() {
                return Err(Error::new(
                    "learn_ask: commit `rubric` now — what earns a pass, so a vague answer cannot pass later",
                ));
            }
            Ok(())
        }
        AskKind::Confidence => Ok(()),
    }
}
