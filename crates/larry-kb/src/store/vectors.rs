//! The vectors table, on its own: one int8 row per chunk, and the count that says whether a source
//! still needs embedding.
//!
//! An ingest writes vectors inside `write_document`'s transaction. What lives here is the other
//! case: a source indexed while the model was missing has chunks and no vectors, and
//! [`crate::kb::Kb`] backfills them the first time the model loads.

use rusqlite::params;

use super::Store;
use crate::embed;
use crate::error::{Error, Result};

impl Store {
    /// How many of a source's chunks have a vector: 0 for an index built without the model.
    pub fn vector_count(&self, source: &str) -> Result<u32> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM vectors
                 WHERE chunk_id IN (SELECT id FROM chunks WHERE source_id = ?1)",
                params![source],
                |row| row.get::<_, i64>(0),
            )
            .map(|count| count as u32)
            .map_err(|error| Error::Sqlite(error.to_string()))
    }

    /// Store one vector per chunk, replacing any already there.
    pub fn write_vectors(&self, vectors: &[(String, Vec<f32>)]) -> Result<()> {
        let mut insert = self
            .conn
            .prepare(
                "INSERT OR REPLACE INTO vectors(chunk_id, dim, scale, data) VALUES (?1, ?2, ?3, ?4)",
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        for (id, vector) in vectors {
            let (scale, data) = embed::quantize(vector);
            let bytes: Vec<u8> = data.iter().map(|value| *value as u8).collect();
            insert
                .execute(params![id, self.dim as i64, f64::from(scale), bytes])
                .map_err(|error| Error::Sqlite(error.to_string()))?;
        }
        Ok(())
    }
}
