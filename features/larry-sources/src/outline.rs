//! Where a section starts, by the book's own outline.

/// One heading in a source's outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// The heading as the book writes it.
    pub title: String,
    /// The 1-based page it starts on, when it resolved.
    pub page: Option<u32>,
}

/// The page a heading starts on: its title, its number (`2.2`), or its slug, whichever the link
/// spelled. The outline is the book's own, so a match there is the book's own page.
pub fn section_page(outline: &[Heading], section: &str) -> Option<u32> {
    let wanted = section.trim().trim_start_matches('§').trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let slug = settle(&wanted);
    outline
        .iter()
        .find(|row| {
            let title = row.title.trim().to_lowercase();
            title == wanted
                || title.starts_with(&format!("{wanted} "))
                || settle(&title) == slug
                || settle(&title).starts_with(&format!("{slug}-"))
        })
        .and_then(|row| row.page)
}

/// A heading or id as a link spells it: lower case, words joined by `-`
/// (`apps/desktop/src/surfaces/larry/sources.rs::slug`).
fn settle(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.trim().chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if (ch == ' ' || ch == '-' || ch == '_') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}
