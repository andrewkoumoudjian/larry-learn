//! The index: one SQLite file per subject. FTS5 for BM25, int8 vectors for cosine, and reciprocal
//! rank fusion over both.
//!
//! Two callers share the file: an ingest rewrites a source, and every panel and tool reads it while
//! that happens. So every connection waits for a lock instead of failing on one
//! (`PRAGMA busy_timeout`), a read-only open never writes a byte, and a caller that only wants
//! sources and locators goes through [`crate::kb::Kb::open_metadata_only`] rather than opening the
//! embedding model to read a table.
//!
//! The anchors table is its own file (`store/anchors.rs`): it is the one half a *judgement* writes.

mod anchors;
mod vectors;

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::embed;
use crate::error::{Error, Result};
use crate::types::{
    Chunk, Exercise, Figure, Hit, Locator, Section, SourceKind, SourceMeta,
};

/// Which retrievers a query uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    /// BM25 only.
    Lexical,
    /// Cosine only.
    Dense,
    /// Both, fused with reciprocal rank fusion.
    Hybrid,
}

/// Everything one source writes in a single transaction.
pub struct NewDocument<'a> {
    /// The source's metadata row.
    pub meta: &'a SourceMeta,
    /// `folio - pdf_page`, for citations.
    pub folio_offset: i32,
    /// The embedding model id, recorded with the source.
    pub model: &'a str,
    /// The chunks.
    pub chunks: &'a [Chunk],
    /// One vector per chunk, same order.
    pub vectors: &'a [(String, Vec<f32>)],
    /// Figures with their captions.
    pub figures: &'a [Figure],
    /// Exercises with the book's answers.
    pub exercises: &'a [Exercise],
}

/// The knowledge base index.
pub struct Store {
    conn: Connection,
    path: PathBuf,
    dim: usize,
}

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA busy_timeout = 5000;
CREATE TABLE IF NOT EXISTS sources (
    id TEXT PRIMARY KEY, title TEXT, short TEXT, kind TEXT, path TEXT,
    sha256 TEXT, bytes INTEGER, pages INTEGER, license TEXT, indexed_at TEXT,
    folio_offset INTEGER, model TEXT
);
CREATE TABLE IF NOT EXISTS chunks (
    id TEXT PRIMARY KEY, source_id TEXT NOT NULL, ordinal INTEGER, page_start INTEGER,
    page_end INTEGER, section_path TEXT, headings TEXT, kind TEXT, text TEXT,
    tokens INTEGER, locator TEXT
);
CREATE INDEX IF NOT EXISTS chunks_source ON chunks(source_id);
CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(
    text, section_path, content='chunks', content_rowid='rowid', tokenize='porter unicode61'
);
CREATE TRIGGER IF NOT EXISTS chunks_ai AFTER INSERT ON chunks BEGIN
    INSERT INTO chunks_fts(rowid, text, section_path) VALUES (new.rowid, new.text, new.section_path);
END;
CREATE TRIGGER IF NOT EXISTS chunks_ad AFTER DELETE ON chunks BEGIN
    INSERT INTO chunks_fts(chunks_fts, rowid, text, section_path)
    VALUES ('delete', old.rowid, old.text, old.section_path);
END;
CREATE TABLE IF NOT EXISTS vectors (
    chunk_id TEXT PRIMARY KEY, dim INTEGER, scale REAL, data BLOB
);
CREATE TABLE IF NOT EXISTS figures (
    id TEXT PRIMARY KEY, source_id TEXT, page INTEGER, number TEXT, caption TEXT,
    path TEXT, bbox TEXT
);
CREATE TABLE IF NOT EXISTS exercises (
    id TEXT PRIMARY KEY, source_id TEXT, chapter TEXT, number TEXT, statement TEXT,
    answer TEXT, answer_source TEXT, page INTEGER, section TEXT
);
CREATE TABLE IF NOT EXISTS anchors (
    target_kind TEXT, target_id TEXT, target_name TEXT, chunk_id TEXT, score REAL,
    status TEXT, by_who TEXT, quote TEXT, reason TEXT, updated TEXT, locator TEXT,
    PRIMARY KEY (target_kind, target_id, chunk_id)
);
CREATE TABLE IF NOT EXISTS sections (
    source_id TEXT NOT NULL, ordinal INTEGER NOT NULL, level INTEGER, number TEXT,
    title TEXT, page INTEGER, path TEXT, PRIMARY KEY (source_id, ordinal)
);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);
"#;

/// How long a blocked writer or reader waits for another connection. An ingest holds the write lock
/// for a second or two on a whole textbook, and a panel reading sources must wait that out instead
/// of failing with `database is locked`.
const BUSY_TIMEOUT: &str = "PRAGMA busy_timeout = 5000;";

impl Store {
    /// Open (or create) an index at `path` for vectors of `dim` dimensions.
    pub fn open(path: &Path, dim: usize) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| Error::io(parent, error))?;
        }
        let conn = Connection::open(path).map_err(|error| Error::Sqlite(error.to_string()))?;
        conn.execute_batch(SCHEMA)
            .map_err(|error| Error::Sqlite(format!("schema: {error}")))?;
        let store = Self {
            conn,
            path: path.to_path_buf(),
            dim,
        };
        store.set_meta("schema_version", "1")?;
        Ok(store)
    }

    /// Open an index that already exists, without creating, migrating or writing it: what a search
    /// tool and a panel do, so asking a question never touches a subject's directory.
    ///
    /// Read-only, with one exception: SQLite recovers a write-ahead log by writing to it, so a
    /// database left with an unrecovered `-wal` (a crash mid-ingest) cannot be opened read-only at
    /// all. That one case falls back to a read-write handle rather than reporting no index; every
    /// statement here is a `SELECT`, so nothing is written through it.
    pub fn open_existing(path: &Path, dim: usize) -> Result<Option<Self>> {
        if !path.is_file() {
            return Ok(None);
        }
        let read_only = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
        let conn = match Connection::open_with_flags(path, read_only) {
            Ok(conn) => conn,
            Err(_) => Connection::open_with_flags(
                path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?,
        };
        conn.execute_batch(BUSY_TIMEOUT)
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        Ok(Some(Self {
            conn,
            path: path.to_path_buf(),
            dim,
        }))
    }

    /// The database file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Bytes on disk (the WAL included).
    pub fn db_bytes(&self) -> u64 {
        let mut total = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        for suffix in ["-wal", "-shm"] {
            let side = PathBuf::from(format!("{}{suffix}", self.path.display()));
            total += std::fs::metadata(side).map(|m| m.len()).unwrap_or(0);
        }
        total
    }

    /// Store a meta key.
    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO meta(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        Ok(())
    }

    /// Read a meta key.
    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        let value = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |row| {
                row.get::<_, String>(0)
            })
            .optional()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        Ok(value)
    }

    /// The stored metadata for a source.
    pub fn source(&self, id: &str) -> Result<Option<SourceMeta>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, title, short, kind, path, sha256, bytes, pages, license, indexed_at
                 FROM sources WHERE id = ?1",
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let meta = statement
            .query_row(params![id], |row| {
                let kind: String = row.get(3)?;
                Ok(SourceMeta {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    short: row.get(2)?,
                    kind: parse_kind(&kind),
                    path: PathBuf::from(row.get::<_, String>(4)?),
                    sha256: row.get(5)?,
                    bytes: row.get::<_, i64>(6)? as u64,
                    pages: row.get::<_, i64>(7)? as u32,
                    license: row.get(8)?,
                    indexed_at: row.get(9)?,
                })
            })
            .optional()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        Ok(meta)
    }

    /// Every indexed source, in id order.
    pub fn sources(&self) -> Result<Vec<SourceMeta>> {
        let ids: Vec<String> = {
            let mut statement = self
                .conn
                .prepare("SELECT id FROM sources ORDER BY id")
                .map_err(|error| Error::Sqlite(error.to_string()))?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|error| Error::Sqlite(error.to_string()))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|error| Error::Sqlite(error.to_string()))?
        };
        let mut out = Vec::new();
        for id in ids {
            if let Some(meta) = self.source(&id)? {
                out.push(meta);
            }
        }
        Ok(out)
    }

    /// The folio offset a source was indexed with.
    pub fn folio_offset(&self, source: &str) -> Result<i32> {
        let offset: Option<i64> = self
            .conn
            .query_row(
                "SELECT folio_offset FROM sources WHERE id = ?1",
                params![source],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        Ok(offset.unwrap_or(0) as i32)
    }

    /// Drop a source and everything derived from it, keeping other sources' vectors.
    pub fn remove_source(&mut self, id: &str) -> Result<()> {
        let transaction = self
            .conn
            .transaction()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        for sql in [
            "DELETE FROM vectors WHERE chunk_id IN (SELECT id FROM chunks WHERE source_id = ?1)",
            "DELETE FROM chunks WHERE source_id = ?1",
            "DELETE FROM figures WHERE source_id = ?1",
            "DELETE FROM exercises WHERE source_id = ?1",
            "DELETE FROM sections WHERE source_id = ?1",
            "DELETE FROM sources WHERE id = ?1",
        ] {
            transaction
                .execute(sql, params![id])
                .map_err(|error| Error::Sqlite(error.to_string()))?;
        }
        transaction
            .commit()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        Ok(())
    }

    /// Write one source: metadata, chunks, their vectors, figures, exercises. Idempotent per source.
    pub fn write_document(&mut self, document: NewDocument<'_>) -> Result<()> {
        let NewDocument {
            meta,
            folio_offset,
            model,
            chunks,
            vectors,
            figures,
            exercises,
        } = document;
        let transaction = self
            .conn
            .transaction()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        transaction
            .execute(
                "INSERT INTO sources(id, title, short, kind, path, sha256, bytes, pages, license,
                                     indexed_at, folio_offset, model)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET title = excluded.title, short = excluded.short,
                     kind = excluded.kind, path = excluded.path, sha256 = excluded.sha256,
                     bytes = excluded.bytes, pages = excluded.pages, license = excluded.license,
                     indexed_at = excluded.indexed_at, folio_offset = excluded.folio_offset,
                     model = excluded.model",
                params![
                    meta.id,
                    meta.title,
                    meta.short,
                    meta.kind.as_str(),
                    meta.path.to_string_lossy(),
                    meta.sha256,
                    meta.bytes as i64,
                    meta.pages as i64,
                    meta.license,
                    meta.indexed_at,
                    folio_offset,
                    model,
                ],
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        {
            let mut insert = transaction
                .prepare(
                    "INSERT OR REPLACE INTO chunks(id, source_id, ordinal, page_start, page_end,
                        section_path, headings, kind, text, tokens, locator)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                )
                .map_err(|error| Error::Sqlite(error.to_string()))?;
            for chunk in chunks {
                let locator = serde_json::to_string(&chunk.locator)
                    .map_err(|error| Error::Sqlite(error.to_string()))?;
                insert
                    .execute(params![
                        chunk.id,
                        chunk.source,
                        chunk.ordinal as i64,
                        chunk.locator.pdf_pages.first().copied().unwrap_or(0) as i64,
                        chunk.locator.pdf_pages.last().copied().unwrap_or(0) as i64,
                        chunk.locator.section.join(" › "),
                        chunk.locator.section.last().cloned().unwrap_or_default(),
                        chunk.kind,
                        chunk.text,
                        chunk.tokens as i64,
                        locator,
                    ])
                    .map_err(|error| Error::Sqlite(error.to_string()))?;
            }
        }
        {
            let mut insert = transaction
                .prepare("INSERT OR REPLACE INTO vectors(chunk_id, dim, scale, data) VALUES (?1, ?2, ?3, ?4)")
                .map_err(|error| Error::Sqlite(error.to_string()))?;
            for (id, vector) in vectors {
                let (scale, data) = embed::quantize(vector);
                let bytes: Vec<u8> = data.iter().map(|v| *v as u8).collect();
                insert
                    .execute(params![id, self.dim as i64, f64::from(scale), bytes])
                    .map_err(|error| Error::Sqlite(error.to_string()))?;
            }
        }
        for figure in figures {
            transaction
                .execute(
                    "INSERT OR REPLACE INTO figures(id, source_id, page, number, caption, path, bbox)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        figure.id,
                        figure.source,
                        figure.page as i64,
                        figure.number,
                        figure.caption,
                        figure.path.as_ref().map(|p| p.to_string_lossy().to_string()),
                        serde_json::to_string(&figure.bbox).unwrap_or_default(),
                    ],
                )
                .map_err(|error| Error::Sqlite(error.to_string()))?;
        }
        for exercise in exercises {
            transaction
                .execute(
                    "INSERT OR REPLACE INTO exercises(id, source_id, chapter, number, statement,
                        answer, answer_source, page, section)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        exercise.id,
                        exercise.source,
                        exercise.chapter,
                        exercise.number,
                        exercise.statement,
                        exercise.answer,
                        exercise.answer_source,
                        exercise.page as i64,
                        exercise.section.join(" › "),
                    ],
                )
                .map_err(|error| Error::Sqlite(error.to_string()))?;
        }
        transaction
            .commit()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        Ok(())
    }

    /// Replace one source's section tree: the raw material of `index.md`, which lists every
    /// source's, not only the one just ingested.
    pub fn write_sections(&mut self, source: &str, sections: &[Section]) -> Result<()> {
        let transaction = self
            .conn
            .transaction()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        transaction
            .execute("DELETE FROM sections WHERE source_id = ?1", params![source])
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        {
            let mut insert = transaction
                .prepare(
                    "INSERT OR REPLACE INTO sections(source_id, ordinal, level, number, title, page,
                        path)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )
                .map_err(|error| Error::Sqlite(error.to_string()))?;
            for (ordinal, section) in sections.iter().enumerate() {
                // JSON, not a joined string: a heading is free text and the separator would be a
                // guess about what a title may contain.
                let path = serde_json::to_string(&section.path).unwrap_or_default();
                insert
                    .execute(params![
                        source,
                        ordinal as i64,
                        i64::from(section.level),
                        section.number,
                        section.title,
                        section.page as i64,
                        path,
                    ])
                    .map_err(|error| Error::Sqlite(error.to_string()))?;
            }
        }
        transaction
            .commit()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        Ok(())
    }

    /// Every source's stored section tree, in id order.
    pub fn all_sections(&self) -> Result<Vec<(String, Vec<Section>)>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT source_id, level, number, title, page, path FROM sections
                 ORDER BY source_id, ordinal",
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let rows = statement
            .query_map([], |row| {
                let path: String = row.get(5)?;
                Ok((
                    row.get::<_, String>(0)?,
                    Section {
                        level: row.get::<_, i64>(1)? as u8,
                        number: row.get(2)?,
                        title: row.get(3)?,
                        page: row.get::<_, i64>(4)? as u32,
                        path: serde_json::from_str(&path).unwrap_or_default(),
                    },
                ))
            })
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let mut out: Vec<(String, Vec<Section>)> = Vec::new();
        for row in rows {
            let (id, section) = row.map_err(|error| Error::Sqlite(error.to_string()))?;
            match out.iter_mut().find(|(known, _)| *known == id) {
                Some((_, sections)) => sections.push(section),
                None => out.push((id, vec![section])),
            }
        }
        Ok(out)
    }

    /// Every chunk of one source, in reading order: what a backfill embeds.
    pub fn chunks_of(&self, source: &str) -> Result<Vec<Chunk>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, source_id, ordinal, kind, text, tokens, locator FROM chunks
                 WHERE source_id = ?1 ORDER BY ordinal",
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let rows = statement
            .query_map(params![source], row_to_chunk)
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| Error::Sqlite(error.to_string()))
    }

    /// Counts: chunks, vectors, figures.
    pub fn counts(&self) -> Result<(u32, u32, u32)> {
        let count = |table: &str| -> Result<u32> {
            let sql = format!("SELECT COUNT(*) FROM {table}");
            self.conn
                .query_row(&sql, [], |row| row.get::<_, i64>(0))
                .map(|n| n as u32)
                .map_err(|error| Error::Sqlite(error.to_string()))
        };
        Ok((count("chunks")?, count("vectors")?, count("figures")?))
    }

    /// One chunk by id.
    pub fn chunk(&self, id: &str) -> Result<Option<Chunk>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, source_id, ordinal, kind, text, tokens, locator FROM chunks WHERE id = ?1",
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let chunk = statement
            .query_row(params![id], row_to_chunk)
            .optional()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        Ok(chunk)
    }

    /// Chunks of a source that touch a PDF page, in order.
    pub fn chunks_on_page(&self, source: &str, page: u32) -> Result<Vec<Chunk>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, source_id, ordinal, kind, text, tokens, locator FROM chunks
                 WHERE source_id = ?1 AND page_start <= ?2 AND page_end >= ?2 ORDER BY ordinal",
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let rows = statement
            .query_map(params![source, page as i64], row_to_chunk)
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| Error::Sqlite(error.to_string()))
    }

    /// Figures of a source whose page falls in the given range.
    pub fn figures(&self, source: &str, from: u32, to: u32) -> Result<Vec<Figure>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, source_id, page, number, caption, path FROM figures
                 WHERE source_id = ?1 AND page >= ?2 AND page <= ?3 ORDER BY page, id",
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let rows = statement
            .query_map(params![source, from as i64, to as i64], |row| {
                let path: Option<String> = row.get(5)?;
                Ok(Figure {
                    id: row.get(0)?,
                    source: row.get(1)?,
                    page: row.get::<_, i64>(2)? as u32,
                    number: row.get(3)?,
                    caption: row.get(4)?,
                    path: path.map(PathBuf::from),
                    bbox: [0.0; 4],
                })
            })
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| Error::Sqlite(error.to_string()))
    }

    /// Exercises attached to a subskill, through the anchor's chunk range is not attempted in the
    /// spike: exercises come from their section, so callers pass a source and chapter.
    pub fn exercises(&self, source: &str, chapter: &str) -> Result<Vec<Exercise>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, source_id, chapter, number, statement, answer, answer_source, page, section
                 FROM exercises WHERE source_id = ?1 AND chapter = ?2 ORDER BY page, CAST(number AS INTEGER)",
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let rows = statement
            .query_map(params![source, chapter], |row| {
                let section: String = row.get(8)?;
                Ok(Exercise {
                    id: row.get(0)?,
                    source: row.get(1)?,
                    chapter: row.get(2)?,
                    number: row.get(3)?,
                    statement: row.get(4)?,
                    answer: row.get(5)?,
                    answer_source: row.get(6)?,
                    page: row.get::<_, i64>(7)? as u32,
                    section: section.split(" › ").map(str::to_string).collect(),
                })
            })
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| Error::Sqlite(error.to_string()))
    }

    /// BM25 hits, best first. `k` caps the list.
    pub fn bm25(&self, query: &str, k: usize) -> Result<Vec<(String, f32)>> {
        let Some(match_expression) = fts_query(query) else {
            return Ok(Vec::new());
        };
        let mut statement = self
            .conn
            .prepare(
                "SELECT c.id, bm25(chunks_fts, 1.0, 2.0) AS rank
                 FROM chunks_fts JOIN chunks c ON c.rowid = chunks_fts.rowid
                 WHERE chunks_fts MATCH ?1 ORDER BY rank LIMIT ?2",
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let rows = statement
            .query_map(params![match_expression, k as i64], |row| {
                Ok((row.get::<_, String>(0)?, -(row.get::<_, f64>(1)? as f32)))
            })
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| Error::Sqlite(error.to_string()))
    }

    /// Cosine hits over every stored vector, best first.
    pub fn dense(&self, vector: &[f32], k: usize) -> Result<Vec<(String, f32)>> {
        let mut statement = self
            .conn
            .prepare("SELECT chunk_id, scale, data FROM vectors")
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, f64>(1)? as f32,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            })
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let mut scored: Vec<(String, f32)> = Vec::new();
        for row in rows {
            let (id, scale, bytes) = row.map_err(|error| Error::Sqlite(error.to_string()))?;
            let data: Vec<i8> = bytes.iter().map(|b| *b as i8).collect();
            let stored = embed::dequantize(scale, &data);
            if stored.len() != vector.len() {
                continue;
            }
            scored.push((id, embed::dot(vector, &stored)));
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        scored.truncate(k);
        Ok(scored)
    }

    /// Hybrid search: RRF over the BM25 list and the cosine list.
    pub fn search(
        &self,
        query: &str,
        query_vector: Option<&[f32]>,
        k: usize,
        mode: SearchMode,
    ) -> Result<Vec<Hit>> {
        let depth = (k * 10).max(50);
        let lexical = match mode {
            SearchMode::Dense => Vec::new(),
            _ => self.bm25(query, depth)?,
        };
        let dense = match (mode, query_vector) {
            (SearchMode::Lexical, _) => Vec::new(),
            (_, Some(vector)) => self.dense(vector, depth)?,
            (_, None) => Vec::new(),
        };
        let fused = fuse(&lexical, &dense, k);
        let mut hits = Vec::new();
        for (id, score) in fused {
            if let Some(chunk) = self.chunk(&id)? {
                let meta = self.source(&chunk.source)?;
                let short = meta
                    .as_ref()
                    .map(|m| m.short.clone())
                    .unwrap_or_else(|| chunk.source.clone());
                let offset = self.folio_offset(&chunk.source)?;
                let folio = |page: u32| (page as i32 + offset).max(1) as u32;
                let mut locator = chunk.locator.clone();
                locator.pages = locator.pdf_pages.iter().map(|page| folio(*page)).collect();
                hits.push(Hit {
                    cite: chunk.cite(&short, folio),
                    chunk_id: chunk.id.clone(),
                    score,
                    locator,
                    preview: preview(&chunk.text, 240),
                });
            }
        }
        Ok(hits)
    }
}

fn row_to_chunk(row: &rusqlite::Row<'_>) -> rusqlite::Result<Chunk> {
    let text: String = row.get(4)?;
    let locator: String = row.get(6)?;
    let locator: Locator = serde_json::from_str(&locator).unwrap_or(Locator {
        source: row.get::<_, String>(1).unwrap_or_default(),
        pages: Vec::new(),
        pdf_pages: Vec::new(),
        section: Vec::new(),
    });
    Ok(Chunk {
        id: row.get(0)?,
        source: row.get(1)?,
        ordinal: row.get::<_, i64>(2)? as u32,
        kind: row.get(3)?,
        tokens: row.get::<_, i64>(5)? as u32,
        text,
        locator,
    })
}

fn parse_kind(text: &str) -> SourceKind {
    match text {
        "pdf" => SourceKind::Pdf,
        "epub" => SourceKind::Epub,
        "markdown" => SourceKind::Markdown,
        "html" => SourceKind::Html,
        _ => SourceKind::Text,
    }
}

/// A query for FTS5: every alphanumeric run, OR-ed, so a natural-language question still matches.
fn fts_query(query: &str) -> Option<String> {
    let mut terms: Vec<String> = Vec::new();
    for word in query.split(|c: char| !c.is_alphanumeric()) {
        if word.len() >= 2 {
            terms.push(format!("\"{}\"", word.to_ascii_lowercase()));
        }
    }
    if terms.is_empty() {
        return None;
    }
    Some(terms.join(" OR "))
}

/// Reciprocal rank fusion, `k = 60`, over the two ranked lists.
fn fuse(lexical: &[(String, f32)], dense: &[(String, f32)], k: usize) -> Vec<(String, f32)> {
    const RRF_K: f32 = 60.0;
    let mut scores: Vec<(String, f32)> = Vec::new();
    for (rank, (id, _)) in lexical.iter().enumerate() {
        add(&mut scores, id, 1.0 / (RRF_K + rank as f32 + 1.0));
    }
    for (rank, (id, _)) in dense.iter().enumerate() {
        add(&mut scores, id, 1.0 / (RRF_K + rank as f32 + 1.0));
    }
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));
    scores.truncate(k);
    scores
}

fn add(scores: &mut Vec<(String, f32)>, id: &str, value: f32) {
    match scores.iter_mut().find(|(existing, _)| existing == id) {
        Some((_, score)) => *score += value,
        None => scores.push((id.to_string(), value)),
    }
}

fn preview(text: &str, characters: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= characters {
        return flat;
    }
    let cut: String = flat.chars().take(characters).collect();
    format!("{cut}…")
}
