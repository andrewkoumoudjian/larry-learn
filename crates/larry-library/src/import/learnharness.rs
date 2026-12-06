//! LearnHarness: a `data` folder of `chats/*.json` sessions and the `graph/` proposition ledgers.
//!
//! The folder layout and the record fields are LearnHarness's own (`skills/learnharness/references/
//! data-format.md` in that checkout). What it holds is a *transcript*, not a skill map: graded
//! answers live in a question call's `toolResult.details` (`kind`, `correct`, `confidence`,
//! `answers`, `text`), and the graph holds propositions and reasoning chains. So the reader treats
//! one session as one concept — the thing the learner sat down to study — and turns its graded
//! answers into an estimate, capped at 3/5, that the tutor re-checks.
//!
//! Skipped deliberately: `settings.json`, `jobs/`, `graph/positions.json`, `graph/coverage.jsonl`,
//! `graph/render-settings.json` (presentation and bookkeeping, not learner state) and the session
//! plan tree (`tree`, which LearnHarness's own documentation calls session scaffolding, not
//! mastery). `graph/sources.json` names imported notes by reference only; their text is not in the
//! data folder, so there is nothing to put in `sources/`.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Bundle, Concept, Detail, IMPORT_LEVEL_CAP, ImportReport, counted};
use crate::date;
use crate::error::Result;
use crate::graph::{Chain, Proposition};
use crate::lesson::LessonRecord;
use crate::paths;
use crate::problem::{Problem, ProblemOutcome};

/// The data folder `path` names, or the `data` folder inside the folder `path` names.
pub(crate) fn root(path: &Path) -> Option<PathBuf> {
    let direct = path.to_path_buf();
    let nested = path.join("data");
    for candidate in [nested, direct] {
        let chats = candidate.join("chats");
        let graph = candidate.join("graph");
        let looks = chats.is_dir()
            || graph.join("nodes.jsonl").is_file()
            || graph.join("chains.jsonl").is_file()
            || graph.join("format.json").is_file();
        if looks {
            return Some(candidate);
        }
    }
    None
}

/// Read a LearnHarness data folder into the bundle an import writes.
pub(crate) fn read(path: &Path, report: &mut ImportReport) -> Result<Option<Bundle>> {
    let Some(data) = root(path) else {
        report.refuse("it has no `chats/` or `graph/` in it");
        report.skip("the LearnHarness folder", "it has no `chats/` or `graph/` in it");
        return Ok(None);
    };
    // LearnHarness has no curriculum layer, so it names no goal: the subject's own title becomes
    // the objective's when the import has to create one (`write::target`).
    let mut bundle = Bundle::new(&data, "");
    let mut names: Vec<String> = Vec::new();
    let mut days: Vec<(String, String)> = Vec::new();
    for file in paths::read_dir_sorted(&data.join("chats"))? {
        if file.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let name = file_name(&file);
        let text = paths::read_or_empty(&file)?;
        let value = match serde_json::from_str::<Value>(&text) {
            Ok(value) => value,
            Err(error) => {
                report.skip(format!("`chats/{name}`"), format!("it is not readable JSON: {error}"));
                continue;
            }
        };
        let session = match session(&value) {
            Ok(session) => session,
            Err(why) => {
                report.skip(format!("`chats/{name}`"), why);
                continue;
            }
        };
        let (concept, lesson, problems) = session.into_parts(&mut names, &mut days);
        bundle.concepts.push(concept);
        bundle.lessons.push(lesson);
        bundle.problems.extend(problems);
    }
    if bundle.concepts.is_empty() {
        report.skip(
            "the sessions",
            "no `chats/*.json` record in it could be read as a session",
        );
    }
    let (propositions, chains) = graph(&data, report)?;
    bundle.propositions = propositions;
    bundle.chains = chains;
    Ok(Some(bundle))
}

/// One session record, as much of it as an import uses.
struct Session {
    id: String,
    title: String,
    created: String,
    kind: String,
    messages: usize,
    checks: Vec<Check>,
    problems: Vec<Problem>,
}

/// One graded (or open) question the record kept.
struct Check {
    tool: String,
    at: String,
    correct: Option<bool>,
    confidence: Option<f64>,
    question: String,
    learner: Option<String>,
    dont_know: bool,
    dismissed: bool,
    /// A practice problem's own outcome word (`solved`, `movedOn`, …), kept verbatim: the evidence
    /// line says what LearnHarness concluded, not only whether Larry's mapping counted it right.
    practice: Option<String>,
}

impl Session {
    /// The concept, the lesson record and the practice problems one session becomes.
    fn into_parts(
        self,
        names: &mut Vec<String>,
        days: &mut Vec<(String, String)>,
    ) -> (Concept, LessonRecord, Vec<Problem>) {
        let day = self.created.get(..10).unwrap_or_default().to_owned();
        let day = if date::parse_ymd(&day).is_some() {
            day
        } else {
            date::today()
        };
        let name = unique_name(&self.title, names);
        let mut graded = 0usize;
        let mut right = 0usize;
        let mut open = 0usize;
        for check in &self.checks {
            match check.correct {
                Some(true) => {
                    graded += 1;
                    right += 1;
                }
                Some(false) => graded += 1,
                None if !check.dismissed => open += 1,
                None => {}
            }
        }
        let level = estimate(graded, right).min(IMPORT_LEVEL_CAP);
        let mut evidence: Vec<String> = Vec::new();
        let mut detail: Vec<Detail> = Vec::new();
        for check in &self.checks {
            let line = check.line();
            if evidence.len() < 8 {
                evidence.push(line.clone());
            }
            detail.push(Detail {
                at: check.at.clone(),
                note: line,
                session: Some(self.id.clone()),
            });
        }
        let summary = format!(
            "{}, {} right, {open} answered in their own words — estimated {level}/5",
            plural(graded, "graded check", "graded checks"),
            right
        );
        let concept = Concept {
            name: name.clone(),
            level,
            status: format!("{level}/5 imported"),
            evidence_summary: summary.clone(),
            date: day.clone(),
            next: "re-check with a Larry diagnostic before teaching from it".to_owned(),
            detail,
        };
        let slug = unique_slug(&paths::slugify(&name), &day, days);
        let lesson = LessonRecord {
            date: day,
            slug,
            title: name,
            taught: vec![format!(
                "Imported from LearnHarness: a `{}` session with {} messages. {}",
                self.kind, self.messages, summary
            )],
            evidence,
            misconceptions: Vec::new(),
            next: Vec::new(),
        };
        (concept, lesson, self.problems)
    }
}

impl Check {
    /// One line for the evidence trail and the lesson record.
    fn line(&self) -> String {
        let tool = if self.tool.is_empty() {
            "check".to_owned()
        } else {
            self.tool.clone()
        };
        let outcome = if let Some(practice) = &self.practice {
            // A practice problem was not answered right or wrong: it was concluded, and its own
            // word (`solved`, `solvedWithHints`, `movedOn`, `surrendered`) is the honest one.
            format!("concluded `{practice}`")
        } else if self.dismissed {
            "skipped".to_owned()
        } else if self.dont_know {
            "did not know".to_owned()
        } else {
            match self.correct {
                // `confidence` is the learner's 0–100 probability, the same number the slider
                // showed (`data-format.md`: "a real recorded 50%" is 50), not a fraction.
                Some(true) => match self.confidence {
                    Some(confidence) => format!("correct, confidence {confidence:.0}%"),
                    None => "correct".to_owned(),
                },
                Some(false) => "incorrect".to_owned(),
                None => "answered in their own words, not graded here".to_owned(),
            }
        };
        let question = snippet(&self.question, 90);
        let learner = self
            .learner
            .as_deref()
            .map(|text| snippet(text, 90))
            .filter(|text| !text.is_empty());
        let mut line = format!("LearnHarness {tool}: {outcome}");
        if !question.is_empty() {
            line.push_str(" — ");
            line.push_str(&question);
        }
        if let Some(learner) = learner {
            line.push_str(" — the learner wrote: ");
            line.push_str(&learner);
        }
        line
    }
}

/// The starting estimate: no graded answer is level 0, none right is 1, under half is 2, else 3.
fn estimate(graded: usize, right: usize) -> u8 {
    if graded == 0 {
        return 0;
    }
    if right == 0 {
        return 1;
    }
    if right * 2 < graded {
        return 2;
    }
    IMPORT_LEVEL_CAP
}

/// Read one `chats/<id>.json` record.
fn session(value: &Value) -> std::result::Result<Session, String> {
    let version = value.get("version").and_then(Value::as_u64).unwrap_or(1);
    if version > 2 {
        return Err(format!(
            "it is stamped session format {version}, newer than the formats this import reads (1–2)"
        ));
    }
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| "it has no `id`".to_owned())?
        .to_owned();
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("Untitled session")
        .to_owned();
    let created = value
        .get("createdAt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let kind = value
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("teach")
        .to_owned();
    let messages: Vec<&Value> = value
        .get("messages")
        .and_then(Value::as_array)
        .map(|items| items.iter().collect())
        .ok_or_else(|| "it has no `messages` array".to_owned())?;
    let fallback = if date::parse_rfc3339_secs(&created).is_some() {
        created.clone()
    } else {
        date::now_rfc3339()
    };
    let (checks, problems) = scan(&messages, &fallback);
    Ok(Session {
        id,
        title,
        created,
        kind,
        messages: messages.len(),
        checks,
        problems,
    })
}

/// Walk the session once: question calls, their results, and the practice problem lifecycle.
fn scan(messages: &[&Value], fallback: &str) -> (Vec<Check>, Vec<Problem>) {
    let mut pending: Vec<(String, String, Value)> = Vec::new();
    let mut checks: Vec<Check> = Vec::new();
    let mut problems: Vec<Problem> = Vec::new();
    let mut open: Option<Problem> = None;
    for message in messages {
        match message.get("role").and_then(Value::as_str) {
            Some("assistant") => {
                let Some(content) = message.get("content").and_then(Value::as_array) else {
                    continue;
                };
                for block in content {
                    if block.get("type").and_then(Value::as_str) != Some("toolCall") {
                        continue;
                    }
                    let Some(call) = block.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    let name = block.get("name").and_then(Value::as_str).unwrap_or_default();
                    let arguments = block.get("arguments").cloned().unwrap_or(Value::Null);
                    match name {
                        "problem" => open = Some(problem(call, &arguments, stamp_or(message, fallback))),
                        "conclude" => {
                            if let Some(problem) = open.take()
                                && let Some(closed) = concluded(
                                    problem,
                                    &arguments,
                                    stamp_or(message, fallback),
                                    &mut checks,
                                )
                            {
                                problems.push(closed);
                            }
                        }
                        _ => pending.push((call.to_owned(), name.to_owned(), arguments)),
                    }
                }
            }
            Some("toolResult") => {
                let call = message
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                // A call id can repeat in older records: the nearest matching call before it owns
                // the result (`data-format.md`).
                let at = pending.iter().rposition(|(id, ..)| id == call);
                let Some(at) = at else { continue };
                let (_, name, arguments) = pending.remove(at);
                if let Some(check) = check(&name, &arguments, message, fallback) {
                    checks.push(check);
                }
            }
            _ => {}
        }
    }
    (checks, problems)
}

/// A `problem` call: the statement, and the solution committed before the attempt.
fn problem(call: &str, arguments: &Value, at: String) -> Problem {
    let statement = field(arguments, "statement").unwrap_or_else(|| "A practice problem".to_owned());
    let solution = field(arguments, "modelSolution").unwrap_or_default();
    let mut problem = Problem::new(paths::safe_id(call), statement, solution);
    problem.created = at;
    problem
}

/// A `conclude` call: the outcome and the tutor's verdict, mapped onto Larry's outcomes.
fn concluded(
    mut problem: Problem,
    arguments: &Value,
    at: String,
    checks: &mut Vec<Check>,
) -> Option<Problem> {
    let outcome = field(arguments, "outcome").unwrap_or_default();
    let mapped = match outcome.as_str() {
        "solved" => ProblemOutcome::Passed,
        "solvedWithHints" | "movedOn" => ProblemOutcome::Partial,
        "surrendered" => ProblemOutcome::Failed,
        // `dismissed` is synthesized when the learner skipped the problem: no attempt happened, so
        // there is no outcome to record and Larry's own lifecycle has no equivalent state.
        _ => return None,
    };
    problem.outcome = mapped;
    problem.concluded = Some(at.clone());
    problem.notes = field(arguments, "verdict").map(|verdict| format!("LearnHarness verdict: {verdict}"));
    checks.push(Check {
        tool: "problem".to_owned(),
        at,
        correct: Some(matches!(mapped, ProblemOutcome::Passed)),
        confidence: None,
        question: problem.statement.clone(),
        learner: None,
        dont_know: false,
        dismissed: false,
        practice: Some(outcome),
    });
    Some(problem)
}

/// A question call's result, when the record kept one.
fn check(tool: &str, arguments: &Value, message: &Value, fallback: &str) -> Option<Check> {
    let details = message.get("details").filter(|value| value.is_object())?;
    let kind = field(details, "kind")?;
    if kind == "ask" {
        // An ask clarifies the goal; it is not a graded check.
        return None;
    }
    let question = field(details, "questionText")
        .or_else(|| field(arguments, "question"))
        .unwrap_or_default();
    let learner = field(details, "text").or_else(|| field(details, "other"));
    let confidence = details.get("confidence").and_then(Value::as_f64);
    let dismissed = details.get("dismissed").and_then(Value::as_bool).unwrap_or(false);
    let dont_know = details.get("dontKnow").and_then(Value::as_bool).unwrap_or(false);
    let correct = if kind == "quiz" && !dismissed {
        match details.get("correct").and_then(Value::as_bool) {
            Some(correct) => Some(correct),
            None if dont_know => Some(false),
            None => None,
        }
    } else if dont_know {
        Some(false)
    } else {
        None
    };
    Some(Check {
        tool: if tool.is_empty() {
            field(details, "tool").unwrap_or_default()
        } else {
            tool.to_owned()
        },
        at: field(details, "answeredAt").unwrap_or_else(|| stamp_or(message, fallback)),
        correct,
        confidence,
        question,
        learner,
        dont_know,
        dismissed,
        practice: None,
    })
}

/// The proposition and chain ledgers, remapped onto Larry's ids.
fn graph(data: &Path, report: &mut ImportReport) -> Result<(Vec<Proposition>, Vec<Chain>)> {
    let (nodes, broken) = jsonl(&data.join("graph").join("nodes.jsonl"))?;
    if broken > 0 {
        report.skip(
            counted(broken, "graph line", "graph lines"),
            "they are not readable JSON, so their propositions were left out",
        );
    }
    let mut propositions = Vec::new();
    let mut renamed: Vec<(String, String)> = Vec::new();
    let mut unnamed = 0usize;
    for node in &nodes {
        let Some(old) = node.get("id").and_then(Value::as_str) else {
            unnamed += 1;
            continue;
        };
        if renamed.iter().any(|(known, _)| known == old) {
            // Later assertions for an id merge into the first one; the first line defines it.
            continue;
        }
        let text = field(node, "statement")
            .filter(|text| !text.trim().is_empty())
            .or_else(|| field(node, "name"));
        let Some(text) = text else {
            unnamed += 1;
            continue;
        };
        let id = format!("prop_{}", paths::safe_id(old.trim_start_matches("n_")));
        let created = field(node, "createdAt")
            .filter(|stamp| date::parse_rfc3339_secs(stamp).is_some())
            .unwrap_or_else(date::now_rfc3339);
        let proposition = Proposition {
            id: id.clone(),
            text,
            sources: provenance(node),
            created,
        };
        propositions.push(proposition);
        renamed.push((old.to_owned(), id));
    }
    if unnamed > 0 {
        report.skip(
            counted(unnamed, "proposition", "propositions"),
            "a node without an id or a statement cannot be carried across",
        );
    }
    let (lines, broken) = jsonl(&data.join("graph").join("chains.jsonl"))?;
    if broken > 0 {
        report.skip(
            counted(broken, "graph line", "graph lines"),
            "they are not readable JSON, so their chains were left out",
        );
    }
    let mut chains = Vec::new();
    let mut dangling = 0usize;
    for line in &lines {
        let Some(old) = line.get("id").and_then(Value::as_str) else {
            dangling += 1;
            continue;
        };
        let Some(conclusion) = line
            .get("conclusion")
            .and_then(Value::as_str)
            .and_then(|id| renamed.iter().find(|(known, _)| known == id))
            .map(|(_, new)| new.clone())
        else {
            dangling += 1;
            continue;
        };
        let premises: Vec<String> = line
            .get("premises")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .filter_map(|id| renamed.iter().find(|(known, _)| known == id))
                    .map(|(_, new)| new.clone())
                    .collect()
            })
            .unwrap_or_default();
        let expected = line
            .get("premises")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if premises.len() < expected {
            // A chain missing a premise is not the argument that was recorded: keep none of it.
            dangling += 1;
            continue;
        }
        chains.push(Chain {
            id: format!("chain_{}", paths::safe_id(old.trim_start_matches("arg_"))),
            premises,
            conclusion,
            sources: provenance(line),
        });
    }
    if dangling > 0 {
        report.skip(
            counted(dangling, "reasoning chain", "reasoning chains"),
            "a premise or the conclusion they name is not a proposition in the graph",
        );
    }
    Ok((propositions, chains))
}

/// `graph/…jsonl` as parsed lines, plus how many lines would not parse.
fn jsonl(path: &Path) -> Result<(Vec<Value>, usize)> {
    let text = paths::read_or_empty(path)?;
    let mut values = Vec::new();
    let mut broken = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(value) => values.push(value),
            Err(_) => broken += 1,
        }
    }
    Ok((values, broken))
}

/// The chat ids a graph line's provenance names, as locators.
fn provenance(value: &Value) -> Vec<String> {
    let mut sources: Vec<String> = Vec::new();
    for point in value.get("provenance").and_then(Value::as_array).into_iter().flatten() {
        let Some(chat) = point.get("chatId").and_then(Value::as_str) else {
            continue;
        };
        let locator = format!("learnharness:{chat}");
        if !sources.contains(&locator) {
            sources.push(locator);
        }
    }
    sources
}

/// A string field, trimmed and non-empty.
fn field(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// A message's timestamp as RFC 3339, or the record's own date when it kept none.
///
/// The fallback matters: an imported entry's timestamp is what a second import deduplicates on, so
/// it must come from the record, never from the clock.
fn stamp_or(message: &Value, fallback: &str) -> String {
    let millis = message.get("timestamp").and_then(Value::as_i64).or_else(|| {
        message
            .get("details")
            .and_then(|details| details.get("answeredAt"))
            .and_then(Value::as_str)
            .and_then(date::parse_rfc3339_secs)
            .map(|secs| secs * 1000)
    });
    match millis {
        Some(millis) => date::rfc3339_from_secs(millis.div_euclid(1000)),
        None => fallback.to_owned(),
    }
}

/// One line of text, at most `max` characters.
fn snippet(text: &str, max: usize) -> String {
    let mut words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > max {
        words = words.chars().take(max.saturating_sub(1)).collect::<String>();
        words.push('…');
    }
    words
}

/// `count` with its noun, singular when it is one.
fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("{count} {one}")
    } else {
        format!("{count} {many}")
    }
}

/// The session's title, made unique inside the import so two sessions cannot share a subskill.
fn unique_name(title: &str, names: &mut Vec<String>) -> String {
    let base = snippet(title, 80);
    let mut candidate = base.clone();
    let mut n = 2;
    while names.iter().any(|known| known.eq_ignore_ascii_case(&candidate)) {
        candidate = format!("{base} ({n})");
        n += 1;
    }
    names.push(candidate.clone());
    candidate
}

/// The lesson file's slug, made unique for its day so no record overwrites another.
fn unique_slug(slug: &str, day: &str, days: &mut Vec<(String, String)>) -> String {
    let base = if slug.is_empty() { "session" } else { slug };
    let mut candidate = base.to_owned();
    let mut n = 2;
    while days
        .iter()
        .any(|(known, taken)| known == day && taken == &candidate)
    {
        candidate = format!("{base}-{n}");
        n += 1;
    }
    days.push((day.to_owned(), candidate.clone()));
    candidate
}

/// A file's name, for the report.
fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_owned()
}
