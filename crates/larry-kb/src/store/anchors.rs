//! The anchors table: what the indexer proposed for a curriculum target and what the agent has
//! confirmed, rejected or marked stale.
//!
//! Anchors are their own half of the store because they are the only rows a *judgement* writes:
//! everything else here is what an extraction produced. They live in `store/anchors.rs` so the
//! source, chunk and search halves of [`Store`] stay one readable file each.

use rusqlite::params;

use super::Store;
use crate::error::{Error, Result};
use crate::types::{Anchor, AnchorStatus, AnchorTarget, Locator};

impl Store {
    /// Replace every anchor of one target.
    pub fn write_anchors(&mut self, targets: &[AnchorTarget]) -> Result<()> {
        let transaction = self
            .conn
            .transaction()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        for target in targets {
            transaction
                .execute(
                    "DELETE FROM anchors WHERE target_kind = ?1 AND target_id = ?2",
                    params![target.kind, target.id],
                )
                .map_err(|error| Error::Sqlite(error.to_string()))?;
            for anchor in &target.anchors {
                transaction
                    .execute(
                        "INSERT OR REPLACE INTO anchors(target_kind, target_id, target_name,
                            chunk_id, score, status, by_who, quote, reason, updated, locator)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                        params![
                            target.kind,
                            target.id,
                            target.name,
                            anchor.chunk,
                            f64::from(anchor.score),
                            anchor.status.as_str(),
                            anchor.by,
                            anchor.quote,
                            anchor.reason,
                            anchor.updated,
                            serde_json::to_string(&anchor.locator).unwrap_or_default(),
                        ],
                    )
                    .map_err(|error| Error::Sqlite(error.to_string()))?;
            }
        }
        transaction
            .commit()
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        Ok(())
    }

    /// Every target with its anchors, confirmed first.
    pub fn anchors(&self) -> Result<Vec<AnchorTarget>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT target_kind, target_id, target_name, chunk_id, score, status, by_who,
                        quote, reason, updated, locator
                 FROM anchors ORDER BY target_kind, target_id, status, score DESC",
            )
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, f64>(4)? as f32,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                ))
            })
            .map_err(|error| Error::Sqlite(error.to_string()))?;
        let mut targets: Vec<AnchorTarget> = Vec::new();
        for row in rows {
            let (
                kind,
                id,
                name,
                chunk,
                score,
                status,
                by,
                quote,
                reason,
                updated,
                locator,
            ) = row.map_err(|error| Error::Sqlite(error.to_string()))?;
            let locator: Locator = serde_json::from_str(&locator)
                .map_err(|error| Error::Sqlite(error.to_string()))?;
            let anchor = Anchor {
                chunk,
                locator,
                score,
                status: AnchorStatus::parse(&status).unwrap_or(AnchorStatus::Proposed),
                by,
                quote,
                reason,
                updated,
            };
            match targets
                .iter_mut()
                .find(|target| target.kind == kind && target.id == id)
            {
                Some(target) => target.anchors.push(anchor),
                None => targets.push(AnchorTarget {
                    kind,
                    id,
                    name,
                    outcome: String::new(),
                    anchors: vec![anchor],
                }),
            }
        }
        for target in &mut targets {
            target
                .anchors
                .sort_by_key(|a| (a.status != AnchorStatus::Confirmed, -(a.score * 1000.0) as i32));
        }
        Ok(targets)
    }
}
