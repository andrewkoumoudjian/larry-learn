//! Non-PDF sources — Markdown, plain text, LaTeX and saved HTML — as one page of Markdown, then the
//! same section tree the PDF path builds.
//!
//! [`crate::extract::PdfExtract`] is not involved and must not be: there is no page geometry, no
//! math-font region, no figure to crop and no folio to vote on. What a text source does have is its
//! own headings — `#`/`##` in Markdown, `<h1>`…`<h6>` in HTML, `\chapter`/`\section` in LaTeX — and
//! those are the section tree, so a citation reads the same way it does for a book ("Notes §3.2,
//! p. 1"). One file is one page: the locator's `pages` are what a full-text read needs, not what a
//! reflowed file has.

use std::path::Path;

use crate::error::{Error, Result};
use crate::structure::{Block, Doc, estimate};
use crate::types::{PageText, Section, SourceKind};

/// The file as Markdown, its own heading syntax kept: HTML and LaTeX are converted, Markdown and
/// plain text read as they are.
pub fn markdown_of(path: &Path, bytes: &[u8]) -> Result<String> {
    let text = String::from_utf8(bytes.to_vec())
        .map_err(|error| Error::Invalid(format!("{}: not UTF-8 text: {error}", path.display())))?;
    let text = text.trim_start_matches('\u{feff}');
    Ok(match SourceKind::of_path(path) {
        Some(SourceKind::Html) => html(text),
        Some(SourceKind::Latex) => latex(text),
        _ => text.to_string(),
    })
}

/// The file's own title: its first level-1 heading, when it has one.
pub fn title_of(markdown: &str) -> Option<String> {
    markdown.lines().find_map(|line| {
        let (level, title) = heading(line.trim())?;
        (level == 1).then_some(title)
    })
}

/// One text file as the structure a PDF pass produces: a front-matter section, one section per
/// heading, one block per paragraph, everything on page 1.
pub fn structure_of(markdown: &str) -> Doc {
    let mut doc = Doc {
        sections: vec![front_matter()],
        ..Doc::default()
    };
    let mut current = 0usize;
    let mut paragraph = String::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut doc, &mut paragraph, current);
            continue;
        }
        if let Some((level, title)) = heading(trimmed) {
            flush(&mut doc, &mut paragraph, current);
            current = push_section(&mut doc, level, &title);
            continue;
        }
        if trimmed.starts_with("$$") {
            // Display math is a block of its own: a figure on the page, not a sentence in one.
            flush(&mut doc, &mut paragraph, current);
            doc.blocks.push(Block {
                page: 1,
                section: current,
                kind: "formula",
                text: trimmed.to_string(),
                tokens: estimate(trimmed),
            });
            continue;
        }
        if !paragraph.is_empty() {
            paragraph.push(' ');
        }
        paragraph.push_str(trimmed);
    }
    flush(&mut doc, &mut paragraph, current);
    doc.pages = vec![PageText {
        page: 1,
        markdown: markdown.to_string(),
        needs_ocr: false,
    }];
    doc
}

/// The synthetic section a file's preamble belongs to, at the same index the PDF path uses.
fn front_matter() -> Section {
    Section {
        level: 0,
        title: "Front matter".to_string(),
        number: String::new(),
        page: 1,
        path: vec!["Front matter".to_string()],
    }
}

/// `## 3.2 The chain rule` → `(2, "3.2 The chain rule")`.
fn heading(line: &str) -> Option<(u8, String)> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let title = line[hashes..].trim();
    (!title.is_empty()).then(|| (hashes.min(4) as u8, title.to_string()))
}

/// Add one heading's section and return its index: level, number, title and ancestor path.
fn push_section(doc: &mut Doc, level: u8, title: &str) -> usize {
    let (number, name) = split_number(title);
    let label = match (number.is_empty(), name.is_empty()) {
        (true, _) => name.clone(),
        (false, true) => number.clone(),
        (false, false) => format!("{number} {name}"),
    };
    let parent = doc.sections.iter().rev().find(|parent| parent.level < level);
    let mut path = parent.map(|parent| parent.path.clone()).unwrap_or_default();
    path.push(label);
    doc.sections.push(Section {
        level,
        title: name,
        number,
        page: 1,
        path,
    });
    doc.sections.len() - 1
}

/// `3.2 The chain rule` → `("3.2", "The chain rule")`: a heading the source numbers keeps the number,
/// so a citation reads the way the file writes it.
fn split_number(title: &str) -> (String, String) {
    let mut parts = title.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or_default();
    let rest = parts.next().unwrap_or_default().trim();
    let numeric = !first.is_empty()
        && first.chars().any(|c| c.is_ascii_digit())
        && first.chars().all(|c| c.is_ascii_digit() || c == '.');
    if numeric {
        (first.trim_end_matches('.').to_string(), rest.to_string())
    } else {
        (String::new(), title.trim().to_string())
    }
}

/// Close the paragraph being collected, if any, as one prose block.
fn flush(doc: &mut Doc, paragraph: &mut String, section: usize) {
    let text = paragraph.trim().to_string();
    paragraph.clear();
    if text.is_empty() {
        return;
    }
    doc.blocks.push(Block {
        page: 1,
        section,
        kind: "prose",
        tokens: estimate(&text),
        text,
    });
}

/// HTML as Markdown: headings become `#`, block elements become blank lines, entities are resolved
/// and `<script>`/`<style>` vanish with their contents.
fn html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // Inside `<script>`/`<style>`: nothing there is part of what the page says.
    let mut skip: Option<String> = None;
    while let Some(at) = rest.find('<') {
        if skip.is_none() {
            out.push_str(&entities(&rest[..at]));
        }
        let Some(end) = rest[at..].find('>') else {
            break;
        };
        let tag = &rest[at + 1..at + end];
        let name = tag_name(tag);
        let inside = skip.is_some();
        if !inside && (name == "script" || name == "style") && !tag.starts_with('/') {
            skip = Some(name);
        } else if inside && skip.as_deref() == Some(name.as_str()) {
            skip = None;
        } else if !inside {
            out.push_str(block(tag));
        }
        rest = &rest[at + end + 1..];
    }
    if skip.is_none() {
        out.push_str(&entities(rest));
    }
    collapse(&out)
}

/// One tag's element name, lowercased: `h2` from `h2 class="x"` or from `/h2`.
fn tag_name(tag: &str) -> String {
    tag.trim_start_matches('/')
        .split(|c: char| c.is_whitespace() || c == '/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// What one tag becomes: a heading mark, a line break, a cell gap, or nothing.
fn block(tag: &str) -> &'static str {
    let closing = tag.starts_with('/');
    match (closing, tag_name(tag).as_str()) {
        (false, "h1") => "\n\n# ",
        (false, "h2") => "\n\n## ",
        (false, "h3") => "\n\n### ",
        (false, "h4" | "h5" | "h6") => "\n\n#### ",
        (false, "li") => "\n- ",
        (false, "td" | "th") => " | ",
        (false, "p" | "div" | "section" | "article" | "blockquote" | "pre" | "table" | "tr"
        | "br") => "\n\n",
        (true, "li") => "\n",
        (true, "td" | "th") => " ",
        (true, "p" | "div" | "section" | "article" | "blockquote" | "pre" | "table" | "tr"
        | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") => "\n\n",
        _ => "",
    }
}

/// The named entities a saved page uses for punctuation, resolved.
fn entities(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&hellip;", "…")
}

/// Runs of blank lines collapsed to one and trailing spaces dropped: the block boundaries a Markdown
/// walker expects.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0usize;
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// LaTeX as Markdown: `\title`/`\chapter`…`\subsubsection` become headings, `\begin`/`\end`, comments
/// and cross-references are dropped, and the prose and `$…$` math are kept as written.
fn latex(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let line = line.split('%').next().unwrap_or_default().trim();
        if line.is_empty() {
            out.push('\n');
            continue;
        }
        if line.starts_with("\\begin{") || line.starts_with("\\end{") {
            continue;
        }
        if let Some((level, title)) = sectioning(line) {
            out.push('\n');
            out.push_str(&"#".repeat(usize::from(level)));
            out.push(' ');
            out.push_str(&title);
            out.push('\n');
            continue;
        }
        if PREAMBLE.iter().any(|command| line.starts_with(command)) {
            continue;
        }
        out.push_str(&references(line));
        out.push('\n');
    }
    collapse(&out)
}

/// Commands that configure the document rather than say anything in it: a preamble line is not prose
/// and must not become a chunk of the front matter.
const PREAMBLE: [&str; 12] = [
    "\\documentclass",
    "\\usepackage",
    "\\newcommand",
    "\\renewcommand",
    "\\providecommand",
    "\\def",
    "\\setlength",
    "\\input",
    "\\include",
    "\\bibliography",
    "\\bibliographystyle",
    "\\maketitle",
];

/// `\section*{The chain rule}` → `(2, "The chain rule")`.
fn sectioning(line: &str) -> Option<(u8, String)> {
    const COMMANDS: [(&str, u8); 6] = [
        ("\\title", 1),
        ("\\chapter", 1),
        ("\\section", 2),
        ("\\subsection", 3),
        ("\\subsubsection", 4),
        ("\\paragraph", 4),
    ];
    COMMANDS.iter().find_map(|(command, level)| {
        let rest = line.strip_prefix(command)?;
        let rest = rest.strip_prefix('*').unwrap_or(rest);
        let title = rest.trim_start().strip_prefix('{')?;
        let end = title.find('}')?;
        Some((*level, title[..end].trim().to_string()))
    })
}

/// `line` with `\label{}`, `\index{}`, `\cite{}`, `\ref{}` and `\eqref{}` and their arguments gone:
/// a target and a number that mean nothing once the file is prose.
fn references(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find('\\') {
        let tail = &rest[at + 1..];
        let end = tail
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(tail.len());
        let command = &tail[..end];
        let argument = tail[end..].trim_start();
        if matches!(command, "label" | "index" | "cite" | "ref" | "eqref")
            && let Some(argument) = argument.strip_prefix('{')
            && let Some(close) = matching_brace(argument)
        {
            out.push_str(&rest[..at]);
            rest = &argument[close + 1..];
            continue;
        }
        out.push_str(&rest[..=at]);
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// The index of the `}` that closes an already-opened group, nested groups counted.
fn matching_brace(text: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (index, ch) in text.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}
