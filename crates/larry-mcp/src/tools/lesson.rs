//! `learn_lesson_save`: the compact lesson record plus the objective's `lessons/index.md`, both
//! written by `larry-library`.

use larry_library::{LessonRecord, paths};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};

pub const TOOL: Tool = Tool {
    name: "learn_lesson_save",
    title: "Save the lesson record",
    description: "Write the compact record of a lesson to lessons/<date>-<slug>.md and its line in \
                  lessons/index.md: what was actually taught, the evidence that came out of it, the \
                  misconceptions it exposed, and the next step. Save once at the end of a lesson, not \
                  after every question. Not evidence: record checks with learn_evidence_add.",
    schema,
    run,
    read_only: false,
};

fn schema() -> serde_json::Value {
    super::schema_of::<Args>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Args {
    /// Objective slug; defaults to the session's or the active objective.
    #[serde(default)]
    objective: Option<String>,
    /// The lesson's title, in the learner's terms.
    title: String,
    /// What was actually taught, one line each (short: a few bullets).
    taught: Vec<String>,
    /// What the checks showed, one line each, in the tutor's words.
    #[serde(default)]
    evidence: Vec<String>,
    /// Misconceptions the lesson exposed, one line each.
    #[serde(default)]
    misconceptions: Vec<String>,
    /// What to do next, one line each.
    #[serde(default)]
    next: Vec<String>,
    /// The day, YYYY-MM-DD; defaults to today.
    #[serde(default)]
    date: Option<String>,
    /// The file-name slug; defaults to a slug of the title.
    #[serde(default)]
    slug: Option<String>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_lesson_save";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    let objective = ctx.objective(args.objective.as_deref())?;
    if args.title.trim().is_empty() {
        return Err(Error::new("learn_lesson_save: `title` must not be empty"));
    }
    if args.taught.iter().all(|line| line.trim().is_empty()) {
        return Err(Error::new(
            "learn_lesson_save: `taught` needs at least one line about what the learner actually worked through",
        ));
    }
    let mut record = LessonRecord::new(args.title.trim());
    if let Some(slug) = &args.slug {
        record.slug = paths::safe_id(slug);
    }
    if let Some(date) = &args.date {
        if larry_library::date::parse_ymd(date).is_none() {
            return Err(Error::new(format!(
                "learn_lesson_save: `date` must be YYYY-MM-DD (got `{date}`)"
            )));
        }
        record.date = date.clone();
    }
    record.taught = args.taught.iter().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect();
    record.evidence =
        args.evidence.iter().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect();
    record.misconceptions =
        args.misconceptions.iter().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect();
    record.next = args.next.iter().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect();

    let path = objective.dir().join("lessons").join(record.file_name());
    if path.exists() {
        return Err(Error::new(format!(
            "learn_lesson_save: {} already exists — one record per lesson. Pass a different `title` or `slug`, or edit the existing record",
            path.display()
        )));
    }
    let written = objective.save_lesson(&record).map_err(|e| Error::tool("learn_lesson_save", e))?;
    Ok(Reply::json(json!({
        "path": written.display().to_string(),
        "date": record.date,
        "slug": record.slug,
        "title": record.title,
        "index": objective.dir().join("lessons").join("index.md").display().to_string(),
        "counts": {
            "taught": record.taught.len(),
            "evidence": record.evidence.len(),
            "misconceptions": record.misconceptions.len(),
            "next": record.next.len(),
        },
    })))
}
