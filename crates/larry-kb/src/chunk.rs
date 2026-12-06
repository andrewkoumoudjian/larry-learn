//! Structure-aware chunking: never across a section, 300–800 tokens, whole blocks only, stable ids.

use crate::structure::Doc;
use crate::types::{Chunk, Locator};

/// Tunables. The defaults are the ones the research note measured.
#[derive(Debug, Clone)]
pub struct Chunker {
    /// Never grow a chunk past this many estimated tokens.
    pub max_tokens: u32,
    /// Do not start a new chunk before this many tokens, unless the section ends.
    pub min_tokens: u32,
    /// A trailing block at most this long is repeated as the head of the next chunk.
    pub overlap_tokens: u32,
}

impl Default for Chunker {
    fn default() -> Self {
        Self {
            max_tokens: 800,
            min_tokens: 300,
            overlap_tokens: 120,
        }
    }
}

impl Chunker {
    /// Cut a structured book into chunks, in reading order.
    pub fn build(&self, doc: &Doc) -> Vec<Chunk> {
        let mut chunks: Vec<Chunk> = Vec::new();
        let mut index = 0usize;
        let mut carry: Option<usize> = None;
        while index < doc.blocks.len() {
            let section = doc.blocks[index].section;
            let mut blocks: Vec<usize> = Vec::new();
            let mut tokens = 0u32;
            if let Some(previous) = carry.take() {
                let block = &doc.blocks[previous];
                if block.section == section && block.tokens <= self.overlap_tokens {
                    tokens += block.tokens;
                    blocks.push(previous);
                }
            }
            while index < doc.blocks.len() && doc.blocks[index].section == section {
                let block = &doc.blocks[index];
                if tokens >= self.min_tokens && tokens + block.tokens > self.max_tokens {
                    break;
                }
                tokens += block.tokens;
                blocks.push(index);
                index += 1;
            }
            if blocks.iter().all(|i| doc.blocks[*i].section != section) {
                // Nothing fit (a section head at the very end): take the next block whole.
                blocks.push(index);
                index += 1;
            }
            let text = blocks
                .iter()
                .map(|i| doc.blocks[*i].text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            let section_meta = &doc.sections[section];
            let pages = unique(blocks.iter().map(|i| doc.blocks[*i].page));
            let kind = blocks
                .iter()
                .map(|i| doc.blocks[*i].kind)
                .find(|k| *k != "prose")
                .unwrap_or("prose");
            let repeats_heading = chunks
                .last()
                .is_some_and(|c: &Chunk| c.locator.section == section_meta.path);
            let heading = if repeats_heading {
                String::new()
            } else {
                let start = section_meta.path.len().saturating_sub(2);
                format!("## {}\n\n", section_meta.path[start..].join(" › "))
            };
            let body = format!("{heading}{text}");
            if crate::structure::estimate(&body) < 25 {
                // A heading with nothing under it: it occupies no place in retrieval and only adds
                // noise to citations.
                continue;
            }
            let locator = Locator {
                source: String::new(),
                pages: pages.clone(),
                pdf_pages: pages,
                section: section_meta.path.clone(),
            };
            let ordinal = chunks.len() as u32;
            chunks.push(Chunk {
                id: chunk_id("", &locator, &body, ordinal),
                source: String::new(),
                ordinal,
                locator,
                kind: kind.to_string(),
                tokens: crate::structure::estimate(&body),
                text: body,
            });
            if index < doc.blocks.len()
                && doc.blocks[index].section == section
                && let Some(last) = blocks.iter().rev().find(|i| doc.blocks[**i].section == section)
            {
                carry = Some(*last);
            }
        }
        chunks
    }
}

/// Stamp the source id onto chunks and build the final ids.
pub fn stamp(chunks: &mut [Chunk], source: &str) {
    for chunk in chunks.iter_mut() {
        chunk.source = source.to_string();
        chunk.locator.source = source.to_string();
        chunk.id = chunk_id(source, &chunk.locator, &chunk.text, chunk.ordinal);
    }
}

/// `ch_` + 16 hex: BLAKE3 over source, ordinal, locator and text, so re-ingesting is idempotent.
///
/// The ordinal is part of the hash because nothing else in it is unique: a book repeats a one-line
/// block verbatim (a table header, "Solution", the same display formula in two adjacent worked
/// examples), and two chunks of a page can carry identical text, section and page range. Without it
/// the second one takes the first one's id and the store keeps a single row.
pub fn chunk_id(source: &str, locator: &Locator, text: &str, ordinal: u32) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(source.as_bytes());
    hasher.update(b"\0");
    hasher.update(&ordinal.to_le_bytes());
    hasher.update(b"\0");
    for page in &locator.pdf_pages {
        hasher.update(&page.to_le_bytes());
    }
    for part in &locator.section {
        hasher.update(part.as_bytes());
        hasher.update(b"\x1f");
    }
    hasher.update(text.as_bytes());
    let hash = hasher.finalize();
    format!("ch_{}", &hash.to_hex()[..16])
}

fn unique(values: impl Iterator<Item = u32>) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for value in values {
        if !out.contains(&value) {
            out.push(value);
        }
    }
    out
}
