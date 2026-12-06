//! The knowledge-base seam: what `larry.kb.search` and `larry.kb.anchors` call.
//!
//! Retrieval lives in `crates/larry-kb` (its own worker), which will implement [`KbProvider`]; this
//! crate only defines the shape and ships [`NoKb`], so code mode compiles and behaves honestly with
//! no corpus at all: empty lists, and a note in `larry.context()` that says why.
//!
//! A provider is read-only by construction: both methods take `&self` and return owned rows, so a
//! script can search a corpus but cannot index, delete or write one.

use std::path::Path;

/// One passage from the learner's sources.
#[derive(Clone, Debug, PartialEq)]
pub struct KbHit {
    /// Stable id, so a script can dedupe or cite a hit twice.
    pub id: String,
    /// The passage's title, as the corpus names it.
    pub title: String,
    /// The passage itself, short enough to show: what a citation quotes.
    pub snippet: String,
    /// The relevance score the provider computed, best first. Higher is better.
    pub score: f64,
    /// The file the passage came from.
    pub source: String,
    /// What a citation shows: a page, a section, a timestamp.
    pub locator: String,
    /// The place itself, as `larry-src:` link, so a script can hand the learner a way in
    /// (`[§3.6, p. 278](larry-src:…)`); empty for a provider that cannot open its sources.
    pub link: String,
    /// The subskill the provider filed it under, when it files them.
    pub subskill: Option<String>,
}

/// A passage that grounds one subskill: what the material actually says about it.
#[derive(Clone, Debug, PartialEq)]
pub struct KbAnchor {
    /// The subskill the anchor grounds.
    pub subskill: String,
    /// What a citation shows: a page, a section, a timestamp.
    pub locator: String,
    /// The passage's title.
    pub title: String,
    /// The passage itself, short enough to quote.
    pub snippet: String,
    /// The file the passage came from.
    pub source: String,
    /// The place itself, as `larry-src:` link: what a citation's Markdown points at.
    pub link: String,
}

/// Retrieval over one subject's sources.
///
/// Implementations are shared across runs behind an `Arc`, so they must be `Send + Sync`; the calls
/// are synchronous and must be quick, because a blocking binding is not interruptible by the run's
/// time limit (CODEMODE.md §2.1).
pub trait KbProvider: Send + Sync {
    /// The provider's name, shown in `larry.context()` so a script can tell a real corpus from none.
    fn name(&self) -> &str;

    /// Why the provider has nothing, when it has nothing: one sentence for the model.
    fn note(&self) -> Option<&str> {
        None
    }

    /// Up to `k` passages matching `query`, best first, optionally restricted to `subskill`.
    fn search(
        &self,
        subject_dir: &Path,
        query: &str,
        k: usize,
        subskill: Option<&str>,
    ) -> Vec<KbHit>;

    /// Up to `k` passages that ground `subskill`, best first.
    fn anchors(&self, subject_dir: &Path, subskill: &str, k: usize) -> Vec<KbAnchor>;
}

/// The provider a subject with no indexed corpus has: nothing to search, and a note saying so.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoKb;

/// What `NoKb` tells the model, so an empty list is not mistaken for "no match".
pub const NO_KB_NOTE: &str = "no knowledge base is indexed for this subject, so larry.kb.search and \
                              larry.kb.anchors return empty lists; work from the curriculum, \
                              learner-notes.md and the sources you were given in the conversation";

impl KbProvider for NoKb {
    fn name(&self) -> &str {
        "none"
    }

    fn note(&self) -> Option<&str> {
        Some(NO_KB_NOTE)
    }

    fn search(
        &self,
        _subject_dir: &Path,
        _query: &str,
        _k: usize,
        _subskill: Option<&str>,
    ) -> Vec<KbHit> {
        Vec::new()
    }

    fn anchors(&self, _subject_dir: &Path, _subskill: &str, _k: usize) -> Vec<KbAnchor> {
        Vec::new()
    }
}
