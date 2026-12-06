//! The façade: one handle that ingests, searches, opens locators and manages anchors.
//!
//! `larry-mcp` maps the methods onto `learn_source_*` tools; code mode binds the same methods as a
//! typed module.

use std::path::{Path, PathBuf};

use crate::align::{self, AnchorsFile, ProblemFile};
use crate::chunk::{self, Chunker};
use crate::embed::{Embedder, POTION_8M};
use crate::error::{Error, Result};
use crate::extract::PdfExtract;
use crate::layout::{self, Layout};
use crate::math;
use crate::media::Renderer;
use crate::store::{NewDocument, SearchMode, Store};
use crate::structure;
use crate::text;
use crate::types::{
    AnchorStatus, AnchorTarget, Chunk, Figure, Hit, IngestReport, Locator, SourceKind, SourceMeta,
};

/// What an ingest is allowed to do.
#[derive(Debug, Clone)]
pub struct IngestOptions {
    /// RFC 3339 timestamp for the records, supplied by the app (`AppEnv::now`).
    pub now: String,
    /// Render figure crops. Needs PDFium; skipped silently when it is not installed.
    pub crop_media: bool,
    /// Explicit PDFium library, when the app manages the download itself.
    pub pdfium: Option<PathBuf>,
    /// Licence to record for the source (`CC BY 4.0`).
    pub license: String,
}

impl Default for IngestOptions {
    fn default() -> Self {
        Self {
            now: String::new(),
            crop_media: false,
            pdfium: None,
            license: "unknown".to_string(),
        }
    }
}

/// One chunk opened for reading, with everything a lesson needs.
#[derive(Debug, Clone)]
pub struct Passage {
    /// The chunk itself.
    pub chunk: Chunk,
    /// `Calculus Vol 1 §3.6, p. 278`.
    pub cite: String,
    /// Figures on the chunk's pages.
    pub figures: Vec<Figure>,
    /// Chunk ids before and after, for paging.
    pub neighbours: Vec<String>,
    /// The source's title.
    pub source_title: String,
}

/// A subject's knowledge base.
pub struct Kb {
    layout: Layout,
    store: Store,
    embedder: Option<Embedder>,
    model: String,
}

impl Kb {
    /// Open (creating on first use) a subject's index. `model_cache` defaults to
    /// `<subject>/sources/.index/models`.
    pub fn open(subject: &Path, model_cache: Option<&Path>) -> Result<Self> {
        let layout = Layout::new(subject);
        layout.prepare()?;
        let store = Store::open(&layout.db(), POTION_8M.dim)?;
        let cache = model_cache.map_or_else(|| layout.model_cache(), Path::to_path_buf);
        let embedder = Embedder::open(&cache).ok();
        let model = if embedder.is_some() {
            POTION_8M.id.to_string()
        } else {
            "none (lexical only)".to_string()
        };
        Ok(Self {
            layout,
            store,
            embedder,
            model,
        })
    }

    /// Open a subject's index only when it already exists, read-only in effect: no directory is
    /// created and no schema is written, so a search never touches the subject's files.
    pub fn open_existing(subject: &Path, model_cache: Option<&Path>) -> Result<Option<Self>> {
        let layout = Layout::new(subject);
        let Some(store) = Store::open_existing(&layout.db(), POTION_8M.dim)? else {
            return Ok(None);
        };
        let cache = model_cache.map_or_else(|| layout.model_cache(), Path::to_path_buf);
        let embedder = Embedder::open(&cache).ok();
        let model = if embedder.is_some() {
            POTION_8M.id.to_string()
        } else {
            "none (lexical only)".to_string()
        };
        Ok(Some(Self {
            layout,
            store,
            embedder,
            model,
        }))
    }

    /// Open a subject's index without the embedding model: sources, chunks, figures, exercises and
    /// every locator, in milliseconds instead of a 30 MiB matrix.
    ///
    /// What a panel reads to list a subject's materials. [`Embedder::open`] verifies and loads
    /// `potion-base-8M` — downloading it on first use — and none of that is needed to read a table,
    /// so a caller that will not search asks for this: `has_dense` answers false, and `model` is
    /// whatever the index was written with.
    pub fn open_metadata_only(subject: &Path) -> Result<Option<Self>> {
        let layout = Layout::new(subject);
        let Some(store) = Store::open_existing(&layout.db(), POTION_8M.dim)? else {
            return Ok(None);
        };
        let model = store
            .meta("model")?
            .unwrap_or_else(|| "none (lexical only)".to_string());
        Ok(Some(Self {
            layout,
            store,
            embedder: None,
            model,
        }))
    }

    /// The on-disk layout.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The index itself.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The embedding model in use, for the record.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// Whether dense retrieval is available (the model loaded).
    pub fn has_dense(&self) -> bool {
        self.embedder.is_some()
    }

    /// Ingest one PDF, incrementally.
    pub fn ingest(&mut self, path: &Path, options: &IngestOptions) -> Result<IngestReport> {
        self.ingest_with(path, options, &mut |_| {})
    }

    /// [`Kb::ingest`], reporting each phase as it starts: what a tool shows while a textbook is
    /// indexed. The callback gets one line of human-readable progress per phase.
    pub fn ingest_with(
        &mut self,
        path: &Path,
        options: &IngestOptions,
        progress: &mut dyn FnMut(&str),
    ) -> Result<IngestReport> {
        progress("reading the file");
        let bytes = std::fs::read(path).map_err(|error| Error::io(path, error))?;
        let hash = blake3::hash(&bytes).to_hex().to_string();
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("source");
        let id = layout::slug(stem);
        let kind = SourceKind::of_path(path).unwrap_or(SourceKind::Pdf);
        let mut report = IngestReport {
            source: id.clone(),
            ..IngestReport::default()
        };
        if let Some(existing) = self.store.source(&id)?
            && existing.sha256 == hash
        {
            // A source indexed while the model could not load has chunks and no vectors. Now that it
            // has loaded, embed it: reporting the file unchanged forever left a library that had
            // every file it needed searching lexically.
            report.vectors_backfilled = self.backfill_vectors(&id, progress)?;
            report.unchanged = report.vectors_backfilled == 0;
            report.chunks = self.store.chunks_of(&id)?.len() as u32;
            report.db_bytes = self.store.db_bytes();
            if report.vectors_backfilled > 0 {
                let sources = self.store.sources()?;
                layout::write_catalog(&self.layout, &sources, &self.model)?;
            }
            return Ok(report);
        }

        // A PDF is extracted, its formula regions read and its figures cropped; every other kind is
        // read as text and heads straight for the same section tree, chunker and store.
        let (doc, title, folio_offset) = if kind.is_text() {
            Self::read_text(&bytes, path, &mut report, progress)?
        } else {
            self.read_pdf(&bytes, &id, options, &mut report, progress)?
        };

        progress(&format!(
            "chunking {} figures, {} exercises",
            doc.figures.len(),
            doc.exercises.len()
        ));
        let mut chunks = Chunker::default().build(&doc);
        align::link_figures(&mut chunks, &doc.figures, &format!("media/{id}"));
        chunk::stamp(&mut chunks, &id);
        // The gate's proof: re-read every math span of the chunks as they will be stored. A span
        // here that `quality` refuses is a bug in the replacement, not a tolerated fragment.
        for chunk in &chunks {
            for (_, latex) in math::spans_in(&chunk.text) {
                report.formulas_in_chunks += 1;
                if math::quality(&latex, &latex).is_err() {
                    report.formulas_in_chunks_bad += 1;
                }
            }
        }

        progress(&format!("embedding {} chunks", chunks.len()));
        let started = std::time::Instant::now();
        let vectors: Vec<(String, Vec<f32>)> = match &self.embedder {
            Some(embedder) => {
                let texts: Vec<String> = chunks.iter().map(|c| c.text.clone()).collect();
                embedder
                    .embed(&texts)
                    .into_iter()
                    .zip(&chunks)
                    .map(|(vector, chunk)| (chunk.id.clone(), vector))
                    .collect()
            }
            None => Vec::new(),
        };
        report.ms_embed = started.elapsed().as_millis();

        let title = title
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| pretty_title(stem));
        let meta = SourceMeta {
            id: id.clone(),
            title: title.clone(),
            short: layout::short_title(&title, 28),
            kind,
            path: path
                .file_name()
                .map_or_else(|| PathBuf::from(path), PathBuf::from),
            sha256: hash,
            bytes: bytes.len() as u64,
            pages: report.pages,
            license: options.license.clone(),
            indexed_at: options.now.clone(),
        };
        progress("writing the index");
        let started = std::time::Instant::now();
        self.store.remove_source(&id)?;
        self.store.write_document(NewDocument {
            meta: &meta,
            folio_offset,
            model: &self.model,
            chunks: &chunks,
            vectors: &vectors,
            figures: &doc.figures,
            exercises: &doc.exercises,
        })?;
        self.store.write_sections(&id, &doc.sections)?;
        self.store.set_meta("model", &self.model)?;
        self.store.set_meta("potion_dim", &POTION_8M.dim.to_string())?;
        report.ms_store = started.elapsed().as_millis();
        report.chunks = chunks.len() as u32;
        report.db_bytes = self.store.db_bytes();

        // `index.md` is the subject's map, so it is written from every source's stored sections: a
        // single ingest's own tree would wipe every other book's outline out of the file.
        let sources = self.store.sources()?;
        layout::write_catalog(&self.layout, &sources, &self.model)?;
        layout::write_index(&self.layout, &sources, &self.store.all_sections()?, &self.model)?;
        let provenance = serde_json::json!({
            "source": id,
            "sha256": meta.sha256,
            "pages": meta.pages,
            "extractor": if kind.is_text() { "text" } else { "pdf-inspector 1.27" },
            "model": self.model,
            "built_at": options.now,
        });
        align::atomic_write(
            &self.layout.provenance(),
            serde_json::to_string_pretty(&provenance).unwrap_or_default().as_bytes(),
        )?;
        Ok(report)
    }

    /// The PDF path: extraction, formula regions, structure, then figure crops.
    fn read_pdf(
        &self,
        bytes: &[u8],
        id: &str,
        options: &IngestOptions,
        report: &mut IngestReport,
        progress: &mut dyn FnMut(&str),
    ) -> Result<(structure::Doc, Option<String>, i32)> {
        progress(&format!(
            "extracting text from a {} MiB PDF",
            bytes.len() / 1048576
        ));
        let extract = PdfExtract::run(bytes)?;
        progress(&format!(
            "{} pages, {} ms of layout",
            extract.pages_count,
            extract.ms_markdown + extract.ms_items
        ));
        report.folio_offset = extract.folio_offset.unwrap_or(0);
        report.folio_votes = extract.folio_votes.clone();
        report.ms_extract = extract.ms_markdown + extract.ms_items;
        report.pages = extract.pages_count;
        progress("reading formula regions as LaTeX");
        let repair = math::repair(bytes, &extract)?;
        progress(&format!(
            "{} formulas in the Markdown of {} found, {} refused",
            repair.replaced,
            repair.spans.len(),
            repair.bad + repair.refused
        ));
        report.ms_math = repair.ms;
        report.formulas = repair.replaced as u32;
        report.formulas_rejected = repair.refused as u32;
        report.formulas_bad_latex = repair.bad as u32;
        report.formulas_unmatched = repair.unmatched as u32;
        report.math_reasons = math::reasons(&repair);
        report.math_samples = math::samples(&repair, 10);
        progress("building the section tree, figures and exercises");
        let mut doc = structure::build(id, &extract, repair.pages);
        report.figures = doc.figures.len() as u32;
        report.exercises = doc.exercises.len() as u32;
        report.answered = doc
            .exercises
            .iter()
            .filter(|exercise| exercise.answer.is_some())
            .count() as u32;
        if options.crop_media
            && let Some(renderer) = Renderer::open(options.pdfium.as_deref())?
        {
            report.crops = self.crop_figures(bytes, &extract, &mut doc.figures, &renderer)?;
        }
        Ok((doc, extract.title, extract.folio_offset.unwrap_or(0)))
    }

    /// The text path: the file as one page of Markdown, its own headings as the section tree.
    fn read_text(
        bytes: &[u8],
        path: &Path,
        report: &mut IngestReport,
        progress: &mut dyn FnMut(&str),
    ) -> Result<(structure::Doc, Option<String>, i32)> {
        progress("reading the file as text");
        let markdown = text::markdown_of(path, bytes)?;
        let doc = text::structure_of(&markdown);
        report.pages = 1;
        Ok((doc, text::title_of(&markdown), 0))
    }

    /// Embed a source an earlier run indexed without the model; 0 when there is nothing to do.
    fn backfill_vectors(&self, source: &str, progress: &mut dyn FnMut(&str)) -> Result<u32> {
        let Some(embedder) = &self.embedder else {
            return Ok(0);
        };
        let chunks = self.store.chunks_of(source)?;
        if chunks.is_empty() || self.store.vector_count(source)? > 0 {
            return Ok(0);
        }
        progress(&format!(
            "embedding {} chunks an earlier index left lexical",
            chunks.len()
        ));
        let texts: Vec<String> = chunks.iter().map(|chunk| chunk.text.clone()).collect();
        let vectors: Vec<(String, Vec<f32>)> = embedder
            .embed(&texts)
            .into_iter()
            .zip(&chunks)
            .map(|(vector, chunk)| (chunk.id.clone(), vector))
            .collect();
        self.store.write_vectors(&vectors)?;
        self.store.set_meta("model", &self.model)?;
        Ok(vectors.len() as u32)
    }

    /// Search the index. Hybrid when the model is loaded, lexical otherwise.
    pub fn search(&self, query: &str, k: usize) -> Result<Vec<Hit>> {
        self.search_mode(query, k, SearchMode::Hybrid)
    }

    /// Search with an explicit mode.
    pub fn search_mode(&self, query: &str, k: usize, mode: SearchMode) -> Result<Vec<Hit>> {
        let vector = match (&self.embedder, mode) {
            (Some(embedder), SearchMode::Dense | SearchMode::Hybrid) => {
                Some(embedder.embed_one(query))
            }
            _ => None,
        };
        self.store.search(query, vector.as_deref(), k, mode)
    }

    /// The citation for a chunk.
    pub fn cite(&self, chunk_id: &str) -> Result<String> {
        let chunk = self
            .store
            .chunk(chunk_id)?
            .ok_or_else(|| Error::NotFound(chunk_id.to_string()))?;
        let meta = self.store.source(&chunk.source)?;
        let short = meta.map(|m| m.short).unwrap_or_else(|| chunk.source.clone());
        let offset = self.store.folio_offset(&chunk.source)?;
        Ok(chunk.cite(&short, |page| (page as i32 + offset).max(1) as u32))
    }

    /// Open a chunk by id, with its figures and neighbours.
    pub fn open_locator(&self, chunk_id: &str) -> Result<Passage> {
        let chunk = self
            .store
            .chunk(chunk_id)?
            .ok_or_else(|| Error::NotFound(chunk_id.to_string()))?;
        let meta = self.store.source(&chunk.source)?;
        let short = meta
            .as_ref()
            .map(|m| m.short.clone())
            .unwrap_or_else(|| chunk.source.clone());
        let offset = self.store.folio_offset(&chunk.source)?;
        let folio = |page: u32| (page as i32 + offset).max(1) as u32;
        let cite = chunk.cite(&short, folio);
        let mut chunk = chunk;
        chunk.locator.pages = chunk.locator.pdf_pages.iter().map(|page| folio(*page)).collect();
        let from = chunk.locator.pdf_pages.first().copied().unwrap_or(0);
        let to = chunk.locator.pdf_pages.last().copied().unwrap_or(from);
        let figures = self.store.figures(&chunk.source, from, to)?;
        let mut neighbours = Vec::new();
        for page in [chunk.locator.pdf_pages.first().copied(), chunk.locator.pdf_pages.last().copied()]
            .into_iter()
            .flatten()
        {
            for other in self.store.chunks_on_page(&chunk.source, page)? {
                if other.id != chunk.id {
                    neighbours.push(other.id);
                }
            }
        }
        neighbours.sort();
        neighbours.dedup();
        Ok(Passage {
            chunk,
            cite,
            figures,
            neighbours,
            source_title: meta.map(|m| m.title).unwrap_or_default(),
        })
    }

    /// Every anchor target, confirmed first.
    pub fn anchors(&self) -> Result<Vec<AnchorTarget>> {
        self.store.anchors()
    }

    /// The anchors of one subskill or unit.
    pub fn anchors_for(&self, target_id: &str) -> Result<Option<AnchorTarget>> {
        Ok(self
            .store
            .anchors()?
            .into_iter()
            .find(|target| target.id == target_id))
    }

    /// Stage 1: propose anchors for a curriculum map, persist them, and return the document.
    pub fn propose_anchors(
        &mut self,
        curriculum_map: &str,
        now: &str,
        per_target: usize,
    ) -> Result<AnchorsFile> {
        let embedder = self
            .embedder
            .as_ref()
            .ok_or_else(|| Error::Model("no embedding model loaded".to_string()))?;
        let mut targets = align::parse_curriculum_map(curriculum_map);
        // Keep the agent's earlier judgements.
        let existing = self.store.anchors()?;
        for target in &mut targets {
            if let Some(previous) = existing
                .iter()
                .find(|candidate| candidate.id == target.id && candidate.kind == target.kind)
            {
                target.anchors = previous.anchors.clone();
            }
        }
        align::propose(&self.store, embedder, &mut targets, now, per_target)?;
        self.store.write_anchors(&targets)?;
        let file = AnchorsFile {
            version: 1,
            source_hash: align::fingerprint(&self.store)?,
            updated: now.to_string(),
            targets,
        };
        align::write_file(&self.layout.anchors(), &file)?;
        Ok(file)
    }

    /// Stage 2: record the agent's verdict on one anchor.
    pub fn judge_anchor(
        &mut self,
        target_id: &str,
        chunk_id: &str,
        status: AnchorStatus,
        reason: &str,
        now: &str,
    ) -> Result<AnchorTarget> {
        let mut target = self
            .anchors_for(target_id)?
            .ok_or_else(|| Error::NotFound(target_id.to_string()))?;
        if !align::judge(&mut target, chunk_id, status, reason, now) {
            return Err(Error::NotFound(chunk_id.to_string()));
        }
        self.store.write_anchors(std::slice::from_ref(&target))?;
        let file = AnchorsFile {
            version: 1,
            source_hash: align::fingerprint(&self.store)?,
            updated: now.to_string(),
            targets: self.store.anchors()?,
        };
        align::write_file(&self.layout.anchors(), &file)?;
        Ok(target)
    }

    /// The exercise bank: the book's answered exercises for one chapter, as problem files.
    pub fn write_exercise_bank(
        &self,
        source: &str,
        chapter: &str,
        objective_dir: &Path,
        subskills: &[String],
        now: &str,
    ) -> Result<usize> {
        let exercises = self.store.exercises(source, chapter)?;
        let locator = Locator {
            source: source.to_string(),
            pages: Vec::new(),
            pdf_pages: Vec::new(),
            section: Vec::new(),
        };
        align::write_problems(objective_dir, &locator, &exercises, subskills, now)
    }

    /// Every indexed source.
    pub fn sources(&self) -> Result<Vec<SourceMeta>> {
        self.store.sources()
    }

    /// The exercise bank, as files (for a caller that wants the records before writing).
    pub fn problems(&self, source: &str, chapter: &str, now: &str) -> Result<Vec<ProblemFile>> {
        let exercises = self.store.exercises(source, chapter)?;
        let mut out = Vec::new();
        for exercise in exercises {
            if let Some(answer) = &exercise.answer {
                out.push(ProblemFile {
                    version: 1,
                    id: exercise.id.clone(),
                    statement: exercise.statement.clone(),
                    solution: answer.clone(),
                    answer_source: exercise.answer_source.clone(),
                    source: Locator {
                        source: source.to_string(),
                        pages: Vec::new(),
                        pdf_pages: vec![exercise.page],
                        section: exercise.section.clone(),
                    },
                    subskills: Vec::new(),
                    outcome: "pending".to_string(),
                    created: now.to_string(),
                });
            }
        }
        Ok(out)
    }

    fn crop_figures(
        &self,
        bytes: &[u8],
        extract: &PdfExtract,
        figures: &mut [Figure],
        renderer: &Renderer,
    ) -> Result<u32> {
        let mut written = 0u32;
        for figure in figures.iter_mut() {
            let rect = figure_box(extract, figure);
            if rect[2] - rect[0] < 24.0 || rect[3] - rect[1] < 24.0 {
                continue;
            }
            // The figure's own id is unique; a caption number is not (the book repeats "Figure 3.12"
            // in its list of figures), and two crops must never overwrite each other.
            let file = format!("{}-{}.png", figure.page, figure.id);
            let target = self.layout.media_for(&figure.source).join(&file);
            renderer.crop_png(bytes, figure.page, rect, &target)?;
            figure.path = Some(PathBuf::from(&file));
            figure.bbox = rect;
            written += 1;
        }
        Ok(written)
    }
}

/// The box a figure occupies: the image runs above its caption, else the column strip above it.
fn figure_box(extract: &PdfExtract, figure: &Figure) -> [f32; 4] {
    let height = extract.height(figure.page);
    let caption_y = extract
        .items_on(figure.page)
        .find(|item| {
            figure
                .number
                .as_ref()
                .is_some_and(|number| item.text.contains(number) && item.text.contains("Figure"))
        })
        .map_or(120.0, |item| item.y);
    let mut images = extract.images_on(figure.page);
    images.retain(|image| image[1] > caption_y && image[1] - caption_y < 460.0);
    if !images.is_empty() {
        let margin = 6.0;
        let x1 = images.iter().map(|i| i[0]).fold(f32::MAX, f32::min).max(20.0);
        let x2 = images
            .iter()
            .map(|i| i[0] + i[2])
            .fold(f32::MIN, f32::max)
            .min(592.0);
        let top = images.iter().map(|i| i[1] + i[3]).fold(f32::MIN, f32::max);
        let bottom = images.iter().map(|i| i[1]).fold(f32::MAX, f32::min);
        return [
            x1 - margin,
            (height - top - margin).max(18.0),
            x2 + margin,
            (height - bottom + margin).clamp(20.0, height - 18.0),
        ];
    }
    [40.0, height - caption_y - 300.0, 572.0, height - caption_y - 4.0]
}

/// `Calculus_Volume_1` → `Calculus Volume 1`.
fn pretty_title(stem: &str) -> String {
    stem.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
