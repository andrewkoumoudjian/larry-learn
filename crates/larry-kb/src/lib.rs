//! Larry Learn's per-subject knowledge base: textbook ingestion, structure-aware chunking, hybrid
//! retrieval and curriculum anchoring. Research spike; see `docs/larry/research/KNOWLEDGE_BASE.md`.
//!
//! ```text
//! <subject>/sources/
//!   catalog.md  index.md  anchors.json  <source>.pdf
//!   .index/kb.sqlite          chunks, FTS5, int8 vectors, figures, exercises, anchors
//!   .index/media/<source>/…   figure and formula crops (PNG)
//! ```
//!
//! The crate is headless, synchronous and pure Rust. `larry-mcp` exposes [`Kb`] as the
//! `learn_source_*` tools; code mode binds the same methods as a typed module.
//!
//! Pipeline: [`extract`] (pdf-inspector + lopdf outline) → [`math`] (math-font regions to LaTeX)
//! → [`structure`] (sections, figures, exercises) → [`chunk`] (ids and locators) → [`embed`]
//! (model2vec) → [`store`] (SQLite FTS5 + vectors, RRF) → [`align`] (anchors, exercise bank).
//!
//! A source that is not a PDF — Markdown, plain text, LaTeX, saved HTML — skips the first two
//! steps and enters the same pipeline at [`structure`] through [`text`].

#![forbid(unsafe_code)]

pub mod align;
pub mod chunk;
pub mod embed;
pub mod error;
pub mod extract;
pub mod gate;
pub mod kb;
pub mod layout;
pub mod math;
pub mod media;
pub mod pdfium;
pub mod render;
pub mod store;
pub mod structure;
pub mod text;
pub mod types;

pub use chunk::Chunker;
pub use embed::{Embedder, ModelSpec};
pub use error::{Error, Result};
pub use extract::PdfExtract;
pub use kb::Kb;
pub use store::{NewDocument, SearchMode, Store};
pub use types::{
    Anchor, AnchorStatus, AnchorTarget, Chunk, Cite, Exercise, Figure, Hit, IngestReport, Locator,
    PageText, Section, SourceKind, SourceMeta,
};
