//! The host side of the sandbox: a subject directory, the knowledge-base seam, and the `larry` global
//! built from the registry.
//!
//! The host holds no cached state. Every call opens the subject and reads the file it needs, so a
//! script's own write is visible to its next read, and code mode and the direct tools always see the
//! same disk. The library is the only gate: this module locates data and binds it, and every rule
//! (`can_raise`, `due`, `validate`, `append_*`) is the library's own function.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use larry_library::{Objective, Subject};
use psychoscript::{HostFunction, HostValue};

use crate::binding::{Binding, Endpoint, Registry};
use crate::kb::{KbProvider, NoKb};
use crate::refusal::Refused;

/// A subject directory plus the retrieval provider code mode was opened with.
#[derive(Clone)]
pub struct LarryHost {
    dir: PathBuf,
    kb: Arc<dyn KbProvider>,
    pinned_objective: Option<String>,
}

impl LarryHost {
    /// A host over `dir`, with no knowledge base ([`NoKb`]).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self::with_kb(dir, Arc::new(NoKb))
    }

    /// A host over `dir`, searching `kb`.
    pub fn with_kb(dir: impl Into<PathBuf>, kb: Arc<dyn KbProvider>) -> Self {
        LarryHost {
            dir: dir.into(),
            kb,
            pinned_objective: None,
        }
    }

    /// Pins a default objective slug for sessions scoped to a specific objective.
    pub fn with_objective(mut self, objective: Option<String>) -> Self {
        self.pinned_objective = objective.filter(|slug| !slug.trim().is_empty());
        self
    }

    /// A host over `dir`, having checked that it is a subject: what a run opens with.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, Refused> {
        let dir = dir.into();
        if !dir.join("subject.json").exists() {
            return Err(Refused::host(
                "larry",
                format!("{} is not a subject directory (no subject.json)", dir.display()),
            )
            .hint("pass the subject's own directory, the one that holds subject.json and objectives/"));
        }
        Ok(LarryHost::new(dir))
    }

    /// The subject directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The retrieval provider in use.
    pub fn kb(&self) -> &Arc<dyn KbProvider> {
        &self.kb
    }

    /// The subject, read now.
    pub fn subject(&self) -> Result<Subject, Refused> {
        Subject::open(&self.dir).map_err(|error| {
            Refused::host("larry", format!("{}: {error}", self.dir.display()))
                .hint("the subject directory must hold subject.json")
        })
    }

    /// One objective: the named one, else the session-pinned one, else the subject's active one.
    pub fn objective(&self, requested: Option<&str>) -> Result<Objective, Refused> {
        let subject = self.subject()?;
        let effective = requested.or(self.pinned_objective.as_deref());
        if let Some(slug) = effective {
            return subject.objective(slug).map_err(|error| {
                Refused::rule("larry", format!("no objective {slug:?}: {error}"))
                    .hints(known_objectives(&subject))
            });
        }
        match subject.active_objective() {
            Some(objective) => Ok(objective),
            None => Err(Refused::rule(
                "larry",
                format!("subject {:?} has no active objective", subject.slug()),
            )
            .hints(known_objectives(&subject))
            .hint("pass `objective` to name one")),
        }
    }

    /// The `larry` global the sandbox installs: the root functions, then one object per namespace.
    pub fn global(&self, registry: &Registry) -> HostValue {
        let mut fields: Vec<(String, HostValue)> = Vec::new();
        for entry in registry.root_entries() {
            let function = endpoint_fn(self.clone(), &entry.decl, entry.endpoint);
            fields.push((entry.decl.name.to_owned(), HostValue::Function(function)));
        }
        for (namespace, entries) in registry.namespaces() {
            let functions: Vec<(String, HostValue)> = entries
                .into_iter()
                .map(|entry| {
                    let function = endpoint_fn(self.clone(), &entry.decl, entry.endpoint);
                    (entry.decl.name.to_owned(), HostValue::Function(function))
                })
                .collect();
            fields.push((namespace.to_owned(), HostValue::object(functions)));
        }
        HostValue::object(fields)
    }
}

/// The host function for one binding: named, with the arity the `.d.ts` promises, so a stack trace and
/// a `length` check both name what the model called.
fn endpoint_fn(host: LarryHost, decl: &Binding, endpoint: Endpoint) -> HostFunction {
    HostFunction::new(move |args, _call| crate::api::call(&host, endpoint, &args))
        .named(decl.name)
        .length(decl.params.len() as u8)
}

/// The objective slugs on disk, as refusal suggestions.
fn known_objectives(subject: &Subject) -> Vec<String> {
    subject
        .objectives()
        .map(|list| {
            list.into_iter()
                .map(|objective| format!("objective: {:?}", objective.slug()))
                .collect()
        })
        .unwrap_or_default()
}
