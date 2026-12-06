//! The subject knowledge base behind `learn_source_search` / `learn_source_ingest` and code mode's
//! `larry.kb`: one cache of open indexes, one registry of ingest jobs.
//!
//! Two things this module owns that the tools must not each do themselves:
//!
//! * **Opening.** [`larry_kb::Kb`] holds a `rusqlite::Connection`, which is `Send` but not `Sync`, so
//!   every handle lives behind `Arc<Mutex<…>>`. Searches open the index without creating it
//!   ([`larry_kb::Kb::open_existing`]): asking a question never writes into a subject's directory.
//! * **Jobs.** An ingest is minutes of CPU (174 s for a 875-page textbook), so it runs on its own
//!   thread and reports its phase through [`larry_kb::Kb::ingest_with`]. The tool returns a job id
//!   immediately and the model polls; nothing blocks the MCP loop.
//!
//! One process-wide [`sources`] serves both, because code mode's `KbProvider` is built without a
//! `Server` in hand (CODEMODE.md §11: the registry is a `OnceLock`, so a provider cannot borrow it).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use larry_codemode::{KbAnchor, KbHit, KbProvider};
use larry_kb::kb::IngestOptions;
use larry_kb::types::IngestReport;
use larry_kb::{AnchorStatus, Kb};

use crate::error::{Error, Result};

/// The knowledge bases open in this process, and the ingests running in it.
#[derive(Default)]
pub struct Sources {
    open: Mutex<BTreeMap<PathBuf, Arc<Mutex<Kb>>>>,
    jobs: Mutex<BTreeMap<String, Job>>,
}

/// One ingest, as the tool reports it.
#[derive(Clone, Debug)]
pub struct Job {
    /// What is being indexed.
    pub source: PathBuf,
    /// The subject it is indexed into.
    pub subject: PathBuf,
    /// The phase the ingest is in, or how it ended.
    pub stage: String,
    /// `running`, `done` or `failed`.
    pub state: String,
    /// Seconds since the job started.
    pub elapsed: f64,
    /// The report, once it finished.
    pub report: Option<Box<IngestReport>>,
    /// Why it failed.
    pub error: Option<String>,
}

/// The process-wide cache. Cheap to clone (it is an `Arc`), and one is enough: the key is the
/// subject directory, so two sessions on two subjects share nothing but the map.
pub fn sources() -> Arc<Sources> {
    static SOURCES: std::sync::OnceLock<Arc<Sources>> = std::sync::OnceLock::new();
    SOURCES.get_or_init(|| Arc::new(Sources::default())).clone()
}

/// The model cache the whole process shares: `LARRY_KB_MODELS` when the app sets it (the app data
/// dir), else the subject's own `sources/.index/models`.
fn model_cache(subject: &Path) -> Option<PathBuf> {
    std::env::var_os("LARRY_KB_MODELS").map(|dir| {
        let dir = PathBuf::from(dir);
        if dir.is_absolute() {
            dir
        } else {
            subject.join(dir)
        }
    })
}

impl Sources {
    /// The open index for `subject`, or `None` when nothing is indexed there yet.
    pub fn open(&self, subject: &Path) -> Result<Option<Arc<Mutex<Kb>>>> {
        let dir = subject.to_path_buf();
        if let Some(handle) = self.cached(&dir) {
            return Ok(Some(handle));
        }
        let Some(kb) = Kb::open_existing(&dir, model_cache(&dir).as_deref())
            .map_err(|error| Error::tool("learn_source_search", error))?
        else {
            return Ok(None);
        };
        let handle = Arc::new(Mutex::new(kb));
        if let Ok(mut open) = self.open.lock() {
            open.insert(dir, handle.clone());
        }
        Ok(Some(handle))
    }

    fn cached(&self, subject: &Path) -> Option<Arc<Mutex<Kb>>> {
        self.open.lock().ok()?.get(subject).cloned()
    }

    /// Forget a subject's handle, so the next search reads the index the ingest just wrote.
    fn forget(&self, subject: &Path) {
        if let Ok(mut open) = self.open.lock() {
            open.remove(subject);
        }
    }

    /// Start indexing `path` into `subject` on its own thread. Returns the job id.
    pub fn start(&self, subject: &Path, path: &Path, license: &str) -> Result<String> {
        if !path.is_file() {
            return Err(Error::new(format!(
                "learn_source_ingest: no file at {}",
                path.display()
            )));
        }
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if extension != "pdf" {
            return Err(Error::new(format!(
                "learn_source_ingest: `{}` is a `{extension}` file; this build indexes PDFs (EPUB, Markdown, plain \
                 text and HTML are specified in docs/larry/research/KNOWLEDGE_BASE.md §6, not implemented yet)",
                path.display()
            )));
        }
        let id = format!("job_{}", NEXT_JOB.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let job = Job {
            source: path.to_path_buf(),
            subject: subject.to_path_buf(),
            stage: "queued".to_string(),
            state: "running".to_string(),
            elapsed: 0.0,
            report: None,
            error: None,
        };
        {
            let mut jobs = self.jobs.lock().map_err(|_| Error::new("learn_source_ingest: job registry is poisoned"))?;
            jobs.retain(|_, old| old.state == "running");
            jobs.insert(id.clone(), job);
        }
        let subject_dir = subject.to_path_buf();
        let source = path.to_path_buf();
        let options = IngestOptions {
            now: larry_library::date::now_rfc3339(),
            crop_media: true,
            pdfium: pdfium_library(),
            license: license.to_string(),
        };
        let sources = sources();
        let worker = id.clone();
        std::thread::Builder::new()
            .name(format!("kb-ingest-{worker}"))
            .spawn(move || {
                let started = Instant::now();
                let run = || -> Result<IngestReport> {
                    let mut kb = Kb::open(&subject_dir, model_cache(&subject_dir).as_deref())
                        .map_err(|error| Error::tool("learn_source_ingest", error))?;
                    let mut stage = |line: &str| sources.set_stage(&worker, line, started);
                    kb.ingest_with(&source, &options, &mut stage)
                        .map_err(|error| Error::tool("learn_source_ingest", error))
                };
                sources.finish(&worker, run(), started);
            })
            .map_err(|error| Error::new(format!("learn_source_ingest: could not start a worker: {error}")))?;
        Ok(id)
    }

    fn set_stage(&self, id: &str, stage: &str, started: Instant) {
        if let Ok(mut jobs) = self.jobs.lock()
            && let Some(job) = jobs.get_mut(id)
        {
            job.stage = stage.to_string();
            job.elapsed = started.elapsed().as_secs_f64();
        }
    }

    fn finish(&self, id: &str, outcome: Result<IngestReport>, started: Instant) {
        let elapsed = started.elapsed().as_secs_f64();
        let mut indexed = None;
        if let Ok(mut jobs) = self.jobs.lock()
            && let Some(job) = jobs.get_mut(id)
        {
            indexed = Some(job.subject.clone());
            job.elapsed = elapsed;
            match outcome {
                Ok(report) => {
                    job.state = "done".to_string();
                    job.stage = if report.unchanged {
                        "already indexed: the file's hash matched".to_string()
                    } else {
                        format!("{} chunks in the index", report.chunks)
                    };
                    job.report = Some(Box::new(report));
                }
                Err(error) => {
                    job.state = "failed".to_string();
                    job.error = Some(error.to_string());
                }
            }
        }
        // The handle open before the ingest is a connection to the file as it was: drop it, so the
        // next search sees the chunks this job wrote.
        if let Some(subject) = indexed {
            self.forget(&subject);
        }
    }

    /// The job `id`, when this process knows it.
    pub fn job(&self, id: &str) -> Option<Job> {
        self.jobs.lock().ok()?.get(id).cloned()
    }

}

/// The PDFium library, from `PDFIUM_LIB_PATH` when the app manages the download itself, else the
/// pinned on-demand copy under the subject's `.index`.
fn pdfium_library() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PDFIUM_LIB_PATH") {
        return Some(PathBuf::from(path));
    }
    None
}

/// Names one job in this process; jobs are not persisted, so a counter is enough.
static NEXT_JOB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// [`KbProvider`] over a [`Sources`] cache: what code mode's `larry.kb.search` and
/// `larry.kb.anchors` call (CODEMODE.md §11).
pub struct KbSource {
    sources: Arc<Sources>,
}

impl KbSource {
    pub fn new(sources: Arc<Sources>) -> Self {
        Self { sources }
    }
}

impl KbProvider for KbSource {
    fn name(&self) -> &str {
        "larry-kb"
    }

    fn note(&self) -> Option<&str> {
        Some(
            "the subject's textbook index: larry.kb.search finds passages with page citations, \
             larry.kb.anchors finds what the book says about a subskill",
        )
    }

    fn search(&self, subject_dir: &Path, query: &str, k: usize, subskill: Option<&str>) -> Vec<KbHit> {
        // The `Kb` handle is behind a plain `Mutex`, and `Kb` is not re-entrant: the guard is scoped
        // to this block, so the `anchors` call below takes it fresh instead of deadlocking on it.
        let mut hits: Vec<KbHit> = {
            let Ok(Some(handle)) = self.sources.open(subject_dir) else {
                return Vec::new();
            };
            let Ok(kb) = handle.lock() else {
                return Vec::new();
            };
            match kb.search(query, k.max(1)) {
                Ok(hits) => hits
                    .into_iter()
                    .map(|hit| KbHit {
                        id: hit.chunk_id.clone(),
                        title: hit
                            .locator
                            .section
                            .last()
                            .cloned()
                            .unwrap_or_else(|| hit.locator.source.clone()),
                        snippet: hit.preview.clone(),
                        score: f64::from(hit.score),
                        link: location_link(&hit.locator.source, Some(&hit.chunk_id), &hit.locator),
                        source: hit.locator.source.clone(),
                        locator: hit.cite.clone(),
                        subskill: None,
                    })
                    .collect(),
                Err(_) => Vec::new(),
            }
        };
        if let Some(subskill) = subskill {
            let anchored = self.anchors(subject_dir, subskill, k);
            for anchor in anchored.into_iter().rev() {
                if !hits.iter().any(|hit| hit.locator == anchor.locator) {
                    hits.insert(
                        0,
                        KbHit {
                            id: format!("anchor:{}:{}", anchor.subskill, anchor.locator),
                            title: anchor.title.clone(),
                            snippet: anchor.snippet.clone(),
                            score: 1.0,
                            // The anchor carries its own link (built in `anchors`), so the
                            // hit that stands in for it points at the same place.
                            link: anchor.link.clone(),
                            source: anchor.source.clone(),
                            locator: anchor.locator.clone(),
                            subskill: Some(anchor.subskill.clone()),
                        },
                    );
                }
            }
            hits.truncate(k.max(1));
        }
        hits
    }

    fn anchors(&self, subject_dir: &Path, subskill: &str, k: usize) -> Vec<KbAnchor> {
        let Ok(Some(handle)) = self.sources.open(subject_dir) else {
            return Vec::new();
        };
        let Ok(kb) = handle.lock() else {
            return Vec::new();
        };
        let Ok(Some(target)) = kb.anchors_for(subskill) else {
            return Vec::new();
        };
        let mut anchors: Vec<KbAnchor> = target
            .anchors
            .iter()
            .filter(|anchor| anchor.status == AnchorStatus::Confirmed)
            .map(|anchor| KbAnchor {
                subskill: target.name.clone(),
                locator: locator_text(&anchor.locator),
                link: location_link(&anchor.locator.source, None, &anchor.locator),
                title: target.name.clone(),
                snippet: anchor.quote.clone(),
                source: anchor.locator.source.clone(),
            })
            .collect();
        if anchors.is_empty() {
            anchors = target
                .anchors
                .iter()
                .map(|anchor| KbAnchor {
                    subskill: target.name.clone(),
                    locator: locator_text(&anchor.locator),
                    link: location_link(&anchor.locator.source, None, &anchor.locator),
                    title: target.name.clone(),
                    snippet: anchor.quote.clone(),
                    source: anchor.locator.source.clone(),
                })
                .collect();
        }
        anchors.truncate(k.max(1));
        anchors
    }
}

/// The link a citation carries, so a place the tutor names is a place the learner can open:
/// `larry-src:<source>#chunk=…&page=278&sec=…` (`larry_library::SourceTarget`). `chunk` is the
/// passage's id where the result knows it; `page` is the first PDF page, because that is the page
/// the viewer turns to.
pub fn location_link(source: &str, chunk: Option<&str>, locator: &larry_kb::Locator) -> String {
    larry_library::SourceTarget {
        source: source.to_owned(),
        chunk: chunk.map(str::to_owned),
        page: locator.pdf_pages.first().copied(),
        section: locator
            .section
            .iter()
            .rev()
            .find(|part| part.chars().any(char::is_alphabetic))
            .cloned(),
    }
    .to_link()
}

/// `§3.6 The Chain Rule, p. 290` from a stored locator.
pub fn locator_text(locator: &larry_kb::Locator) -> String {
    let section = locator
        .section
        .iter()
        .rev()
        .find(|part| part.chars().any(char::is_alphabetic))
        .cloned()
        .unwrap_or_default();
    let page = locator.display_page().map(|page| format!(", p. {page}")).unwrap_or_default();
    if section.is_empty() {
        format!("{}{page}", locator.source)
    } else {
        format!("{section}{page}")
    }
}
