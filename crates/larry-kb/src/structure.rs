//! Structure recovery: headings into sections, figure captions, examples, exercises and answers.
//!
//! Everything works on the repaired per-page Markdown (formulas already `$…$`), so the rules are
//! plain text rules and easy to tune per publisher.

use std::collections::BTreeMap;

use crate::extract::PdfExtract;
use crate::types::{Exercise, Figure, PageText, Section};

/// A flow block ready for chunking.
#[derive(Debug, Clone)]
pub struct Block {
    /// 1-based PDF page.
    pub page: u32,
    /// Index into [`Doc::sections`].
    pub section: usize,
    /// `prose`, `example`, `exercise`, `formula`, `table`, or `figure`.
    pub kind: &'static str,
    /// The Markdown.
    pub text: String,
    /// Estimated tokens.
    pub tokens: u32,
}

/// One book, structured.
#[derive(Debug, Default)]
pub struct Doc {
    /// Sections in reading order; index 0 is a synthetic front-matter section.
    pub sections: Vec<Section>,
    /// Body blocks in reading order.
    pub blocks: Vec<Block>,
    /// Figures with captions.
    pub figures: Vec<Figure>,
    /// Exercises, with the book's answer when recovered.
    pub exercises: Vec<Exercise>,
    /// Repaired pages, for `open_locator`.
    pub pages: Vec<PageText>,
}

/// Characters that only ever appear in a formula, never in a real heading.
const MATH_GLYPHS: [char; 14] = [
    '⎛', '⎝', '⎞', '⎠', '⎨', '⎩', '⎧', '∫', '∑', '∏', '√', '⎡', '⎣', '⎦',
];

/// Turn repaired pages into sections and blocks.
pub fn build(source: &str, extract: &PdfExtract, pages: BTreeMap<u32, String>) -> Doc {
    let mut doc = Doc::default();
    doc.sections.push(Section {
        level: 0,
        title: "Front matter".to_string(),
        number: String::new(),
        page: 1,
        path: vec!["Front matter".to_string()],
    });
    let mut current: usize = 0;
    let mut page_texts = Vec::with_capacity(pages.len());
    for page in &extract.pages {
        page_texts.push(PageText {
            page: page.page,
            markdown: pages.get(&page.page).cloned().unwrap_or_default(),
            needs_ocr: page.needs_ocr,
        });
    }

    let mut answers: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut in_answers = false;
    let mut chapter = String::new();
    let mut in_exercises = false;
    let mut paragraph = String::new();
    let mut paragraph_page = 0u32;

    for page in &page_texts {
        for raw in page.markdown.lines() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                push_paragraph(
                    &mut doc,
                    &mut paragraph,
                    &mut paragraph_page,
                    page.page,
                    current,
                );
                continue;
            }
            if is_running_head(trimmed) {
                if trimmed.ends_with("Answer Key") {
                    in_answers = true;
                }
                continue;
            }
            if let Some((hashes, title)) = heading(trimmed)
                && let Some(level) = canonical_level(hashes, &title, trimmed)
            {
                {
                    push_paragraph(
                        &mut doc,
                        &mut paragraph,
                        &mut paragraph_page,
                        page.page,
                        current,
                    );
                    in_answers = false;
                    let (number, name) = split_number(&title);
                    // The parent is the nearest earlier heading with a smaller level. A stack is
                    // cheaper, but one promoted formula line clears it, and then every citation
                    // under the lost chapter reads "§Solution".
                    let parent = doc
                        .sections
                        .iter()
                        .rev()
                        .find(|candidate| candidate.level < level);
                    let mut path = parent.map(|parent| parent.path.clone()).unwrap_or_default();
                    path.push(section_title_of(&number, &name));
                    // The chapter is the first component of the section number: an exercise in
                    // §3.6 belongs to chapter 3. Bare "chapter" headings are unreliable (a figure
                    // caption "2012" was one), the section number never is.
                    if number.contains('.') {
                        if let Some(first) = number.split('.').next() {
                            chapter = first.to_string();
                        }
                    } else if !number.is_empty() {
                        chapter = number.clone();
                    }
                    in_exercises = name.to_ascii_lowercase().contains("exercise");
                    doc.sections.push(Section {
                        level,
                        title: name,
                        number,
                        page: page.page,
                        path,
                    });
                    current = doc.sections.len() - 1;
                    continue;
                }
                // Not a section: an exercise number, a caption, a formula line the extractor
                // promoted. Fall through so the exercise and caption rules can see it.
            }
            if let Some((number, caption)) = caption(trimmed) {
                push_paragraph(
                    &mut doc,
                    &mut paragraph,
                    &mut paragraph_page,
                    page.page,
                    current,
                );
                doc.figures.push(Figure {
                    id: format!("{source}-f{}", doc.figures.len() + 1),
                    source: source.to_string(),
                    page: page.page,
                    number: Some(number.clone()),
                    caption,
                    path: None,
                    bbox: [0.0; 4],
                });
                doc.blocks.push(Block {
                    page: page.page,
                    section: current,
                    kind: "figure",
                    text: format!("![Figure {number}](figure:{number})"),
                    tokens: 8,
                });
                continue;
            }
            if in_answers {
                // The answer follows its number on the same line: `**43**. The distance is …`.
                if let Some((number, text)) = answer_entry(trimmed) {
                    answers.insert((chapter.clone(), number), text);
                }
                continue;
            }
            if in_exercises
                && let Some((number, statement)) = exercise_marker(trimmed)
            {
                doc.exercises.push(Exercise {
                    id: format!("{source}-e{chapter}-{number}"),
                    source: source.to_string(),
                    chapter: chapter.clone(),
                    number,
                    statement,
                    answer: None,
                    answer_source: "none".to_string(),
                    page: page.page,
                    section: doc.sections[current].path.clone(),
                });
                continue;
            }
            if is_display_math(trimmed) || is_table_line(trimmed) {
                push_paragraph(
                    &mut doc,
                    &mut paragraph,
                    &mut paragraph_page,
                    page.page,
                    current,
                );
                doc.blocks.push(Block {
                    page: page.page,
                    section: current,
                    kind: if is_display_math(trimmed) { "formula" } else { "table" },
                    text: trimmed.to_string(),
                    tokens: estimate(trimmed),
                });
                continue;
            }
            if paragraph.is_empty() {
                paragraph_page = page.page;
            } else if !paragraph.ends_with('-') {
                paragraph.push(' ');
            }
            paragraph.push_str(trimmed);
        }
        push_paragraph(
            &mut doc,
            &mut paragraph,
            &mut paragraph_page,
            page.page,
            current,
        );
    }
    push_paragraph(&mut doc, &mut paragraph, &mut paragraph_page, 1, current);

    for exercise in &mut doc.exercises {
        if let Some(answer) = answers.get(&(exercise.chapter.clone(), exercise.number.clone())) {
            exercise.answer = Some(answer.clone());
            exercise.answer_source = "book".to_string();
        }
    }
    doc.pages = page_texts;
    doc
}

fn push_paragraph(
    doc: &mut Doc,
    paragraph: &mut String,
    page: &mut u32,
    current: u32,
    section: usize,
) {
    let text = paragraph.trim().to_string();
    paragraph.clear();
    if text.is_empty() {
        return;
    }
    let start = if *page == 0 { current } else { *page };
    doc.blocks.push(Block {
        page: start,
        section,
        kind: if text.contains("**Example") {
            "example"
        } else {
            "prose"
        },
        tokens: estimate(&text),
        text,
    });
    *page = 0;
}

fn section_title_of(number: &str, name: &str) -> String {
    if number.is_empty() {
        name.to_string()
    } else {
        format!("{number} {name}")
    }
}

fn heading(line: &str) -> Option<(u8, String)> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let title = line[hashes..].trim();
    if title.is_empty() {
        return None;
    }
    Some((hashes as u8, strip_marks(title)))
}

/// Classify a heading into chapter (1), section (2) or subsection (3).
///
/// The hash count cannot be trusted: `extract_pages_markdown_mem` re-tiers headings *per page*, so
/// "3.6 | The Chain Rule" arrives as `#` on one page and `####` on another. The book's own numbering
/// is the reliable signal, and it is what a citation needs anyway.
///
/// `None` means "not a heading": a bare exercise number, a caption, or a formula line pdf-inspector
/// promoted to a heading. Those must fall through to the exercise and caption rules.
fn canonical_level(_hashes: u8, name: &str, raw: &str) -> Option<u8> {
    let first = name.split_whitespace().next().unwrap_or("");
    let all_digits = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.')
            && text.chars().any(|c| c.is_ascii_digit())
    };
    let title_is_number = all_digits(name.trim_end_matches('.'));
    let letters = name.chars().filter(|c| c.is_alphabetic()).count();
    let junk = title_is_number
        || name.starts_with('$')
        || name.starts_with('|')
        || name.starts_with("**Figure")
        || name.starts_with("**Table")
        || name.chars().any(|c| MATH_GLYPHS.contains(&c))
        || (raw.starts_with('#') && letters * 100 / name.chars().count().max(1) < 55);
    if junk {
        return None;
    }
    let upper = name.to_ascii_uppercase();
    if upper.starts_with("CHAPTER ") {
        return Some(1);
    }
    if first.contains('.')
        && first
            .split('.')
            .all(|part| part.is_empty() || part.chars().all(|c| c.is_ascii_digit()))
        && first.chars().any(|c| c.is_ascii_digit())
    {
        return Some(if first.matches('.').count() >= 2 { 3 } else { 2 });
    }
    if all_digits(first) {
        return Some(1);
    }
    Some(3)
}

/// `3.6 | The Chain Rule` → `("3.6", "The Chain Rule")`.
fn split_number(title: &str) -> (String, String) {
    let cleaned = strip_marks(title);
    let cleaned = cleaned.trim_start_matches('|').trim();
    let mut parts = cleaned.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim_start_matches('|').trim();
    let looks_numeric = !first.is_empty()
        && first.chars().all(|c| c.is_ascii_digit() || c == '.')
        && first.chars().any(|c| c.is_ascii_digit());
    if looks_numeric {
        (first.trim_end_matches('.').to_string(), rest.to_string())
    } else {
        (String::new(), cleaned.to_string())
    }
}

/// A caption line: `**Figure 3.12** The graph of …`.
fn caption(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("**Figure ")?;
    let (number, tail) = rest.split_once("**")?;
    let number = number.trim().trim_end_matches('.');
    if number.is_empty() {
        return None;
    }
    Some((
        number.to_string(),
        clean(tail).trim_start_matches('.').trim().to_string(),
    ))
}

/// An exercise start inside an exercises section: `**389**.` or `##### 389.`.
fn exercise_marker(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim_start_matches('#').trim();
    let rest = trimmed.strip_prefix("**").unwrap_or(trimmed);
    let (number, tail) = rest.split_once(". ")?;
    let number = number.trim_end_matches("**").trim_end_matches('.');
    if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((number.to_string(), clean(tail)))
}

/// An answer-key entry: `**33**. lim (1 + x) = 2.7183` → `("33", "lim (1 + x) = 2.7183")`.
fn answer_entry(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("**")?;
    let (number, tail) = rest.split_once("**.")?;
    if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((number.to_string(), clean(tail)))
}

fn is_table_line(line: &str) -> bool {
    line.starts_with('|') && line.ends_with('|')
}

fn is_display_math(line: &str) -> bool {
    line.starts_with("$$")
}

fn is_running_head(line: &str) -> bool {
    (line.starts_with("Chapter ") && line.contains(" | ")) || line.ends_with("Answer Key")
}

fn strip_marks(text: &str) -> String {
    text.replace("**", "")
        .replace("<u>", "")
        .replace("</u>", "")
}

fn clean(text: &str) -> String {
    let mut out = strip_marks(text).replace('*', "");
    while out.contains("  ") {
        out = out.replace("  ", " ");
    }
    out.trim().to_string()
}

/// A word-count token estimate, plus four tokens a formula.
pub fn estimate(text: &str) -> u32 {
    let words = text.split_whitespace().count() as f32;
    let formulas = text.matches('$').count() / 2;
    (words * 1.3 + formulas as f32 * 4.0).round() as u32
}
