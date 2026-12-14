//! What has been ingested into this server directly.
//!
//! # Why this exists at all when `game.bundles` does
//!
//! `game.bundles` has a row per bundle and 285 of them. It is the wrong place
//! for this one question -- *what has reached this server that the workstation
//! does not know about* -- because `game` is the schema a rebuild replaces
//! wholesale with a copy of the workstation's SQLite. A bundle ingested on the
//! server is, by definition, exactly what that copy is missing.
//!
//! Measured on eqldb-dev on 4 September, an hour after the worker had ingested
//! one contributor there:
//!
//! ```text
//! SMALLER bundles    286 live,    285 incoming  (1 fewer)
//! ```
//!
//! and the rebuild that followed deleted that row. The shrink guard noticed
//! only because `bundles` gains a row per ingest; `drops` came back with an
//! identical count, because an ingest *replaces* -- 2,706 rows substituted for
//! 2,706 different ones is invisible to a row count.
//!
//! So the record lives in `site`, which a rebuild re-lays *over* `game` rather
//! than the other way round. Same move as the editorial marks, for the same
//! reason.
//!
//! # It guards nothing
//!
//! Deliberately. Nothing reads this to decide whether to proceed, and a row is
//! written only after an ingest has already succeeded. A log that can fail a
//! deploy is a log people learn to route around, and a log whose absence means
//! "it did not happen" is a claim it cannot support -- the write can fail on
//! its own.

use crate::db_params as params;
use crate::store::db::Optional as _;
use anyhow::Result;

use super::Site;

/// One ingest, as it happened.
#[derive(Debug, Clone)]
pub struct Ingested {
    pub bundle_id: String,
    pub contributor: String,
    /// What the bundle was complete *for*, or empty for all of a
    /// contributor. Nothing sets this yet.
    pub scope: String,
    pub generator: String,
    pub generated_at: i64,
    pub ingested_at: i64,
    /// `worker` for a log parsed here, `api` for a bundle posted here.
    pub arrived_by: String,
    /// The ingest's own summary line, so a row says what it did.
    pub summary: String,
}

impl Site {
    /// Record one. Append-only: re-ingesting the same bundle is an ordinary
    /// thing to do and each occurrence is its own fact, so `bundle_id` is not
    /// unique and nothing here updates a previous row.
    pub fn record_ingest(&self, e: &Ingested) -> Result<()> {
        self.conn.execute(
            "INSERT INTO ingest_log
             (bundle_id, contributor, scope, generator, generated_at,
              ingested_at, arrived_by, summary)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
            &params![
                e.bundle_id,
                e.contributor,
                e.scope,
                e.generator,
                e.generated_at,
                e.ingested_at,
                e.arrived_by,
                e.summary
            ],
        )?;
        Ok(())
    }

    /// The most recent first, capped. For `--content` and for answering
    /// "did that land".
    pub fn ingests(&self, limit: i64) -> Result<Vec<Ingested>> {
        // The tiebreaker is `bundle_id`, not `rowid`. `rowid` is a SQLite
        // implicit column with no PostgreSQL equivalent: the first version of
        // this passed every test in this file and failed on the server with
        // `column "rowid" does not exist`, because the tests here run on
        // SQLite and `--content` runs on Postgres. Two ingests can share a
        // second, so the tiebreaker has to be a real column both engines have.
        let mut stmt = self.conn.prepare(
            "SELECT bundle_id, contributor, scope, generator, generated_at,
                    ingested_at, arrived_by, summary
             FROM ingest_log
             ORDER BY ingested_at DESC, bundle_id DESC LIMIT $1",
        )?;
        let v = stmt
            .query_map(&params![limit], |r| {
                Ok(Ingested {
                    bundle_id: r.get(0)?,
                    contributor: r.get(1)?,
                    scope: r.get(2)?,
                    generator: r.get(3)?,
                    generated_at: r.get(4)?,
                    ingested_at: r.get(5)?,
                    arrived_by: r.get(6)?,
                    summary: r.get(7)?,
                })
            })?
            .collect::<crate::store::db::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// How many, and when the last one was. For a one-line report.
    pub fn ingest_summary(&self) -> Result<(i64, i64)> {
        Ok(self
            .conn
            .query_row(
                "SELECT COUNT(*), COALESCE(MAX(ingested_at), 0) FROM ingest_log",
                &[],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or((0, 0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(id: &str, who: &str, at: i64) -> Ingested {
        Ingested {
            bundle_id: id.into(),
            contributor: who.into(),
            scope: String::new(),
            generator: "eqldb-export 0.16.0".into(),
            generated_at: at - 1,
            ingested_at: at,
            arrived_by: "worker".into(),
            summary: "2706 drops".into(),
        }
    }

    /// The same bundle ingested twice is two rows.
    ///
    /// Re-ingesting is ordinary — a log grows and its contributor is exported
    /// again — and each occurrence is its own fact about what this server did
    /// and when. An upsert keyed on `bundle_id` would answer "when was this
    /// bundle ingested" with the last time only, and that is the question this
    /// table exists to answer properly.
    #[test]
    fn the_same_bundle_twice_is_two_events() {
        let s = Site::scratch().unwrap();
        s.record_ingest(&one("abc", "Rowan", 100)).unwrap();
        s.record_ingest(&one("abc", "Rowan", 200)).unwrap();

        let all = s.ingests(10).unwrap();
        assert_eq!(all.len(), 2, "the second ingest replaced the first");
        assert_eq!(all[0].ingested_at, 200, "newest first");
        let (n, last) = s.ingest_summary().unwrap();
        assert_eq!((n, last), (2, 200));
    }

    /// An empty log is an answer, not a failure.
    ///
    /// `--content` prints this on every deployment that has never taken a
    /// server-side ingest, which is all of them until the worker runs, so the
    /// zero case is the common one rather than the edge.
    #[test]
    fn nothing_ingested_reports_zero_rather_than_erroring() {
        let s = Site::scratch().unwrap();
        assert_eq!(s.ingest_summary().unwrap(), (0, 0));
        assert!(s.ingests(10).unwrap().is_empty());
    }
}
