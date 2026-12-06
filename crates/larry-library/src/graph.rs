//! `graph/propositions.jsonl` and `graph/chains.jsonl`: what the lessons established, and how.
//!
//! Both files are append-only JSON lines. A line that will not parse is skipped and counted, so one
//! bad write never hides the rest of the graph; appends dedupe on the item id.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::date;
use crate::error::Result;
use crate::paths;

/// A statement the material established, with the sources that support it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposition {
    /// Stable id, `prop_…`.
    pub id: String,
    /// The statement itself.
    pub text: String,
    /// Locators of the sources that support it.
    #[serde(default)]
    pub sources: Vec<String>,
    /// When it was recorded, RFC 3339.
    #[serde(default = "date::now_rfc3339")]
    pub created: String,
}

impl Proposition {
    /// A proposition recorded now.
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            sources: Vec::new(),
            created: date::now_rfc3339(),
        }
    }

    /// Add a source locator.
    pub fn from_source(mut self, source: impl Into<String>) -> Self {
        self.sources.push(source.into());
        self
    }
}

/// A reasoning chain: premises that lead to a conclusion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chain {
    /// Stable id, `chain_…`.
    pub id: String,
    /// Proposition ids that are the premises.
    #[serde(default)]
    pub premises: Vec<String>,
    /// The proposition id the premises lead to.
    pub conclusion: String,
    /// Locators of the sources that support the inference.
    #[serde(default)]
    pub sources: Vec<String>,
}

impl Chain {
    /// A chain recorded now.
    pub fn new(id: impl Into<String>, conclusion: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            premises: Vec::new(),
            conclusion: conclusion.into(),
            sources: Vec::new(),
        }
    }

    /// Add a premise id.
    pub fn with_premise(mut self, premise: impl Into<String>) -> Self {
        self.premises.push(premise.into());
        self
    }
}

/// Both graph files, plus how many lines were unreadable.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Graph {
    /// Propositions in file order.
    pub propositions: Vec<Proposition>,
    /// Chains in file order.
    pub chains: Vec<Chain>,
    /// Lines skipped because they were not valid JSON or had no id.
    pub skipped: usize,
}

/// Read `propositions.jsonl`; a missing file is an empty list.
pub fn read_propositions(path: &Path) -> Result<(Vec<Proposition>, usize)> {
    read_jsonl(path)
}

/// Read `chains.jsonl`; a missing file is an empty list.
pub fn read_chains(path: &Path) -> Result<(Vec<Chain>, usize)> {
    read_jsonl(path)
}

/// Append propositions that are not already in the file, returning how many were added.
pub fn append_propositions(path: &Path, items: &[Proposition]) -> Result<usize> {
    let (existing, _) = read_propositions(path)?;
    let seen: HashSet<String> = existing.into_iter().map(|item| item.id).collect();
    let fresh: Vec<&Proposition> = items
        .iter()
        .filter(|item| !item.id.is_empty() && !seen.contains(&item.id))
        .collect();
    let mut added = 0;
    let mut batch = Vec::new();
    let mut taken: HashSet<&str> = HashSet::new();
    for item in fresh {
        if taken.insert(item.id.as_str()) {
            batch.push(item);
            added += 1;
        }
    }
    if let Some(dir) = path.parent() {
        paths::ensure_dir(dir)?;
    }
    for item in batch {
        paths::append_json_line(path, item)?;
    }
    Ok(added)
}

/// Append chains that are not already in the file, returning how many were added.
pub fn append_chains(path: &Path, items: &[Chain]) -> Result<usize> {
    let (existing, _) = read_chains(path)?;
    let seen: HashSet<String> = existing.into_iter().map(|item| item.id).collect();
    let mut taken: HashSet<&str> = HashSet::new();
    let mut batch = Vec::new();
    for item in items {
        if item.id.is_empty() || seen.contains(&item.id) || !taken.insert(item.id.as_str()) {
            continue;
        }
        batch.push(item);
    }
    if let Some(dir) = path.parent() {
        paths::ensure_dir(dir)?;
    }
    for item in &batch {
        paths::append_json_line(path, item)?;
    }
    Ok(batch.len())
}

fn read_jsonl<T: serde::de::DeserializeOwned>(path: &Path) -> Result<(Vec<T>, usize)> {
    let Some(text) = paths::read_to_string_opt(path)? else {
        return Ok((Vec::new(), 0));
    };
    let mut items = Vec::new();
    let mut skipped = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<T>(line) {
            Ok(item) => items.push(item),
            Err(_) => skipped += 1,
        }
    }
    Ok((items, skipped))
}
