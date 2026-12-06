//! A place in a subject's sources, as a link: what the tutor cites, what a question's reference
//! chip carries, what an annotation points back to, and what the side panel's source viewer opens.
//!
//! ```text
//! larry-src:<source>                       the source, at its start
//! larry-src:<source>#page=278              a 1-based PDF page
//! larry-src:<source>#chunk=ch_0123abcd…    a knowledge-base chunk (larry-kb `Chunk::id`)
//! larry-src:<source>#sec=3.6               a section, by its number or its heading text
//! larry-src:<source>#chunk=ch_…&page=278   several at once: the viewer prefers chunk, then page, then sec
//! ```
//!
//! `<source>` is the knowledge base's source id (`larry_kb::SourceMeta::id`) or, for a file the
//! index has not seen, its path relative to the subject's `sources/` folder. Both are
//! percent-encoded where they hold anything outside `[A-Za-z0-9._~/-]`, so a link survives Markdown.
//!
//! The type is plain data: it opens nothing. The desktop resolves it (`surfaces/larry/sources.rs`)
//! and the files feature routes the scheme to it.

/// The link scheme, with its colon.
pub const SCHEME: &str = "larry-src:";

/// A place in a source.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SourceTarget {
    /// The source id, or a path under `sources/`.
    pub source: String,
    /// A knowledge-base chunk in it.
    pub chunk: Option<String>,
    /// A 1-based PDF page.
    pub page: Option<u32>,
    /// A section number (`3.6`) or heading text.
    pub section: Option<String>,
}

impl SourceTarget {
    /// The source, at its start.
    pub fn source(source: impl Into<String>) -> Self {
        Self { source: source.into(), ..Self::default() }
    }

    /// `link`, if it is a `larry-src:` link with a source.
    pub fn parse(link: &str) -> Option<Self> {
        let rest = link.trim().strip_prefix(SCHEME)?;
        let rest = rest.strip_prefix("//").unwrap_or(rest);
        let (source, fragment) = rest.split_once('#').unwrap_or((rest, ""));
        let source = decode(source.trim_end_matches('/'));
        if source.is_empty() {
            return None;
        }
        let mut target = Self::source(source);
        for pair in fragment.split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = decode(value);
            match key {
                "chunk" if !value.is_empty() => target.chunk = Some(value),
                "page" => target.page = value.parse().ok().filter(|page| *page > 0),
                "sec" if !value.is_empty() => target.section = Some(value),
                _ => {}
            }
        }
        Some(target)
    }

    /// The link that [`parse`](Self::parse) reads back to `self`.
    pub fn to_link(&self) -> String {
        let mut out = format!("{SCHEME}{}", encode(&self.source));
        let mut parts = Vec::new();
        if let Some(chunk) = &self.chunk {
            parts.push(format!("chunk={}", encode(chunk)));
        }
        if let Some(page) = self.page {
            parts.push(format!("page={page}"));
        }
        if let Some(section) = &self.section {
            parts.push(format!("sec={}", encode(section)));
        }
        if !parts.is_empty() {
            out.push('#');
            out.push_str(&parts.join("&"));
        }
        out
    }

    /// A Markdown link to this place, labelled `label` (`[§3.6, p. 278](larry-src:…)`).
    pub fn markdown(&self, label: &str) -> String {
        format!("[{}]({})", label.replace(['[', ']'], ""), self.to_link())
    }
}

/// Whether `link` uses this scheme, before parsing it.
pub fn is_source_link(link: &str) -> bool {
    link.trim_start().starts_with(SCHEME)
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"._~/-".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = text.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
