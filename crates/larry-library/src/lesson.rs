//! `lessons/`: one compact markdown record per lesson, and `lessons/index.md` over them.
//!
//! A record is what a later session needs and nothing more: what was taught, the evidence, the
//! misconceptions it exposed, and what comes next. The index is regenerated from the records, so it
//! can never drift from them.

use std::path::{Path, PathBuf};

use crate::date;
use crate::error::Result;
use crate::paths;

/// One lesson record.
#[derive(Debug, Clone, PartialEq)]
pub struct LessonRecord {
    /// The day of the lesson, `YYYY-MM-DD`.
    pub date: String,
    /// The slug in the file name, `<date>-<slug>.md`.
    pub slug: String,
    /// The learner-facing title.
    pub title: String,
    /// What was actually taught.
    pub taught: Vec<String>,
    /// The evidence lines, in the tutor's words.
    pub evidence: Vec<String>,
    /// Misconceptions the lesson exposed.
    pub misconceptions: Vec<String>,
    /// What to do next.
    pub next: Vec<String>,
}

impl LessonRecord {
    /// An empty record for today.
    pub fn new(title: impl Into<String>) -> Self {
        let title = title.into();
        Self {
            date: date::today(),
            slug: paths::slugify(&title),
            title,
            taught: Vec::new(),
            evidence: Vec::new(),
            misconceptions: Vec::new(),
            next: Vec::new(),
        }
    }

    /// The file name, `<date>-<slug>.md`.
    pub fn file_name(&self) -> String {
        format!("{}-{}.md", self.date, self.slug)
    }

    /// The record as the markdown file.
    pub fn render_markdown(&self) -> String {
        let mut out = format!(
            "# {}\n\n- date: {}\n- slug: {}\n",
            self.title, self.date, self.slug
        );
        for (heading, items) in [
            ("What was taught", &self.taught),
            ("Evidence", &self.evidence),
            ("Misconceptions", &self.misconceptions),
            ("Next", &self.next),
        ] {
            out.push_str(&format!("\n## {heading}\n"));
            if items.is_empty() {
                out.push_str("\n- (none recorded)\n");
                continue;
            }
            for item in items {
                out.push_str(&format!("\n- {}", item.replace('\n', " ")));
            }
            out.push('\n');
        }
        out
    }

    /// Parse a record written by [`Self::render_markdown`].
    pub fn parse_markdown(text: &str) -> Option<Self> {
        let mut title = String::new();
        let mut date = String::new();
        let mut slug = String::new();
        let mut taught = Vec::new();
        let mut evidence = Vec::new();
        let mut misconceptions = Vec::new();
        let mut next = Vec::new();
        let mut section = Section::Header;
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("# ") {
                title = rest.trim().to_owned();
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("## ") {
                section = Section::of(rest.trim());
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("- date:") {
                date = rest.trim().to_owned();
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("- slug:") {
                slug = rest.trim().to_owned();
                continue;
            }
            let Some(item) = trimmed.strip_prefix("- ") else {
                continue;
            };
            if item.starts_with("(none recorded)") {
                continue;
            }
            match section {
                Section::Header => {}
                Section::Taught => taught.push(item.to_owned()),
                Section::Evidence => evidence.push(item.to_owned()),
                Section::Misconceptions => misconceptions.push(item.to_owned()),
                Section::Next => next.push(item.to_owned()),
            }
        }
        if date.is_empty() || slug.is_empty() {
            return None;
        }
        Some(Self {
            date,
            slug,
            title,
            taught,
            evidence,
            misconceptions,
            next,
        })
    }

    /// One line for `lessons/index.md`.
    pub fn index_line(&self) -> String {
        let next = self.next.first().map(String::as_str).unwrap_or("continue");
        format!(
            "- [{}] {} — lessons/{}. Next: {}",
            self.date,
            self.title,
            self.file_name(),
            compact(next)
        )
    }
}

enum Section {
    Header,
    Taught,
    Evidence,
    Misconceptions,
    Next,
}

impl Section {
    fn of(heading: &str) -> Self {
        match heading {
            "What was taught" => Self::Taught,
            "Evidence" => Self::Evidence,
            "Misconceptions" => Self::Misconceptions,
            "Next" => Self::Next,
            _ => Self::Header,
        }
    }
}

fn compact(text: &str) -> String {
    let mut out: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.chars().count() > 80 {
        out = out.chars().take(79).collect::<String>();
        out.push('…');
    }
    if out.is_empty() {
        "continue".to_owned()
    } else {
        out
    }
}

/// Every record in `dir`, newest first by file name.
pub fn read_lessons(dir: &Path) -> Result<Vec<LessonRecord>> {
    let mut lessons = Vec::new();
    for path in paths::read_dir_sorted(dir)? {
        if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
            continue;
        }
        if path.file_name().and_then(|name| name.to_str()) == Some("index.md") {
            continue;
        }
        let text = paths::read_or_empty(&path)?;
        if let Some(record) = LessonRecord::parse_markdown(&text) {
            lessons.push(record);
        }
    }
    lessons.sort_by_key(|lesson| std::cmp::Reverse(lesson.file_name()));
    Ok(lessons)
}

/// Write one record and regenerate `lessons/index.md` over the whole directory.
pub fn save_lesson(dir: &Path, record: &LessonRecord) -> Result<PathBuf> {
    paths::ensure_dir(dir)?;
    let path = dir.join(record.file_name());
    paths::write_atomic_str(&path, &record.render_markdown())?;
    rewrite_index(dir)?;
    Ok(path)
}

/// Regenerate `lessons/index.md` from the record files. Returns the index path.
pub fn rewrite_index(dir: &Path) -> Result<PathBuf> {
    paths::ensure_dir(dir)?;
    let lessons = read_lessons(dir)?;
    let mut text = String::from("# Lesson index\n\nOne line per lesson record, newest first.\n\n");
    if lessons.is_empty() {
        text.push_str("No lessons yet.\n");
    }
    for lesson in &lessons {
        text.push_str(&lesson.index_line());
        text.push('\n');
    }
    let path = dir.join("index.md");
    paths::write_atomic_str(&path, &text)?;
    Ok(path)
}
