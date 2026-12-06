//! `larry.lesson.draft()`: the lesson record, assembled but not written.
//!
//! Pure by design. The record is the one artifact a sitting must save, and saving it is
//! `learn_lesson_save`: a write that closes a sitting is something the app and the learner see. What
//! this binding adds is the *shape* — the same fields that tool takes, the file name it will use, and
//! whether the file is already there — so the model composes the record from what the script just
//! read instead of re-sending it through the context.

use larry_library::{LessonRecord, paths};
use psychoscript::HostValue;
use serde_json::{Value, json};

use crate::host::LarryHost;
use crate::refusal::{Args, Refused};

/// Builds the draft, and tells the model whether the save would collide.
pub fn draft(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let input = Args::object("lesson.draft", args)?;
    let objective = host.objective(input.get_str("objective").as_deref())?;
    let title = input.need_str("title")?;
    let taught = input.get_strings("taught");
    if taught.is_empty() {
        return Err(Refused::rule(
            "lesson.draft",
            "`taught` needs at least one line about what the learner actually worked through",
        )
        .hint("what the learner derived, not what you said"));
    }
    let date = input.get_str("date").unwrap_or_else(larry_library::date::today);
    if larry_library::date::parse_ymd(&date).is_none() {
        return Err(Refused::rule(
            "lesson.draft",
            format!("`date` must be YYYY-MM-DD (got {date:?})"),
        ));
    }
    let slug = match input.get_str("slug") {
        Some(slug) => paths::safe_id(&slug),
        None => paths::slugify(&title),
    };
    let mut record = LessonRecord::new(&title);
    record.date = date;
    record.slug = slug;
    record.taught = taught;
    record.evidence = input.get_strings("evidence");
    record.misconceptions = input.get_strings("misconceptions");
    record.next = input.get_strings("next");

    let path = objective.dir().join("lessons").join(record.file_name());
    let exists = path.exists();
    let mut warnings: Vec<String> = Vec::new();
    if exists {
        warnings.push(format!(
            "{} already exists: learn_lesson_save will refuse it, so change the title or `slug`",
            record.file_name()
        ));
    }
    if record.evidence.is_empty() {
        warnings.push(
            "no evidence lines: the record will say what was taught and not what the checks showed"
                .to_owned(),
        );
    }
    if record.next.is_empty() {
        warnings.push("no `next` line: the next session opens without a target".to_owned());
    }
    Ok(json!({
        "title": record.title,
        "taught": record.taught,
        "evidence": record.evidence,
        "misconceptions": record.misconceptions,
        "next": record.next,
        "date": record.date,
        "slug": record.slug,
        "fileName": record.file_name(),
        "path": path.display().to_string(),
        "exists": exists,
        "warnings": warnings,
    }))
}
