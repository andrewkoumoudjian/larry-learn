//! Making the index hold what the learner put in `sources/`: the scan, the worker, its events.
//!
//! **Why a scan.** A material arrives two ways — *Add material* copies a file into the subject's
//! `sources/` ([`super::materials`]), or the person drops it there — and neither is a moment the
//! index hears about. So the panel's once-a-second poll compares the folder with the index it has
//! already read (`super::materials::knowledge`, opened off the frame thread) and offers what is
//! missing. A file is missing when the index holds no source at its path, or holds one of another
//! size: `larry-kb` records each source's byte count, and a re-ingest is a hash compare.
//!
//! **The worker.** `larry_kb::Kb::ingest_with` is minutes of CPU and PDFium on a real textbook, so
//! each file gets a thread of its own, one file at a time (`larry_lesson::IndexState`), and reports
//! through [`events`]: a process-wide queue the poll drains, woken by `viewer::wake` exactly as the
//! index read lands ([`super::materials`]'s `landed`). The pass itself is the feature crate's
//! machine; nothing here decides what is on screen, it only runs the effects the machine returns.
//!
//! **What is not offered twice.** [`Indexing::tried`] remembers the size and mtime each file had
//! when it was offered, so a PDF the indexer cannot read is reported once, not every second, and a
//! file that is replaced is offered again. PDFium is serialized and panic-fenced inside `larry-kb`;
//! the worker fences a panic of its own too, because a thread that stopped without an event would
//! leave the pass at `Indexing… 42%` forever.
//!
//! **What another indexer holds.** The tutor can index a file itself, through `larry-mcp`'s
//! `learn_source_ingest`, on another thread or in another process entirely. That job says so while
//! it runs: a marker at `<subject>/sources/.index/ingesting/<file name>`
//! (`crates/larry-mcp/src/source.rs::ingesting_marker`, written when the job starts and taken away
//! when it ends). The scan offers nothing a marker holds, and the row says `Indexing…` with no
//! figure, because that job reports to nobody here. When the marker goes the index on disk has
//! moved, so the read is asked for again ([`super::materials::moved`]) and the row shows its
//! pages; a marker left by a job that died is ignored once it is [`MARKER_AGE_MS`] old, and the file
//! is offered to this pass again.
//!
//! The state is a `Slot` of its own (`AGENTS.md`: new state goes in `opencode_kernel::StateSlots`),
//! and the panel reads it through `LessonHost::index`.

#[cfg(not(target_arch = "wasm32"))]
use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

use larry_lesson::{IndexState, RowStage};
#[cfg(not(target_arch = "wasm32"))]
use larry_lesson::{IndexEffects, IndexEvent};
use opencode_kernel::Slot;

use crate::App;

/// The pass over a subject's `sources/`, and what has already been offered to the indexer.
pub struct Indexing {
    /// The rows' words: what is being read, what is queued, what gave up (`larry_lesson`).
    state: IndexState,
    /// The subject the pass belongs to. One pass runs in the whole process, so a subject the panel
    /// has since left can still be the one being read; its events are its own, and its rows say
    /// nothing on another subject's panel.
    #[cfg(not(target_arch = "wasm32"))]
    subject: PathBuf,
    /// Every file this process has offered the indexer, with the stamp it had when it did.
    #[cfg(not(target_arch = "wasm32"))]
    tried: HashMap<PathBuf, Stamp>,
    /// The files that left the indexer's hands — read by this pass, or released by another one —
    /// with when, until the index read that follows finds them: the row goes from `Indexing…` to
    /// its page count without a flash of `not indexed`.
    #[cfg(not(target_arch = "wasm32"))]
    settling: Vec<(String, f64)>,
    /// The files another indexer holds, as the scan last saw them.
    #[cfg(not(target_arch = "wasm32"))]
    foreign: Foreign,
    /// When the folder was last compared with the index, in seconds of the frame clock.
    #[cfg(not(target_arch = "wasm32"))]
    scanned: f64,
}

impl Default for Indexing {
    fn default() -> Self {
        Self {
            state: IndexState::Idle,
            #[cfg(not(target_arch = "wasm32"))]
            subject: PathBuf::new(),
            #[cfg(not(target_arch = "wasm32"))]
            tried: HashMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            settling: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            foreign: Foreign::default(),
            #[cfg(not(target_arch = "wasm32"))]
            scanned: 0.0,
        }
    }
}

/// Indexing's one slot.
pub(crate) static SURFACE: Slot<Indexing> = Slot::new();

/// The pass as the Sources rows read it: the one running for the subject on screen, and otherwise
/// nothing — a pass over a subject the panel has left says nothing about these rows.
pub(crate) fn state(s: &App) -> &IndexState {
    own(s).unwrap_or(&IDLE_STATE)
}

/// The pass, when it is the on-screen subject's.
#[cfg(not(target_arch = "wasm32"))]
fn own(s: &App) -> Option<&IndexState> {
    let surface = s.kernel.slots.get(&SURFACE);
    (super::lesson::subject_directory(s).as_ref() == Some(&surface.subject)).then_some(&surface.state)
}

/// A browser build keeps no pass to compare with.
#[cfg(target_arch = "wasm32")]
fn own(s: &App) -> Option<&IndexState> {
    Some(&s.kernel.slots.get(&SURFACE).state)
}

/// Nothing running, for a host with no index or a panel on another subject.
const IDLE_STATE: IndexState = IndexState::Idle;

/// What `path`'s row says while the indexer is on it, another indexer holds it, or it has just
/// been handed to the index.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn row_stage(s: &App, path: &str) -> Option<RowStage> {
    let directory = super::lesson::subject_directory(s)?;
    // One tracked read: the row redraws when the pass, a landing or a marker moves the slot.
    let surface = s.kernel.slots.get(&SURFACE);
    let ours = surface.subject == directory;
    if ours && let Some(stage) = surface.state.stage(path) {
        return Some(stage);
    }
    // A file that just landed keeps saying so until the read that follows finds it in the index,
    // so the row goes from `Indexing…` to its pages without a flash of `not indexed`.
    let settling = ours && surface.settling.iter().any(|(settling, _)| settling == path);
    let indexed = super::materials::knowledge(s).is_some_and(|kb| kb.source_at(path).is_some());
    if settling && !indexed {
        return Some(RowStage::Indexing(String::new()));
    }
    // A file the tutor's own `learn_source_ingest` holds: `Indexing…` with no figure, because that
    // job reports to nobody in this window.
    surface
        .foreign
        .holds(&directory, path)
        .then(|| RowStage::Indexing(String::new()))
}

/// A browser build writes no index, so a landed file has nothing to wait for.
#[cfg(target_arch = "wasm32")]
pub(crate) fn row_stage(s: &App, path: &str) -> Option<RowStage> {
    own(s)?.stage(path)
}

/// Compare the folder with the index on the next poll rather than on the next second: what
/// *Add material* copied should start indexing in the frame that copied it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn soon(s: &mut App) {
    s.kernel.slots.get_mut(&SURFACE).scanned = 0.0;
}

/// A browser build has nothing to compare.
#[cfg(target_arch = "wasm32")]
pub(crate) fn soon(_s: &mut App) {}

/// How often a subject's folder is compared with its index, in seconds.
#[cfg(not(target_arch = "wasm32"))]
const SCAN_SECS: f64 = 1.0;

/// How long a landed file's row waits for the index read that follows it, in seconds.
#[cfg(not(target_arch = "wasm32"))]
const SETTLING_SECS: f64 = 10.0;

/// How long another indexer's marker counts, in milliseconds of wall time. `larry-mcp` takes its
/// marker away when its job ends, however it ends; one that outlives this belongs to a job that
/// died, so the file is this pass's to read again rather than nobody's forever.
#[cfg(not(target_arch = "wasm32"))]
const MARKER_AGE_MS: i64 = 2 * 60 * 60 * 1000;

/// The files another indexer is on: what `larry-mcp`'s `learn_source_ingest` writes while its job
/// runs (`crates/larry-mcp/src/source.rs::ingesting_marker`), one marker per file.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct Foreign {
    /// The subject whose `sources/.index/ingesting/` these markers were read from.
    subject: PathBuf,
    /// The file names a live marker covers, in the order the folder listed them.
    names: Vec<String>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Foreign {
    /// Whether `subject`'s file at `path` is being indexed by someone else right now.
    fn holds(&self, subject: &Path, path: &str) -> bool {
        self.subject.as_path() == subject && self.names.iter().any(|name| name == path)
    }
}

/// The markers `sources/.index/ingesting/` holds, minus the ones too old to be a job still running.
#[cfg(not(target_arch = "wasm32"))]
fn markers(sources: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(sources.join(".index").join("ingesting")) else {
        return Vec::new();
    };
    // The process's wall clock, as every other wall time in the app reads it (`clippy.toml` keeps
    // `SystemTime::now` out of feature and UI code).
    let now = opencode_platform::wall_ms();
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            // A marker with no mtime this process can read is a job that died mid-write: ignored,
            // like an old one, so a file is never held forever by a file nobody owns.
            let written = entry
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .and_then(|written| written.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|since| since.as_millis() as i64);
            // A write in the future (a clock that moved) is fresh, not ancient.
            written.is_some_and(|written| now - written < MARKER_AGE_MS)
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A file's identity for the indexer: how much it weighs and when it was written. `larry-kb`
/// records the byte count but not the mtime, so this is how a file that changed is told from one
/// that did not, within this run.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    bytes: u64,
    modified: u64,
}

#[cfg(not(target_arch = "wasm32"))]
impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_millis() as u64);
        Some(Self {
            bytes: meta.len(),
            modified,
        })
    }
}

/// One thing an indexing thread has to say, queued for the poll.
#[cfg(not(target_arch = "wasm32"))]
enum WorkerEvent {
    /// How far the worker is through its file.
    Progress { subject: PathBuf, source: String, percent: u8 },
    /// The index holds the file now.
    Landed { subject: PathBuf, source: String },
    /// The worker gave up, with the sentence the row shows.
    Stopped { subject: PathBuf, source: String, message: String },
}

/// The queue indexing threads land in: one process-wide, as the index read's is, because every
/// event names its subject and two sessions cannot mix.
#[cfg(not(target_arch = "wasm32"))]
fn events() -> &'static std::sync::Mutex<Vec<WorkerEvent>> {
    static EVENTS: std::sync::OnceLock<std::sync::Mutex<Vec<WorkerEvent>>> = std::sync::OnceLock::new();
    EVENTS.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// Hand the poll one thing a worker saw, and wake the window to drain it.
#[cfg(not(target_arch = "wasm32"))]
fn push(event: WorkerEvent) {
    if let Ok(mut queue) = events().lock() {
        queue.push(event);
    }
    super::viewer::wake();
}

/// The oldest event, taken off the queue.
#[cfg(not(target_arch = "wasm32"))]
fn take() -> Option<WorkerEvent> {
    let mut queue = events().lock().ok()?;
    (!queue.is_empty()).then(|| queue.remove(0))
}

/// A browser build has no index to write and no threads to write it on.
#[cfg(target_arch = "wasm32")]
pub(crate) fn poll(_s: &mut App, _directory: &std::path::Path) {}

/// Compare `sources/` with the index, once a second, and offer what it is missing.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn poll(s: &mut App, directory: &Path) {
    if !live() {
        return;
    }
    let clock = *s.clock;
    let scanned = s.kernel.slots.untracked(&SURFACE).scanned;
    if scanned > 0.0 && clock - scanned < SCAN_SECS {
        return;
    }
    {
        // A row that waited longer than this keeps saying nothing rather than `Indexing…`: the
        // index read has had its say either way.
        let surface = s.kernel.slots.get_mut(&SURFACE);
        surface.scanned = clock;
        surface.settling.retain(|(_, at)| clock - at < SETTLING_SECS);
    }
    // What another indexer holds is read whatever this pass is doing: a marker is the only word
    // the window gets from `learn_source_ingest`, and when one goes away that job's index is on
    // disk, so the read is asked for again.
    if released(s, directory) {
        super::materials::moved(s);
    }
    // One pass at a time, and never before the read that says what the index holds has landed.
    if s.kernel.slots.untracked(&SURFACE).state.busy() || !super::materials::settled(s) {
        return;
    }
    let pending = pending(s, directory);
    if pending.is_empty() {
        return;
    }
    let effects = {
        let surface = s.kernel.slots.get_mut(&SURFACE);
        // The pass is this subject's: its files are what the rows on screen can show.
        surface.subject = directory.to_path_buf();
        larry_lesson::indexing::step(&mut surface.state, IndexEvent::Wanted { pending })
    };
    run(s, directory, effects);
}

/// Read the other indexer's markers again, and say whether one went away since the last scan.
#[cfg(not(target_arch = "wasm32"))]
fn released(s: &mut App, directory: &Path) -> bool {
    let clock = *s.clock;
    let holding = markers(&directory.join("sources"));
    let surface = s.kernel.slots.get_mut(&SURFACE);
    // Only the same subject's markers can have gone: another subject's panel is another folder.
    let mut released: Vec<String> = Vec::new();
    if surface.foreign.subject.as_path() == directory {
        for name in &surface.foreign.names {
            if !holding.contains(name) {
                released.push(name.clone());
            }
        }
    }
    surface.foreign.subject = directory.to_path_buf();
    surface.foreign.names = holding;
    // The row keeps `Indexing…` until the read that follows sees what that job wrote, so it goes
    // to its pages rather than through a frame of `not indexed`.
    for name in &released {
        surface.settling.push((name.clone(), clock));
    }
    !released.is_empty()
}

/// A browser build has no worker to hear from.
#[cfg(target_arch = "wasm32")]
pub(crate) fn land(_s: &mut App) {}

/// Land what the workers finished, and start the next file they asked for: run every frame, ahead
/// of the once-a-second gate, so a pass that ends on an idle window shows at once.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn land(s: &mut App) {
    while let Some(event) = take() {
        let (subject, landed, event) = match event {
            WorkerEvent::Progress { subject, source, percent } => {
                (subject, None, IndexEvent::Progress { source, percent })
            }
            WorkerEvent::Landed { subject, source } => {
                (subject, Some(source.clone()), IndexEvent::Landed { source })
            }
            WorkerEvent::Stopped { subject, source, message } => {
                (subject, None, IndexEvent::Stopped { source, message })
            }
        };
        if subject != s.kernel.slots.untracked(&SURFACE).subject {
            // Another subject's pass, from before the panel moved: not this pass's events.
            continue;
        }
        if let Some(source) = landed {
            // The row keeps its words until the index read sees the file (`row_stage`).
            s.kernel.slots.get_mut(&SURFACE).settling.push((source, *s.clock));
        }
        let effects = {
            let surface = s.kernel.slots.get_mut(&SURFACE);
            larry_lesson::indexing::step(&mut surface.state, event)
        };
        run(s, &subject, effects);
    }
}

/// Run what the machine's step returned.
#[cfg(not(target_arch = "wasm32"))]
fn run(s: &mut App, subject: &Path, effects: IndexEffects) {
    if let Some(source) = effects.start {
        spawn(s, subject, source);
    }
    if effects.reread {
        // The index on disk moved: `materials` reads it again, so the row shows its pages, its
        // outline and the catalog in place of a percentage.
        super::materials::moved(s);
    }
    if effects.redraw {
        s.kernel.slots.touch(&super::lesson::SURFACE);
    }
}

/// The files in `sources/` the index does not hold: never indexed, changed since, or dropped in by
/// hand. `larry-kb` reads PDFs today (its `learn_source_ingest` says as much for the rest), so that
/// is what the scan offers; every offered file's stamp is remembered so it is not offered twice,
/// and a file another indexer holds is not offered at all while its marker stands.
#[cfg(not(target_arch = "wasm32"))]
fn pending(s: &mut App, directory: &Path) -> Vec<String> {
    let sources = directory.join("sources");
    let Ok(entries) = std::fs::read_dir(&sources) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut pending: Vec<(String, Stamp)> = Vec::new();
    for name in names {
        // Hidden entries are `.index/` and the like: the index's own furniture, never a material.
        let file = sources.join(&name);
        if name.starts_with('.') || !file.is_file() || !is_indexable(&name) {
            continue;
        }
        let Some(stamp) = Stamp::of(&file) else {
            continue;
        };
        // The index holds this file at this size: nothing to do. A size it does not match is a
        // file that changed under the index, and the hash compare in `ingest` settles that.
        let held = super::materials::knowledge(s)
            .and_then(|kb| kb.source_at(&name))
            .is_some_and(|source| source.bytes == stamp.bytes);
        if held {
            continue;
        }
        let surface = s.kernel.slots.untracked(&SURFACE);
        // The tutor's `learn_source_ingest` is on it: read it next time, not while that job runs.
        if surface.foreign.holds(directory, &name) {
            continue;
        }
        if surface.tried.get(&file) == Some(&stamp) {
            continue;
        }
        pending.push((name, stamp));
    }
    if !pending.is_empty() {
        let surface = s.kernel.slots.get_mut(&SURFACE);
        for (name, stamp) in &pending {
            surface.tried.insert(sources.join(name), *stamp);
        }
    }
    pending.into_iter().map(|(name, _)| name).collect()
}

/// Whether a file name is an indexable source format (`larry-kb` indexes PDF, Markdown, plain
/// text, LaTeX, and HTML).
#[cfg(not(target_arch = "wasm32"))]
fn is_indexable(name: &str) -> bool {
    const INDEXABLE: [&str; 6] = ["pdf", "md", "markdown", "txt", "tex", "html"];
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| INDEXABLE.iter().any(|k| ext.eq_ignore_ascii_case(k)))
}

/// Index `source` (relative to `sources/`) into `subject` on a thread of its own: the row shows a
/// percentage per phase, and one of two endings.
#[cfg(not(target_arch = "wasm32"))]
fn spawn(s: &mut App, subject: &Path, source: String) {
    // Someone else took it while it waited its turn: it is theirs, and this pass moves on without
    // a failure. The row says `Indexing…` from the marker, and the read that `Landed` asks for is
    // what shows the pages their job wrote.
    if markers(&subject.join("sources")).iter().any(|name| name == &source) {
        let effects = {
            let surface = s.kernel.slots.get_mut(&SURFACE);
            larry_lesson::indexing::step(
                &mut surface.state,
                IndexEvent::Landed {
                    source: source.clone(),
                },
            )
        };
        run(s, subject, effects);
        return;
    }
    let directory = subject.to_path_buf();
    let file = source.clone();
    let spawned = std::thread::Builder::new()
        .name(format!("larry-index-{file}"))
        .spawn({
            let directory = directory.clone();
            move || {
                // `larry-kb` fences PDFium itself; this catches everything else, because a thread
                // that stopped without an event would leave the pass at `Indexing… 42%` forever.
                let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    ingest(&directory, &file)
                }));
                push(match ended {
                    Ok(Ok(())) => WorkerEvent::Landed {
                        subject: directory,
                        source: file,
                    },
                    Ok(Err(message)) => WorkerEvent::Stopped {
                        subject: directory,
                        source: file,
                        message,
                    },
                    Err(_) => WorkerEvent::Stopped {
                        subject: directory,
                        source: file,
                        message: "the indexer stopped unexpectedly".to_owned(),
                    },
                });
            }
        });
    if spawned.is_err() {
        let effects = {
            let surface = s.kernel.slots.get_mut(&SURFACE);
            larry_lesson::indexing::step(
                &mut surface.state,
                IndexEvent::Stopped {
                    source,
                    message: "no thread to index on".to_owned(),
                },
            )
        };
        run(s, subject, effects);
    }
}

/// Read one file into the subject's index, reporting each phase as it starts. `larry-kb` writes
/// `sources/.index/` and the two files the panel shows beside the materials (`catalog.md`,
/// `index.md`); the title comes from the PDF's own, else the file name, and the licence is only
/// ever what the learner gives — the app claims none for a book it did not check.
#[cfg(not(target_arch = "wasm32"))]
fn ingest(subject: &Path, source: &str) -> Result<(), String> {
    let file = subject.join("sources").join(source);
    let models = crate::dirs::data().map(|d| d.join("models"));
    let mut kb = larry_kb::Kb::open(subject, models.as_deref()).map_err(|error| said(&error.to_string()))?;
    let options = larry_kb::kb::IngestOptions {
        now: larry_core::date::now_rfc3339(),
        // Figures are cropped when PDFium is around — the source viewer loads the pinned copy for
        // any app that has shown a PDF, and `larry-kb` skips the crops when it is not.
        crop_media: true,
        pdfium: None,
        license: "unspecified".to_owned(),
    };
    let mut reported = 0u8;
    let mut report = |line: &str| {
        let Some(percent) = larry_lesson::indexing::phase(line) else {
            return;
        };
        if percent <= reported {
            return;
        }
        reported = percent;
        push(WorkerEvent::Progress {
            subject: subject.to_path_buf(),
            source: source.to_owned(),
            percent,
        });
    };
    kb.ingest_with(&file, &options, &mut report)
        .map(|_| ())
        .map_err(|error| said(&error.to_string()))
}

/// One short line from an error, for a row 160 points wide.
#[cfg(not(target_arch = "wasm32"))]
fn said(error: &str) -> String {
    let line = error.lines().next().unwrap_or(error).trim();
    let short: String = line.chars().take(80).collect();
    if line.chars().count() > 80 {
        format!("{short}…")
    } else {
        short
    }
}

/// This run may write an index: a fixture, a story or a demo draws from its own data, and an index
/// there would be a `sources/.index/` nobody asked for (the ACP seam's own gate,
/// `servers::acp::live`). Neither does a headless render, which is nobody's window.
#[cfg(not(target_arch = "wasm32"))]
fn live() -> bool {
    crate::attended() && crate::arg("--fixture").is_none() && !crate::stories::demo::requested() && !storybook()
}

/// A storybook run (`--playground [NAME]`): Rune takes the flag for itself, so it is not among
/// `rune::extra_args` and [`crate::arg`] never sees it (`app.rs::realtime` reads `--realtime` the
/// same way). A story draws from the fixture, and the real materials behind it are not its to read.
#[cfg(not(target_arch = "wasm32"))]
fn storybook() -> bool {
    std::env::args().any(|argument| argument == "--playground")
}
