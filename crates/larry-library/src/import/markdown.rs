//! The markdown an import adds to `curriculum/`: table rows, sections, and one inserted note.
//!
//! The four curriculum files are hand-authored prose around two tables, and an import must add to
//! them without ever losing a line somebody wrote. So nothing here re-renders a file from parsed
//! rows: [`append_rows`] finds the table whose first header cell it was given and splices new rows
//! after its last line, and [`insert_after_title`] puts one block after the `# ` line exactly once.

use crate::curriculum;

/// One cell's text: one line, no table-breaking pipes, trimmed, at most `max` characters.
pub(crate) fn cell(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for ch in text.chars() {
        match ch {
            '\n' | '\r' | '\t' => space = true,
            '|' => {
                if space && !out.is_empty() {
                    out.push(' ');
                }
                space = false;
                out.push('/');
            }
            other => {
                if space && !out.is_empty() {
                    out.push(' ');
                }
                space = false;
                out.push(other);
            }
        }
    }
    let out = out.trim().to_owned();
    if out.chars().count() <= max {
        return out;
    }
    let mut cut: String = out.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// A table row line: `| a | b |`.
pub(crate) fn row(cells: &[String]) -> String {
    let mut line = String::from("|");
    for cell in cells {
        line.push(' ');
        line.push_str(cell);
        line.push_str(" |");
    }
    line
}

/// The data rows (header excluded) of the table whose first header cell is `first`.
pub(crate) fn rows(text: &str, first: &str) -> Vec<Vec<String>> {
    curriculum::table_with_first_cell(text, first).unwrap_or_default()
}

/// Append `rows` to the table whose first header cell is `header[0]`, or write the table when the
/// file has none. Returns the new text and how many rows landed.
pub(crate) fn append_rows(text: &str, header: &[&str], rows: &[String]) -> (String, usize) {
    if rows.is_empty() || header.is_empty() {
        return (text.to_owned(), 0);
    }
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let found = lines.iter().position(|line| {
        let trimmed = line.trim();
        trimmed.starts_with('|') && split(trimmed).first().is_some_and(|cell| cell.eq_ignore_ascii_case(header[0]))
    });
    let insert_at = match found {
        Some(index) => {
            let mut end = index + 1;
            while end < lines.len() && lines[end].trim().starts_with('|') {
                end += 1;
            }
            end
        }
        None => {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            let names: Vec<String> = header.iter().map(|name| (*name).to_owned()).collect();
            lines.push(row(&names));
            lines.push(row(&names.iter().map(|_| "---".to_owned()).collect::<Vec<_>>()));
            lines.len()
        }
    };
    let count = rows.len();
    lines.splice(insert_at..insert_at, rows.iter().cloned());
    (joined(lines), count)
}

/// The body of the `## heading` section, without its heading line.
pub(crate) fn section(text: &str, heading: &str) -> Option<String> {
    let wanted = heading.trim().to_ascii_lowercase();
    let mut body: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("## ") {
            if inside {
                break;
            }
            inside = rest.trim().to_ascii_lowercase() == wanted;
            continue;
        }
        if trimmed.starts_with("# ") && inside {
            break;
        }
        if inside {
            body.push(line);
        }
    }
    inside.then(|| body.join("\n").trim().to_owned())
}

/// The bullet items of one section, without their `- ` marks.
pub(crate) fn bullets(text: &str) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("- ") {
            let rest = rest.trim();
            if !rest.is_empty() {
                items.push(rest.to_owned());
            }
            continue;
        }
        // A wrapped bullet continues on the next line; keep its words with it.
        if trimmed.is_empty() || !line.starts_with("  ") {
            continue;
        }
        if let Some(last) = items.last_mut() {
            last.push(' ');
            last.push_str(trimmed);
        }
    }
    items
}

/// Put `block` right after the `# ` title, once: nothing changes when `marker` is already there.
pub(crate) fn insert_after_title(text: &str, marker: &str, block: &str) -> (String, bool) {
    if text.contains(marker) {
        return (text.to_owned(), false);
    }
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let at = lines
        .iter()
        .position(|line| line.trim_start().starts_with("# "))
        .map_or(0, |index| index + 1);
    let mut added: Vec<String> = Vec::new();
    if at > 0 {
        added.push(String::new());
    }
    added.extend(block.lines().map(str::to_owned));
    lines.splice(at..at, added);
    (joined(lines), true)
}

/// The lines as a file: one trailing newline, no doubled blank line at the end.
fn joined(lines: Vec<String>) -> String {
    let mut text = lines.join("\n");
    while text.ends_with('\n') {
        text.pop();
    }
    text.push('\n');
    text
}

/// A table line's cells, trimmed.
fn split(line: &str) -> Vec<String> {
    line.trim_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}
