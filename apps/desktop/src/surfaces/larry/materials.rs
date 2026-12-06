//! The Sources tab's two app-side halves: the subject's knowledge base, and adding a material.
//!
//! **The index** is native-only (`larry-kb`: SQLite, PDFium, a static embedding model), so it is
//! read on a thread of its own — `Kb::open_existing`, then its sources, its bookmarks (through
//! `render::outline`, which reads the PDF's own outline without PDFium) and its anchors — and the
//! result lands in a queue this module's poll drains, keyed by the subject's fingerprint. Nothing
//! about it touches the frame thread, and a browser build has no index at all ([`kb::read`]).
//!
//! **Adding a material** is the shell's work: `larry_lesson`'s machine says *picking*, this module
//! shows the app's own file dialog (`rune::Tx::open_files`, the dialog every other surface uses) and
//! copies the chosen files beside the subject's other materials. Indexing them is not this
//! module's: the copy moves the subject's fingerprint, the panel reads `sources/` again, and
//! [`super::indexing`] finds the new file on its next pass — the same pass that finds a material
//! the person dropped in by hand.
//!
//! The state is a `Slot` of its own rather than a field of `struct App` (`AGENTS.md`: new state
//! goes in `opencode_kernel::StateSlots`), and its poll runs inside `larry.poll`.

#[cfg(not(target_arch = "wasm32"))]
use std::cell::Cell;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

use larry_lesson::KnowledgeBase;
use opencode_kernel::Slot;

use crate::App;

/// What the app knows about a subject's index and the material being added.
pub struct Materials {
    /// The read of the subject's index.
    index: Index,
    /// A picker was asked for and has not been shown yet.
    #[cfg(not(target_arch = "wasm32"))]
    picking: Cell<bool>,
}

impl Default for Materials {
    fn default() -> Self {
        Self {
            index: Index::Idle,
            #[cfg(not(target_arch = "wasm32"))]
            picking: Cell::new(false),
        }
    }
}

/// The read of a subject's index, as a machine. Each state holds the last index that landed, so
/// the tabs keep their chips while a newer read is in flight.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
enum Index {
    /// Nothing asked for yet (and, in a browser build, ever).
    Idle,
    /// A read of `subject` at `stamp` is running on its own thread.
    Reading { subject: std::path::PathBuf, stamp: u64, held: Option<KnowledgeBase> },
    /// The read of `subject` at `stamp` landed; `held` is `None` when the subject has no index,
    /// which is an answer too, so it is not asked again until the subject changes.
    Read { subject: std::path::PathBuf, stamp: u64, held: Option<KnowledgeBase> },
    /// The index on disk moved under the same fingerprint (an indexer job finished): asked again
    /// on the next poll.
    Stale { held: Option<KnowledgeBase> },
}

/// What happens to the index read.
#[cfg(not(target_arch = "wasm32"))]
enum IndexEvent {
    /// The poll saw `subject` at `stamp`.
    Wanted { subject: PathBuf, stamp: u64 },
    /// A thread finished reading `subject` at `stamp`.
    Landed { subject: PathBuf, stamp: u64, read: Option<KnowledgeBase> },
    /// No thread could be started for the read in flight.
    SpawnFailed,
    /// An indexer job finished: the index on disk moved under the same fingerprint.
    Moved,
}

/// What the caller does after a step.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct IndexEffects {
    /// Start a read of this subject at this stamp.
    spawn: Option<(PathBuf, u64)>,
    /// A read landed: the tabs re-read the course with it.
    reload: bool,
}

/// The one transition function of [`Index`].
#[cfg(not(target_arch = "wasm32"))]
fn step(state: &mut Index, event: IndexEvent) -> IndexEffects {
    let held = |state: &mut Index| match state {
        Index::Idle => None,
        Index::Reading { held, .. } | Index::Read { held, .. } | Index::Stale { held } => held.take(),
    };
    match event {
        IndexEvent::Wanted { subject, stamp } => {
            let asked = match &*state {
                Index::Reading { subject: at, stamp: was, .. } | Index::Read { subject: at, stamp: was, .. } => {
                    *at == subject && *was == stamp
                }
                Index::Idle | Index::Stale { .. } => false,
            };
            if asked {
                return IndexEffects::default();
            }
            let kept = held(state);
            *state = Index::Reading { subject: subject.clone(), stamp, held: kept };
            IndexEffects { spawn: Some((subject, stamp)), reload: false }
        }
        IndexEvent::Landed { subject, stamp, read } => {
            let current = matches!(&*state, Index::Reading { subject: at, stamp: was, .. } if *at == subject && *was == stamp);
            if !current {
                // A read for a subject or a fingerprint that has since moved on: dropped.
                return IndexEffects::default();
            }
            *state = Index::Read { subject, stamp, held: read };
            IndexEffects { spawn: None, reload: true }
        }
        IndexEvent::SpawnFailed => {
            if let Index::Reading { subject, stamp, held } = std::mem::replace(state, Index::Idle) {
                // No thread to read on: an empty answer, so the tabs still draw, minus the chips.
                *state = Index::Read { subject, stamp, held };
            }
            IndexEffects::default()
        }
        IndexEvent::Moved => {
            match std::mem::replace(state, Index::Idle) {
                Index::Read { held, .. } | Index::Reading { held, .. } | Index::Stale { held } => {
                    // Asked again on the next poll, keeping what is shown meanwhile (never clobbering
                    // an in-flight read back to Idle).
                    *state = Index::Stale { held };
                }
                Index::Idle => {}
            }
            IndexEffects::default()
        }
    }
}

/// The knowledge base and the picker.
pub(crate) static SURFACE: Slot<Materials> = Slot::new();

/// The subject's index as last read, for `LessonHost::knowledge`.
pub(crate) fn knowledge(s: &App) -> Option<&KnowledgeBase> {
    match &s.kernel.slots.get(&SURFACE).index {
        Index::Idle => None,
        Index::Reading { held, .. } | Index::Read { held, .. } | Index::Stale { held } => held.as_ref(),
    }
}

/// Whether a read of the subject's index has landed at all: the indexer offers nothing before it,
/// or a folder that is all indexed would look unindexed for a second.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn settled(s: &App) -> bool {
    matches!(&s.kernel.slots.get(&SURFACE).index, Index::Read { .. } | Index::Stale { .. })
}

/// The index on disk moved (an indexing job finished): read it again, so the row shows its pages.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn moved(s: &mut App) {
    index(s, IndexEvent::Moved);
}

/// Step the index read and run what it returns.
#[cfg(not(target_arch = "wasm32"))]
fn index(s: &mut App, event: IndexEvent) -> bool {
    let effects = step(&mut s.kernel.slots.get_mut(&SURFACE).index, event);
    if let Some((subject, stamp)) = effects.spawn {
        spawn(s, subject, stamp);
    }
    effects.reload
}

/// Hand the panel's `Open` of the picker to the app's dialog: shown by the poll, never mid-frame.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick(s: &mut App) {
    s.kernel.slots.get_mut(&SURFACE).picking.set(true);
}

/// A browser build has no native dialog and no index: adding a material is the desktop app's.
#[cfg(target_arch = "wasm32")]
pub(crate) fn pick(_s: &mut App) {
    larry_lesson::dispatch_material(_s, larry_lesson::MaterialEvent::Failed {
        message: "Add materials in the desktop app.".to_owned(),
    });
}

/// A browser build has no index to read and no dialog to show.
#[cfg(target_arch = "wasm32")]
pub(crate) fn poll(_s: &mut App, _tx: &mut rune::Tx, _directory: &std::path::Path, _fingerprint: u64) {}

/// One poll: land a finished read, ask for the next one, and show the picker.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn poll(s: &mut App, tx: &mut rune::Tx, directory: &Path, fingerprint: u64) {
    land(s, tx, directory);
    index(s, IndexEvent::Wanted { subject: directory.to_path_buf(), stamp: fingerprint });
}

/// Land the finished reads, async material copies, and immediate picker open: run on every frame,
/// ahead of the lesson poll's once-a-second gate.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn land(s: &mut App, tx: &mut rune::Tx, directory: &Path) {
    picker(s, tx);
    while let Some(result) = take_copied() {
        match result {
            Ok(()) => {
                super::indexing::soon(s);
                larry_lesson::dispatch_material(s, larry_lesson::MaterialEvent::Copied);
                s.kernel.slots.touch(&super::lesson::SURFACE);
            }
            Err(message) => {
                larry_lesson::dispatch_material(s, larry_lesson::MaterialEvent::Failed { message });
            }
        }
    }
    let mut reload = false;
    while let Some((subject, stamp, read)) = take_landed() {
        reload |= index(s, IndexEvent::Landed { subject, stamp, read });
    }
    if reload {
        // The tabs' chips, page counts and outlines all come from the index.
        super::lesson::reload_course(s, directory);
    }
}

/// A browser build has no index to land.
#[cfg(target_arch = "wasm32")]
pub(crate) fn land(_s: &mut App, _tx: &mut rune::Tx, _directory: &std::path::Path) {}

/// Read the index of `subject` on a thread of its own; the result lands in the queue.
#[cfg(not(target_arch = "wasm32"))]
fn spawn(s: &mut App, subject: PathBuf, stamp: u64) {
    let spawned = std::thread::Builder::new()
        .name("larry-index".to_owned())
        .spawn(move || {
            let read = kb::read(&subject);
            if let Ok(mut queue) = landed().lock() {
                queue.push((subject, stamp, read));
            }
            // A frame to land it on: with nothing else moving, the panel would keep saying
            // `not indexed` until the next pointer move.
            super::viewer::wake();
        });
    if spawned.is_err() {
        index(s, IndexEvent::SpawnFailed);
    }
}

/// Show the app's file dialog for a material, defaulting to the subject's own `sources/` folder.
#[cfg(not(target_arch = "wasm32"))]
fn picker(s: &mut App, tx: &mut rune::Tx) {
    if !s.kernel.slots.untracked(&SURFACE).picking.get() {
        return;
    }
    s.kernel.slots.get_mut(&SURFACE).picking.set(false);
    let directory = super::lesson::subject_directory(s).map(|subject| subject.join("sources"));
    let options = rune::FileDialogOptions {
        title: "Add material".to_owned(),
        directory,
        ..Default::default()
    }
    .filter("Materials", &["pdf", "epub", "md", "markdown", "txt", "html", "htm"]);
    tx.open_files(options, |s: &mut App, result, tx| picked(s, result, tx));
}

/// The picker's answer: copy what it returned, and stop: the folder is the indexer's queue.
#[cfg(not(target_arch = "wasm32"))]
fn picked(s: &mut App, result: rune::FileDialogFilesResult, _tx: &mut rune::Tx) {
    let files = match result {
        Ok(Some(files)) => files,
        Ok(None) => {
            larry_lesson::dispatch_material(s, larry_lesson::MaterialEvent::Picked { files: 0 });
            return;
        }
        Err(error) => {
            larry_lesson::dispatch_material(s, larry_lesson::MaterialEvent::Failed { message: error.to_string() });
            return;
        }
    };
    larry_lesson::dispatch_material(s, larry_lesson::MaterialEvent::Picked { files: files.len() });
    let Some(subject) = super::lesson::subject_directory(s) else {
        larry_lesson::dispatch_material(
            s,
            larry_lesson::MaterialEvent::Failed {
                message: "No subject is open, so there is nowhere to put a material.".to_owned(),
            },
        );
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("larry-copy-material".to_owned())
        .spawn(move || {
            let result = copy_materials(&subject, &files);
            if let Ok(mut queue) = copied().lock() {
                queue.push(result);
            }
            super::viewer::wake();
        });
    if let Err(error) = spawned {
        larry_lesson::dispatch_material(
            s,
            larry_lesson::MaterialEvent::Failed { message: format!("Couldn't start copy worker: {error}") },
        );
    }
}

/// Copy `files` into the subject's `sources/` off the frame thread so large textbooks never stall UI.
#[cfg(not(target_arch = "wasm32"))]
fn copy_materials(subject: &Path, files: &[PathBuf]) -> Result<(), String> {
    let sources = subject.join("sources");
    if let Err(error) = std::fs::create_dir_all(&sources) {
        return Err(format!("Couldn't make the sources folder: {error}"));
    }
    for file in files {
        let name = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .ok_or_else(|| format!("`{}` has no file name.", file.display()))?;
        let dest = larry_core::paths::unique_path(&sources, &name);
        if let Err(error) = std::fs::copy(file, &dest) {
            return Err(format!("Couldn't copy {name}: {error}"));
        }
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn copied() -> &'static std::sync::Mutex<Vec<Result<(), String>>> {
    static COPIED: std::sync::OnceLock<std::sync::Mutex<Vec<Result<(), String>>>> = std::sync::OnceLock::new();
    COPIED.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

#[cfg(not(target_arch = "wasm32"))]
fn take_copied() -> Option<Result<(), String>> {
    let mut queue = copied().lock().ok()?;
    (!queue.is_empty()).then(|| queue.remove(0))
}

/// One finished read: the subject it read, the fingerprint it belongs to, and what it found.
#[cfg(not(target_arch = "wasm32"))]
type Landed = (PathBuf, u64, Option<KnowledgeBase>);

/// The queue a finished index read lands in. One process-wide queue: the entry carries its own
/// subject and fingerprint, so two sessions on two subjects cannot mix.
#[cfg(not(target_arch = "wasm32"))]
fn landed() -> &'static std::sync::Mutex<Vec<Landed>> {
    static LANDED: std::sync::OnceLock<std::sync::Mutex<Vec<Landed>>> = std::sync::OnceLock::new();
    LANDED.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// The oldest finished read, taken off the queue.
#[cfg(not(target_arch = "wasm32"))]
fn take_landed() -> Option<Landed> {
    let mut queue = landed().lock().ok()?;
    (!queue.is_empty()).then(|| queue.remove(0))
}


/// The index, read from a subject's own directory. PDFium and the index exist only in a native
/// build; the browser answers `None` and the tabs draw without chips (`surfaces/larry/viewer.rs`
/// has the same split for the source viewer).
#[cfg(not(target_arch = "wasm32"))]
mod kb {
    use std::path::Path;

    use larry_lesson::{AnchorKind, AnchorState, KbAnchor, KbAnchorTarget, KbOutline, KbSource, KnowledgeBase, OutlineRow};

    /// The subject's index as the panel reads it: its sources, their bookmarks, and the anchors.
    /// `None` when nothing is indexed, so a subject with no index reads as an empty one.
    pub fn read(subject: &Path) -> Option<KnowledgeBase> {
        let index = larry_kb::Kb::open_metadata_only(subject).ok().flatten()?;
        let stored_sections: std::collections::HashMap<String, Vec<larry_kb::types::Section>> =
            index.store().all_sections().unwrap_or_default().into_iter().collect();
        let mut out = KnowledgeBase::default();
        for meta in index.sources().unwrap_or_default() {
            let path = meta.path.to_string_lossy().replace('\\', "/");
            if let Some(sections) = stored_sections.get(&meta.id)
                && !sections.is_empty()
            {
                let entries: Vec<OutlineRow> = sections
                    .iter()
                    .map(|sec| OutlineRow {
                        level: sec.level.clamp(1, 3),
                        number: sec.number.clone(),
                        title: sec.title.clone(),
                        page: sec.page,
                    })
                    .collect();
                out.outlines.push(KbOutline { source: meta.id.clone(), entries });
            } else if meta.kind == larry_kb::SourceKind::Pdf {
                // Legacy pre-sections index fallback: read the PDF's own bookmarks.
                let entries: Vec<OutlineRow> = std::fs::read(subject.join("sources").join(&meta.path))
                    .map(|bytes| {
                        larry_kb::render::outline(&bytes)
                            .into_iter()
                            .filter_map(|entry| {
                                Some(OutlineRow {
                                    level: entry.level.clamp(1, 3) as u8,
                                    number: String::new(),
                                    title: entry.title,
                                    page: entry.page?,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if !entries.is_empty() {
                    out.outlines.push(KbOutline { source: meta.id.clone(), entries });
                }
            }
            out.sources.push(KbSource {
                id: meta.id.clone(),
                title: meta.title.clone(),
                short: meta.short.clone(),
                kind: meta.kind.as_str().to_owned(),
                path,
                pages: meta.pages,
                bytes: meta.bytes,
            });
        }
        for target in index.anchors().unwrap_or_default() {
            let anchors = target
                .anchors
                .iter()
                .filter_map(|anchor| {
                    let state = AnchorState::parse(anchor.status.as_str())?;
                    state.shown().then(|| KbAnchor {
                        chunk: anchor.chunk.clone(),
                        source: anchor.locator.source.clone(),
                        section: anchor.locator.section.last().cloned(),
                        page: anchor.locator.pdf_pages.first().copied().or_else(|| anchor.locator.display_page()),
                        state,
                    })
                })
                .collect();
            out.anchors.push(KbAnchorTarget {
                kind: if target.kind == "unit" { AnchorKind::Unit } else { AnchorKind::Subskill },
                id: target.id,
                anchors,
            });
        }
        Some(out)
    }
}

