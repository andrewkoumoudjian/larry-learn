//! The Sources tab's two app-side halves: the subject's knowledge base, and adding a material.
//!
//! **The index** is native-only (`larry-kb`: SQLite, PDFium, a static embedding model), so it is
//! read on a thread of its own — `Kb::open_existing`, then its sources, its bookmarks (through
//! `render::outline`, which reads the PDF's own outline without PDFium) and its anchors — and the
//! result lands in a queue this module's poll drains, keyed by the subject's fingerprint. Nothing
//! about it touches the frame thread, and a browser build has no index at all ([`kb::read`]).
//!
//! **Adding a material** is the shell's work: `larry_lesson`'s machine says *picking*, this module
//! shows the app's own file dialog (`rune::Tx::open_files`, the dialog every other surface uses),
//! copies the chosen files beside the subject's other materials and starts the indexer in
//! `larry-mcp`'s job thread. Its stages come back through `Sources::job`, once a second, and the
//! panel draws them in the row; a failure is one line, in the danger ink.
//!
//! The state is a `Slot` of its own rather than a field of `struct App` (`AGENTS.md`: new state
//! goes in `opencode_kernel::StateSlots`), and its poll runs inside `larry.poll`.

#[cfg(not(target_arch = "wasm32"))]
use std::cell::Cell;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

use larry_lesson::KnowledgeBase;
#[cfg(not(target_arch = "wasm32"))]
use larry_lesson::{LessonHost, MaterialJob};
use opencode_kernel::Slot;

use crate::App;

/// What the app knows about a subject's index and the material being added.
pub struct Materials {
    /// The read of the subject's index.
    index: Index,
    /// A picker was asked for and has not been shown yet.
    #[cfg(not(target_arch = "wasm32"))]
    picking: Cell<bool>,
    /// When the index jobs were last polled, so they are polled once a second.
    #[cfg(not(target_arch = "wasm32"))]
    polled: Cell<f64>,
}

impl Default for Materials {
    fn default() -> Self {
        Self {
            index: Index::Idle,
            #[cfg(not(target_arch = "wasm32"))]
            picking: Cell::new(false),
            #[cfg(not(target_arch = "wasm32"))]
            polled: Cell::new(0.0),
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
            if let Index::Read { held, .. } = std::mem::replace(state, Index::Idle) {
                // Asked again on the next poll, keeping what is shown meanwhile.
                *state = Index::Stale { held };
            }
            IndexEffects::default()
        }
    }
}

/// The knowledge base, the picker and the jobs.
pub(crate) static SURFACE: Slot<Materials> = Slot::new();

/// How often the indexer's jobs are polled, in seconds.
#[cfg(not(target_arch = "wasm32"))]
const JOB_POLL_SECS: f64 = 1.0;

/// The subject's index as last read, for `LessonHost::knowledge`.
pub(crate) fn knowledge(s: &App) -> Option<&KnowledgeBase> {
    match &s.kernel.slots.get(&SURFACE).index {
        Index::Idle => None,
        Index::Reading { held, .. } | Index::Read { held, .. } | Index::Stale { held } => held.as_ref(),
    }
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

/// A browser build has no index to read and no jobs to watch.
#[cfg(target_arch = "wasm32")]
pub(crate) fn poll(_s: &mut App, _tx: &mut rune::Tx, _directory: &std::path::Path, _fingerprint: u64) {}

/// One poll: land a finished read, ask for the next one, show the picker, and read the jobs.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn poll(s: &mut App, tx: &mut rune::Tx, directory: &Path, fingerprint: u64) {
    land(s, directory);
    index(s, IndexEvent::Wanted { subject: directory.to_path_buf(), stamp: fingerprint });
    picker(s, tx);
    jobs(s);
}

/// Land the finished reads, and re-read the course with them: run on every frame, ahead of the
/// lesson poll's once-a-second gate, so a read that lands on an idle window shows at once.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn land(s: &mut App, directory: &Path) {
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
pub(crate) fn land(_s: &mut App, _directory: &std::path::Path) {}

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

/// The picker's answer: copy what it returned, then start the indexer on each PDF.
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
    match add(s, &files) {
        Ok(jobs) => {
            let poll = !jobs.is_empty();
            larry_lesson::dispatch_material(s, larry_lesson::MaterialEvent::Copied { jobs });
            if poll {
                s.kernel.slots.get_mut(&SURFACE).polled.set(0.0);
            }
        }
        Err(message) => {
            larry_lesson::dispatch_material(s, larry_lesson::MaterialEvent::Failed { message });
        }
    }
}

/// Copy `files` into the subject's `sources/` and start an index job for each one this build can
/// read (PDFs, per `larry-mcp`'s `learn_source_ingest`). Everything else is copied and waits.
#[cfg(not(target_arch = "wasm32"))]
fn add(s: &App, files: &[PathBuf]) -> Result<Vec<MaterialJob>, String> {
    let subject = super::lesson::subject_directory(s)
        .ok_or_else(|| "No subject is open, so there is nowhere to put a material.".to_owned())?;
    let sources = subject.join("sources");
    if let Err(error) = std::fs::create_dir_all(&sources) {
        return Err(format!("Couldn't make the sources folder: {error}"));
    }
    let mut jobs = Vec::new();
    for file in files {
        let name = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .ok_or_else(|| format!("`{}` has no file name.", file.display()))?;
        let dest = larry_core::paths::unique_path(&sources, &name);
        if let Err(error) = std::fs::copy(file, &dest) {
            return Err(format!("Couldn't copy {name}: {error}"));
        }
        let path = dest
            .strip_prefix(&sources)
            .map(|rest| rest.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| name.clone());
        // A PDF is indexed; anything else is copied and listed as not indexed, which is what the
        // next read of `sources/` says (the copy moved the fingerprint, so that read happens).
        if let Some(job) = start(&subject, &dest, &path) {
            jobs.push(job);
        }
    }
    Ok(jobs)
}

/// One copied file: an index job when this build can read it (`larry-mcp` indexes PDFs today),
/// and `None` for a file that is only copied.
#[cfg(not(target_arch = "wasm32"))]
fn start(subject: &std::path::Path, dest: &std::path::Path, path: &str) -> Option<MaterialJob> {
    let pdf = dest
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
    if !pdf {
        return None;
    }
    Some(match larry_mcp::sources().start(subject, dest, "unknown") {
        Ok(id) => MaterialJob {
            id,
            path: path.to_owned(),
            stage: "queued".to_owned(),
            outcome: larry_lesson::JobOutcome::Running,
        },
        Err(error) => MaterialJob {
            id: String::new(),
            path: path.to_owned(),
            stage: String::new(),
            outcome: larry_lesson::JobOutcome::Failed { message: error.to_string() },
        },
    })
}

/// Read the running jobs, once a second, and hand their stages to the panel.
#[cfg(not(target_arch = "wasm32"))]
fn jobs(s: &mut App) {
    let running = s
        .material()
        .jobs()
        .iter()
        .filter(|job| !job.id.is_empty() && !job.outcome.settled())
        .count();
    if running == 0 {
        return;
    }
    let clock = *s.clock;
    if s.kernel.slots.untracked(&SURFACE).polled.get() > 0.0
        && clock - s.kernel.slots.untracked(&SURFACE).polled.get() < JOB_POLL_SECS
    {
        return;
    }
    s.kernel.slots.get_mut(&SURFACE).polled.set(clock);
    let sources = larry_mcp::sources();
    let mut done = false;
    let jobs: Vec<MaterialJob> = s
        .material()
        .jobs()
        .iter()
        .map(|job| match sources.job(&job.id) {
            Some(report) => {
                done |= report.state != "running";
                let outcome = match report.state.as_str() {
                    "done" => larry_lesson::JobOutcome::Done,
                    "failed" => larry_lesson::JobOutcome::Failed {
                        message: report
                            .error
                            .unwrap_or_else(|| "the indexer stopped without saying why".to_owned()),
                    },
                    _ => larry_lesson::JobOutcome::Running,
                };
                MaterialJob {
                    id: job.id.clone(),
                    path: job.path.clone(),
                    stage: report.stage,
                    outcome,
                }
            }
            None if job.id.is_empty() => job.clone(),
            // This build started no such job (another process, or a restart): say so once.
            None => MaterialJob {
                id: job.id.clone(),
                path: job.path.clone(),
                stage: job.stage.clone(),
                outcome: larry_lesson::JobOutcome::Failed {
                    message: "the indexer is not running in this app".to_owned(),
                },
            },
        })
        .collect();
    larry_lesson::dispatch_material(s, larry_lesson::MaterialEvent::Progress { jobs });
    if done {
        // The index changed: read it again so the row shows its pages and outline.
        index(s, IndexEvent::Moved);
    }
    s.kernel.slots.touch(&super::lesson::SURFACE);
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
        let index = larry_kb::Kb::open_existing(subject, None).ok().flatten()?;
        let mut out = KnowledgeBase::default();
        for meta in index.sources().unwrap_or_default() {
            let path = meta.path.to_string_lossy().replace('\\', "/");
            if meta.kind == larry_kb::SourceKind::Pdf {
                // The book's own bookmarks: outline numbers come from the headings the index read,
                // so a bookmark keeps its title and its page and nothing it did not have.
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
                    out.outlines.push(KbOutline {
                        source: meta.id.clone(),
                        entries,
                    });
                }
            }
            out.sources.push(KbSource {
                id: meta.id.clone(),
                title: meta.title.clone(),
                short: meta.short.clone(),
                kind: meta.kind.as_str().to_owned(),
                path,
                pages: meta.pages,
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
                        page: anchor.locator.display_page(),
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

