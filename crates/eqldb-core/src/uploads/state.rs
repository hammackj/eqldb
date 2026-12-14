//! What the *server* knows about its uploads: `state.sqlite`, beside them.
//!
//! # Why it is not the site database
//!
//! The site database is rebuilt. A publish replaces `game` wholesale with
//! what the workstation derived, because that is what a site database is: a
//! rebuild of derived facts. Anything the server itself wrote would be gone
//! the moment somebody published.
//!
//! While upload state lived there, a publish would have destroyed every
//! record of what contributors had sent while leaving their files on disk.
//! The 8 GB quota would reset to nothing, a grown log would read as new
//! rather than appended and be stored a second time, `--forget-log` would not
//! find them, and the files would accumulate with nothing tracking them.
//! Files kept, records lost, which is worse than losing both.
//!
//! So it lives in the uploads directory, which no deploy and no publish has
//! ever touched.
//!
//! # Why it is its own store, and still SQLite
//!
//! It used to be opened through `Store::open`, which gave a file holding four
//! tables the whole site schema and every site migration besides --- about
//! ninety empty tables, `spells_fts` among them. That tied the upload service
//! to the SQLite site store, which is going (EQLDB-179). This is the four
//! tables and nothing else, on `rusqlite` directly.
//!
//! It stays SQLite because it is one writer on one box, and because keeping
//! it out of PostgreSQL is what keeps it out of a publish's reach.
//!
//! An existing `state.sqlite` opens as it is: the tables are `CREATE ... IF
//! NOT EXISTS`, and the site tables `Store::open` left in older files are
//! never read.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

use crate::store::{token_digest, UploadedBundle, UploadedLog, UploadedShot};

const SCHEMA: &str = "
    PRAGMA journal_mode = WAL;

    -- Who may write, one row per contributor.
    --
    -- The token is stored as a SHA-256 digest, not as itself: this file is
    -- backed up and copied to a laptop, and a readable token in it is a
    -- readable token everywhere it has ever been. A digest cannot be replayed.
    CREATE TABLE IF NOT EXISTS contributor_tokens (
        digest      TEXT PRIMARY KEY,
        contributor TEXT NOT NULL,
        issued      INTEGER NOT NULL,
        last_used   INTEGER NOT NULL DEFAULT 0,
        -- When it stops working, or 0 for never.
        expires     INTEGER NOT NULL DEFAULT 0
    );

    -- Every log a contributor has sent, and how much of it is here.
    -- `log_key`, `bytes` and `digest` mean what `crate::uploads` says.
    CREATE TABLE IF NOT EXISTS uploaded_logs (
        contributor TEXT NOT NULL,
        log_key     TEXT NOT NULL,
        name        TEXT NOT NULL,
        bytes       INTEGER NOT NULL,
        digest      TEXT NOT NULL,
        received    INTEGER NOT NULL,
        parsed_at   INTEGER NOT NULL DEFAULT 0,
        sent_by     TEXT NOT NULL DEFAULT '',
        admitted_at INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (contributor, log_key)
    );

    CREATE TABLE IF NOT EXISTS uploaded_shots (
        contributor TEXT NOT NULL,
        shot_key    TEXT NOT NULL,
        name        TEXT NOT NULL,
        format      TEXT NOT NULL,
        bytes       INTEGER NOT NULL,
        received    INTEGER NOT NULL,
        sent_by     TEXT NOT NULL DEFAULT '',
        PRIMARY KEY (contributor, shot_key)
    );

    -- Stored, not ingested: `ingested_at` is 0 until `worker.sh --bundles`
    -- has folded it in, and is the only column that changes after arrival.
    CREATE TABLE IF NOT EXISTS uploaded_bundles (
        contributor  TEXT NOT NULL,
        bundle_id    TEXT NOT NULL,
        bytes        INTEGER NOT NULL,
        received     INTEGER NOT NULL,
        generator    TEXT NOT NULL,
        generated_at INTEGER NOT NULL,
        sent_by      TEXT NOT NULL DEFAULT '',
        ingested_at  INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (contributor, bundle_id)
    );
";

/// Columns added after a table's first shape, so a file written before them
/// gains them. Every one of them is in `SCHEMA` too, which is what a fresh
/// file gets; this list is only for old ones.
const LATER_COLUMNS: &[(&str, &str, &str)] = &[
    (
        "contributor_tokens",
        "expires",
        "INTEGER NOT NULL DEFAULT 0",
    ),
    ("uploaded_logs", "sent_by", "TEXT NOT NULL DEFAULT ''"),
    ("uploaded_logs", "admitted_at", "INTEGER NOT NULL DEFAULT 0"),
    ("uploaded_shots", "sent_by", "TEXT NOT NULL DEFAULT ''"),
    ("uploaded_bundles", "sent_by", "TEXT NOT NULL DEFAULT ''"),
];

pub struct UploadState {
    conn: Connection,
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn log_row(r: &rusqlite::Row) -> rusqlite::Result<UploadedLog> {
    Ok(UploadedLog {
        log_key: r.get(0)?,
        name: r.get(1)?,
        bytes: r.get::<_, i64>(2)?.max(0) as u64,
        digest: r.get(3)?,
        received: r.get(4)?,
        parsed_at: r.get(5)?,
        sent_by: r.get(6)?,
        admitted_at: r.get(7)?,
    })
}

fn shot_row(r: &rusqlite::Row) -> rusqlite::Result<UploadedShot> {
    Ok(UploadedShot {
        shot_key: r.get(0)?,
        name: r.get(1)?,
        format: r.get(2)?,
        bytes: r.get::<_, i64>(3)?.max(0) as u64,
        received: r.get(4)?,
        sent_by: r.get(5)?,
    })
}

const LOG_COLUMNS: &str = "log_key, name, bytes, digest, received, parsed_at, sent_by, admitted_at";
const SHOT_COLUMNS: &str = "shot_key, name, format, bytes, received, sent_by";

impl UploadState {
    /// Open `state.sqlite` in the uploads directory, making both if need be.
    pub fn open(uploads_dir: &std::path::Path) -> Result<Self> {
        std::fs::create_dir_all(uploads_dir)?;
        Self::from(Connection::open(uploads_dir.join("state.sqlite"))?)
    }

    /// A throwaway one, for tests.
    pub fn in_memory() -> Result<Self> {
        Self::from(Connection::open_in_memory()?)
    }

    fn from(conn: Connection) -> Result<Self> {
        // The web server and a worker run can have it open at once.
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        for (table, column, decl) in LATER_COLUMNS {
            let has: bool = conn.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info(?1) WHERE name = ?2",
                params![table, column],
                |r| r.get(0),
            )?;
            if !has {
                conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"))?;
            }
        }
        // One token per contributor, held by the schema and not only by
        // `issue_token` (EQLDB-308). A file from before this may hold two for
        // somebody, left by rotations that interleaved; the newest is the one
        // its owner was last given, so it stays and the rest stop working.
        conn.execute_batch(
            "BEGIN IMMEDIATE;
             DELETE FROM contributor_tokens
              WHERE rowid NOT IN (
                    SELECT rowid FROM (
                        SELECT rowid, ROW_NUMBER() OVER (
                                   PARTITION BY contributor
                                   ORDER BY issued DESC, rowid DESC) AS n
                          FROM contributor_tokens)
                     WHERE n = 1);
             CREATE UNIQUE INDEX IF NOT EXISTS contributor_tokens_one
                 ON contributor_tokens (contributor);
             COMMIT;",
        )?;
        Ok(UploadState { conn })
    }

    // ------------------------------------------------------------- tokens

    /// Issue a token, optionally one that stops working.
    ///
    /// Only the digest is kept, so this is the only moment the token exists
    /// in readable form. `expires` is a unix time, or 0 for never. Never is
    /// right for a token handed to one person and wrong for one posted
    /// somewhere public, where everybody who reads it becomes that
    /// contributor and stays one.
    pub fn issue_token(&self, contributor: &str, token: &str, expires: i64) -> Result<()> {
        let who = contributor.trim();
        anyhow::ensure!(!who.is_empty(), "a token has to belong to somebody");
        // The old one stops working. `INSERT OR REPLACE` did not do this and
        // the help text said it did: the primary key is the digest, and a new
        // random token has a new digest, so issuing a second token for one
        // contributor left both live. Rotating a token that had leaked would
        // have changed nothing at all.
        //
        // One transaction, taken for writing at the start (EQLDB-308). Two
        // autocommits let a failed insert leave the contributor with no
        // token at all, and two rotations from the web server and the CLI
        // interleave into both new tokens live. The unique index on
        // `contributor` makes the second impossible even if this were
        // bypassed.
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        tx.execute(
            "DELETE FROM contributor_tokens WHERE contributor = ?1",
            params![who],
        )?;
        tx.execute(
            "INSERT INTO contributor_tokens (digest, contributor, issued, expires)
             VALUES (?1, ?2, ?3, ?4)",
            params![token_digest(token), who, unix_now(), expires],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn contributor_for_token(&self, token: &str) -> Result<Option<String>> {
        let digest = token_digest(token);
        let now = unix_now();
        let who: Option<String> = self
            .conn
            .query_row(
                // An expired token is not a token. Compared here rather
                // than swept by a job, so a token stops working at the moment
                // it says it does whether or not anything has run since.
                "SELECT contributor FROM contributor_tokens
                  WHERE digest = ?1 AND (expires = 0 OR expires > ?2)",
                params![digest, now],
                |r| r.get(0),
            )
            .optional()?;
        if who.is_some() {
            self.conn.execute(
                "UPDATE contributor_tokens SET last_used = ?1 WHERE digest = ?2",
                params![now, digest],
            )?;
        }
        Ok(who)
    }

    pub fn revoke_token(&self, contributor: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM contributor_tokens WHERE contributor = ?1",
            params![contributor.trim()],
        )?)
    }

    /// Who holds a token, when it was issued and last used, and when it
    /// stops working --- 0 for never.
    pub fn tokens(&self) -> Result<Vec<(String, i64, i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT contributor, issued, last_used, expires FROM contributor_tokens
             ORDER BY contributor",
        )?;
        let v = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    // --------------------------------------------------------------- logs

    /// What the server already holds of a log, so an upload can be answered
    /// without re-reading what it already has.
    pub fn uploaded_log(&self, contributor: &str, log_key: &str) -> Result<Option<UploadedLog>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {LOG_COLUMNS} FROM uploaded_logs
                      WHERE contributor = ?1 AND log_key = ?2"
                ),
                params![contributor, log_key],
                log_row,
            )
            .optional()?)
    }

    /// Who here holds this log, whoever sent it.
    ///
    /// A `log_key` is the log: the digest of its first 64 KiB, so the same
    /// file uploaded twice under two names is one log with two records. The
    /// primary key is (contributor, log_key) because the server has to accept
    /// that; a machine taking records off the server has to be able to ask the
    /// other question, which is whether the log is already here at all.
    ///
    /// What needs it is attribution. Moving an upload out of the shared
    /// `discord` bucket rewrites the record here and cannot rewrite the one on
    /// the server, so the next fetch sees a `discord` record it has no local
    /// row for and takes it as new --- leaving a record with no file, which
    /// stops the worker for every log that contributor sent.
    pub fn who_holds_log(&self, log_key: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT contributor FROM uploaded_logs WHERE log_key = ?1 ORDER BY contributor",
        )?;
        let v = stmt
            .query_map(params![log_key], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(v)
    }

    pub fn record_upload(&self, contributor: &str, log: &UploadedLog) -> Result<()> {
        self.conn.execute(
            "INSERT INTO uploaded_logs
             (contributor, log_key, name, bytes, digest, received, parsed_at, sent_by,
              admitted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (contributor, log_key) DO UPDATE SET
                    name = excluded.name,
                    bytes = excluded.bytes,
                    digest = excluded.digest,
                    received = excluded.received,
                    parsed_at = excluded.parsed_at,
                    sent_by = excluded.sent_by,
                    admitted_at = excluded.admitted_at",
            params![
                contributor,
                log.log_key,
                log.name,
                log.bytes as i64,
                log.digest,
                log.received,
                log.parsed_at,
                log.sent_by,
                log.admitted_at
            ],
        )?;
        Ok(())
    }

    /// Take an uploaded log back out.
    ///
    /// Removes the row and returns what was held, so the caller can name the
    /// file it has to remove without looking it up twice. The file on disk
    /// and the contributor's parser history are the caller's to deal with,
    /// and both matter --- see `uploads::admin::uploads`, which does all three.
    pub fn forget_upload(&self, contributor: &str, log_key: &str) -> Result<Option<UploadedLog>> {
        let held = self.uploaded_log(contributor, log_key)?;
        if held.is_some() {
            self.conn.execute(
                "DELETE FROM uploaded_logs WHERE contributor = ?1 AND log_key = ?2",
                params![contributor, log_key],
            )?;
        }
        Ok(held)
    }

    /// Everybody who has uploaded a log.
    ///
    /// For the worker, which asks "whose logs need reading" rather than
    /// "which logs", because a contributor who sent four is exported once.
    pub fn contributors_with_uploads(&self) -> Result<Vec<String>> {
        self.contributors_in("uploaded_logs")
    }

    /// Every log a contributor has sent, oldest first.
    pub fn uploaded_logs(&self, contributor: &str) -> Result<Vec<UploadedLog>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {LOG_COLUMNS} FROM uploaded_logs WHERE contributor = ?1 ORDER BY received"
        ))?;
        let v = stmt
            .query_map(params![contributor], log_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    // ---------------------------------------------------------- pictures

    /// One held picture, by its content hash.
    pub fn uploaded_shot(&self, contributor: &str, shot_key: &str) -> Result<Option<UploadedShot>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {SHOT_COLUMNS} FROM uploaded_shots
                      WHERE contributor = ?1 AND shot_key = ?2"
                ),
                params![contributor, shot_key],
                shot_row,
            )
            .optional()?)
    }

    pub fn record_shot(&self, contributor: &str, shot: &UploadedShot) -> Result<()> {
        self.conn.execute(
            "INSERT INTO uploaded_shots
             (contributor, shot_key, name, format, bytes, received, sent_by)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (contributor, shot_key) DO UPDATE SET
                    name = excluded.name,
                    format = excluded.format,
                    bytes = excluded.bytes,
                    received = excluded.received,
                    sent_by = excluded.sent_by",
            params![
                contributor,
                shot.shot_key,
                shot.name,
                shot.format,
                shot.bytes as i64,
                shot.received,
                shot.sent_by
            ],
        )?;
        Ok(())
    }

    /// Every picture a contributor has sent, oldest first.
    pub fn uploaded_shots(&self, contributor: &str) -> Result<Vec<UploadedShot>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SHOT_COLUMNS} FROM uploaded_shots WHERE contributor = ?1 ORDER BY received"
        ))?;
        let v = stmt
            .query_map(params![contributor], shot_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn contributors_with_shots(&self) -> Result<Vec<String>> {
        self.contributors_in("uploaded_shots")
    }

    /// Take a picture back out. The file is the caller's to remove.
    pub fn forget_shot(&self, contributor: &str, shot_key: &str) -> Result<Option<UploadedShot>> {
        let held = self.uploaded_shot(contributor, shot_key)?;
        if held.is_some() {
            self.conn.execute(
                "DELETE FROM uploaded_shots WHERE contributor = ?1 AND shot_key = ?2",
                params![contributor, shot_key],
            )?;
        }
        Ok(held)
    }

    // ----------------------------------------------------------- bundles

    /// Write down that a bundle arrived. Does not ingest it.
    ///
    /// `ingested_at` is not in the upsert on purpose. Re-sending a bundle that
    /// has already been folded in must not quietly reset it to "waiting" ---
    /// the file is identical by construction (the id is its digest), so the
    /// only thing a second arrival can honestly change is when it turned up.
    pub fn record_bundle(&self, contributor: &str, b: &UploadedBundle) -> Result<()> {
        self.conn.execute(
            "INSERT INTO uploaded_bundles
             (contributor, bundle_id, bytes, received, generator, generated_at,
              sent_by, ingested_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (contributor, bundle_id) DO UPDATE SET
                    received = excluded.received,
                    sent_by = excluded.sent_by",
            params![
                contributor,
                b.bundle_id,
                b.bytes as i64,
                b.received,
                b.generator,
                b.generated_at,
                b.sent_by,
                b.ingested_at
            ],
        )?;
        Ok(())
    }

    /// Every byte a contributor holds here: logs, pictures and bundles
    /// (EQLDB-276).
    ///
    /// One sum for every kind of upload, so no path can count fewer of them
    /// than another. The picture paths used to add up logs and pictures and
    /// leave bundles out, so a contributor holding a full quota of bundles
    /// could still send the same again in pictures.
    pub fn held_bytes(&self, contributor: &str) -> Result<u64> {
        let n: i64 = self.conn.query_row(
            "SELECT (SELECT COALESCE(SUM(bytes), 0) FROM uploaded_logs WHERE contributor = ?1)
                  + (SELECT COALESCE(SUM(bytes), 0) FROM uploaded_shots WHERE contributor = ?1)
                  + (SELECT COALESCE(SUM(bytes), 0) FROM uploaded_bundles WHERE contributor = ?1)",
            params![contributor],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as u64)
    }

    /// Take `adding` more bytes for `contributor` if they fit under `limit`,
    /// and only then run `place` -- which puts the file where it goes and
    /// records it. `None`, with nothing placed, when they do not fit.
    ///
    /// The check and the record are one transaction (EQLDB-276). They were
    /// separate calls, so two uploads arriving together could each be
    /// measured against the same room and both admitted. `BEGIN IMMEDIATE`
    /// takes SQLite's write lock before the sum is read, so a second
    /// admission -- from this process or the worker -- waits for the first
    /// to be recorded and then measures what is left.
    ///
    /// `adding` is 0 for a file already held: content held twice is one
    /// file, and a duplicate is admitted whatever the total.
    pub fn admit<T>(
        &self,
        contributor: &str,
        adding: u64,
        limit: u64,
        place: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<Option<T>> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let r = (|| {
            if adding > 0 && self.held_bytes(contributor)?.saturating_add(adding) > limit {
                return Ok(None);
            }
            place(self).map(Some)
        })();
        match &r {
            Ok(Some(_)) => self.conn.execute_batch("COMMIT")?,
            _ => self.conn.execute_batch("ROLLBACK")?,
        }
        r
    }

    /// Every bundle a contributor has sent, oldest first.
    pub fn uploaded_bundles(&self, contributor: &str) -> Result<Vec<UploadedBundle>> {
        let mut stmt = self.conn.prepare(
            "SELECT bundle_id, bytes, received, generator, generated_at,
                    sent_by, ingested_at
             FROM uploaded_bundles WHERE contributor = ?1 ORDER BY received",
        )?;
        let v = stmt
            .query_map(params![contributor], |r| {
                Ok(UploadedBundle {
                    bundle_id: r.get(0)?,
                    bytes: r.get::<_, i64>(1)?.max(0) as u64,
                    received: r.get(2)?,
                    generator: r.get(3)?,
                    generated_at: r.get(4)?,
                    sent_by: r.get(5)?,
                    ingested_at: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn contributors_with_bundles(&self) -> Result<Vec<String>> {
        self.contributors_in("uploaded_bundles")
    }

    /// Say that a bundle has been folded into the live data.
    ///
    /// Called after the ingest has succeeded, never before: this column is
    /// what tells the operator a bundle needs no further attention, and
    /// setting it on an ingest that then failed would lose the bundle in the
    /// list of ones already dealt with.
    pub fn mark_bundle_ingested(&self, contributor: &str, bundle_id: &str, at: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE uploaded_bundles SET ingested_at = ?3
             WHERE contributor = ?1 AND bundle_id = ?2",
            params![contributor, bundle_id, at],
        )?;
        Ok(())
    }

    /// Take a stored bundle back out. The file is the caller's to remove.
    ///
    /// Removing the record does not remove its facts: rows an ingested bundle
    /// wrote are in `game` under its contributor's name and stay there. The
    /// caller says so; this returns the record so it can.
    pub fn forget_bundle(
        &self,
        contributor: &str,
        bundle_id: &str,
    ) -> Result<Option<UploadedBundle>> {
        let held = self
            .uploaded_bundles(contributor)?
            .into_iter()
            .find(|b| b.bundle_id == bundle_id);
        if held.is_some() {
            self.conn.execute(
                "DELETE FROM uploaded_bundles WHERE contributor = ?1 AND bundle_id = ?2",
                params![contributor, bundle_id],
            )?;
        }
        Ok(held)
    }

    fn contributors_in(&self, table: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT contributor FROM {table} ORDER BY contributor"
        ))?;
        let v = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle(id: &str) -> UploadedBundle {
        UploadedBundle {
            bundle_id: id.into(),
            bytes: 1234,
            received: 1_788_000_000,
            generator: "eqlparser 0.9".into(),
            generated_at: 1_787_999_000,
            sent_by: String::new(),
            ingested_at: 0,
        }
    }

    fn shot(key: &str, bytes: u64) -> UploadedShot {
        UploadedShot {
            shot_key: key.into(),
            name: format!("{key}.png"),
            format: "png".into(),
            bytes,
            received: 1_788_000_000,
            sent_by: String::new(),
        }
    }

    /// EQLDB-276: a quota full of bundles refuses a picture, and a picture
    /// already held is admitted at no cost however full the quota is.
    #[test]
    fn bundles_count_against_the_quota_pictures_are_measured_by() {
        let st = UploadState::in_memory().unwrap();
        st.record_bundle("ann", &bundle("b1")).unwrap(); // 1234 bytes
        assert_eq!(st.held_bytes("ann").unwrap(), 1234);
        let limit = 1234;

        let placed = st
            .admit("ann", 1, limit, |s| s.record_shot("ann", &shot("new", 1)))
            .unwrap();
        assert!(
            placed.is_none(),
            "a picture past a quota of bundles was taken"
        );
        assert!(
            st.uploaded_shot("ann", "new").unwrap().is_none(),
            "and recorded"
        );

        // Someone else's bundles are theirs.
        assert!(st
            .admit("bob", 1, limit, |s| s.record_shot("bob", &shot("new", 1)))
            .unwrap()
            .is_some());
        // A duplicate costs nothing.
        assert!(st
            .admit("ann", 0, limit, |s| s.record_shot("ann", &shot("again", 0)))
            .unwrap()
            .is_some());
    }

    /// EQLDB-276: two uploads arriving together are measured one after the
    /// other, not both against the same room.
    #[test]
    fn two_admissions_at_once_cannot_both_take_the_last_room() {
        let d = std::env::temp_dir().join(format!("eqldb-admit-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        UploadState::open(&d).unwrap();
        let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
        let racers: Vec<_> = ["one", "two"]
            .into_iter()
            .map(|key| {
                let (d, gate) = (d.clone(), gate.clone());
                std::thread::spawn(move || {
                    let st = UploadState::open(&d).unwrap();
                    gate.wait();
                    st.admit("ann", 600, 1000, |s| {
                        // Long enough that the other has measured by now,
                        // if it could measure before this is recorded.
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        s.record_shot("ann", &shot(key, 600))
                    })
                    .unwrap()
                    .is_some()
                })
            })
            .collect();
        let admitted = racers
            .into_iter()
            .map(|r| r.join().unwrap())
            .filter(|ok| *ok)
            .count();
        let held = UploadState::open(&d).unwrap().held_bytes("ann").unwrap();
        std::fs::remove_dir_all(&d).ok();
        assert_eq!(
            admitted, 1,
            "both were admitted against the same 1000 bytes"
        );
        assert_eq!(held, 600);
    }

    /// A file written by the old `Store::open` path --- whole site schema,
    /// and `uploaded_logs` without the two columns migrate.rs added later ---
    /// opens, gains them, and keeps its rows.
    #[test]
    fn an_old_state_file_opens_and_keeps_its_rows() {
        let d = std::env::temp_dir().join(format!("eqldb-state-old-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        {
            let c = Connection::open(d.join("state.sqlite")).unwrap();
            c.execute_batch(
                "CREATE TABLE drops (contributor TEXT);
                 CREATE TABLE contributor_tokens (digest TEXT PRIMARY KEY,
                     contributor TEXT NOT NULL, issued INTEGER NOT NULL,
                     last_used INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE uploaded_logs (contributor TEXT NOT NULL,
                     log_key TEXT NOT NULL, name TEXT NOT NULL, bytes INTEGER NOT NULL,
                     digest TEXT NOT NULL, received INTEGER NOT NULL,
                     parsed_at INTEGER NOT NULL DEFAULT 0,
                     PRIMARY KEY (contributor, log_key));
                 INSERT INTO uploaded_logs VALUES ('Rowan', 'k1', 'eqlog.txt', 10, 'd', 5, 7);",
            )
            .unwrap();
            c.execute(
                "INSERT INTO contributor_tokens (digest, contributor, issued) VALUES (?1, 'Rowan', 1)",
                params![token_digest("abc")],
            )
            .unwrap();
        }
        let s = UploadState::open(&d).unwrap();
        let logs = s.uploaded_logs("Rowan").unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(
            (
                logs[0].parsed_at,
                logs[0].admitted_at,
                logs[0].sent_by.as_str()
            ),
            (7, 0, "")
        );
        assert_eq!(
            s.contributor_for_token("abc").unwrap().as_deref(),
            Some("Rowan")
        );
        // Opened twice, as the web server and a worker do.
        UploadState::open(&d).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_second_token_replaces_the_first_and_an_expired_one_is_refused() {
        let s = UploadState::in_memory().unwrap();
        s.issue_token("Rowan", "one", 0).unwrap();
        s.issue_token("Rowan", "two", 0).unwrap();
        assert_eq!(s.contributor_for_token("one").unwrap(), None);
        assert_eq!(
            s.contributor_for_token("two").unwrap().as_deref(),
            Some("Rowan")
        );
        s.issue_token("Brannoc", "three", 1).unwrap();
        assert_eq!(s.contributor_for_token("three").unwrap(), None);
        assert_eq!(s.tokens().unwrap().len(), 2);
        assert_eq!(s.revoke_token(" Rowan ").unwrap(), 1);
        assert_eq!(s.contributor_for_token("two").unwrap(), None);
    }

    #[test]
    fn a_log_upserts_and_is_forgotten() {
        let s = UploadState::in_memory().unwrap();
        let mut log = UploadedLog {
            log_key: "k".into(),
            name: "eqlog.txt".into(),
            bytes: 10,
            digest: "d".into(),
            received: 1,
            parsed_at: 0,
            sent_by: "me".into(),
            admitted_at: 0,
        };
        s.record_upload("discord", &log).unwrap();
        log.bytes = 20;
        log.admitted_at = 9;
        s.record_upload("discord", &log).unwrap();
        s.record_upload("Rowan", &log).unwrap();
        let held = s.uploaded_log("discord", "k").unwrap().unwrap();
        assert_eq!((held.bytes, held.admitted_at), (20, 9));
        assert_eq!(s.who_holds_log("k").unwrap(), vec!["Rowan", "discord"]);
        assert_eq!(
            s.contributors_with_uploads().unwrap(),
            vec!["Rowan", "discord"]
        );
        assert!(s.forget_upload("discord", "k").unwrap().is_some());
        assert!(s.forget_upload("discord", "k").unwrap().is_none());
        assert_eq!(s.who_holds_log("k").unwrap(), vec!["Rowan"]);
    }

    #[test]
    fn a_shot_upserts_and_is_forgotten() {
        let s = UploadState::in_memory().unwrap();
        let shot = UploadedShot {
            shot_key: "sk".into(),
            name: "EQ000098.jpg".into(),
            format: "jpg".into(),
            bytes: 5,
            received: 1,
            sent_by: String::new(),
        };
        s.record_shot("hammackj", &shot).unwrap();
        s.record_shot("hammackj", &shot).unwrap();
        assert_eq!(s.uploaded_shots("hammackj").unwrap().len(), 1);
        assert_eq!(s.contributors_with_shots().unwrap(), vec!["hammackj"]);
        assert_eq!(
            s.forget_shot("hammackj", "sk").unwrap().unwrap().name,
            "EQ000098.jpg"
        );
        assert!(s.uploaded_shot("hammackj", "sk").unwrap().is_none());
    }

    #[test]
    fn a_bundle_is_forgotten() {
        let s = UploadState::in_memory().unwrap();
        s.record_bundle("Rowan", &bundle("aaaa")).unwrap();
        s.record_bundle("Brannoc", &bundle("aaaa")).unwrap();
        assert_eq!(
            s.contributors_with_bundles().unwrap(),
            vec!["Brannoc", "Rowan"]
        );
        assert!(s.forget_bundle("Rowan", "aaaa").unwrap().is_some());
        assert!(s.forget_bundle("Rowan", "aaaa").unwrap().is_none());
        assert!(s.uploaded_bundles("Rowan").unwrap().is_empty());
        assert_eq!(s.uploaded_bundles("Brannoc").unwrap().len(), 1);
    }

    /// A bundle that arrived over `POST /api/bundle` is stored, and is not
    /// ingested by the act of storing it.
    #[test]
    fn a_stored_bundle_waits_until_something_ingests_it() {
        let s = UploadState::in_memory().unwrap();
        let b = UploadedBundle {
            bundle_id: "5efcf668fdd167f3".into(),
            bytes: 10_600_418,
            received: 1_788_000_000,
            generator: "eqldb-export 0.16.0".into(),
            generated_at: 1_787_999_000,
            sent_by: "rowan".into(),
            ingested_at: 0,
        };
        s.record_bundle("Rowan", &b).unwrap();

        let held = s.uploaded_bundles("Rowan").unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].bundle_id, "5efcf668fdd167f3");
        assert_eq!(held[0].bytes, 10_600_418);
        assert_eq!(held[0].generator, "eqldb-export 0.16.0");
        assert_eq!(
            held[0].ingested_at, 0,
            "storing a bundle must not look like ingesting one: the endpoint runs \
             as eqldb_web and cannot write `game` at all"
        );
        assert_eq!(
            s.contributors_with_bundles().unwrap(),
            vec!["Rowan".to_string()]
        );

        s.mark_bundle_ingested("Rowan", "5efcf668fdd167f3", 1_788_000_500)
            .unwrap();
        assert_eq!(
            s.uploaded_bundles("Rowan").unwrap()[0].ingested_at,
            1_788_000_500
        );
    }

    /// Sending the same bundle again must not put it back in the queue.
    ///
    /// The id is the digest of the bytes, so a second arrival is the *same* file
    /// by construction -- there is nothing new in it to ingest. Resetting
    /// `ingested_at` would have the next `--bundles` run replace a contributor's
    /// facts with an identical copy of themselves, which is harmless once and
    /// misleading every time somebody reads the list.
    #[test]
    fn re_sending_an_ingested_bundle_does_not_make_it_wait_again() {
        let s = UploadState::in_memory().unwrap();
        let mut b = UploadedBundle {
            bundle_id: "5efcf668fdd167f3".into(),
            bytes: 10_600_418,
            received: 1_788_000_000,
            generator: "eqldb-export 0.16.0".into(),
            generated_at: 1_787_999_000,
            sent_by: "rowan".into(),
            ingested_at: 0,
        };
        s.record_bundle("Rowan", &b).unwrap();
        s.mark_bundle_ingested("Rowan", "5efcf668fdd167f3", 1_788_000_500)
            .unwrap();

        // The endpoint carries the held value forward; the query must not undo it
        // even when a caller passes 0, which is what a fresh record looks like.
        b.received = 1_788_009_999;
        b.ingested_at = 0;
        s.record_bundle("Rowan", &b).unwrap();

        let held = s.uploaded_bundles("Rowan").unwrap();
        assert_eq!(held.len(), 1, "the same bytes are one bundle, not two");
        assert_eq!(
            held[0].received, 1_788_009_999,
            "when it last turned up is news"
        );
        assert_eq!(
            held[0].ingested_at, 1_788_000_500,
            "a re-send must not un-ingest a bundle"
        );
    }

    /// Two contributors' bundles are two rows, even with the same id.
    ///
    /// They cannot collide in practice -- the id is a content digest and the
    /// contributor is inside the content -- but the key is what enforces that a
    /// contributor's list is theirs, so it is asserted rather than assumed.
    #[test]
    fn a_bundle_belongs_to_one_contributor() {
        let s = UploadState::in_memory().unwrap();
        let b = UploadedBundle {
            bundle_id: "aaaaaaaaaaaaaaaa".into(),
            bytes: 10,
            received: 1,
            generator: "g".into(),
            generated_at: 1,
            sent_by: String::new(),
            ingested_at: 0,
        };
        s.record_bundle("Rowan", &b).unwrap();
        s.record_bundle("Brannoc", &b).unwrap();
        s.mark_bundle_ingested("Rowan", "aaaaaaaaaaaaaaaa", 99)
            .unwrap();

        assert_eq!(s.uploaded_bundles("Rowan").unwrap()[0].ingested_at, 99);
        assert_eq!(
            s.uploaded_bundles("Brannoc").unwrap()[0].ingested_at,
            0,
            "marking one contributor's bundle must not mark another's"
        );
    }

    /// One token per contributor, whatever happens to a rotation
    /// (EQLDB-308): a failed insert keeps the old token, rotations from two
    /// connections leave one live, and a file already holding two is
    /// reconciled to the newest when it opens.
    #[test]
    fn a_contributor_holds_exactly_one_token() {
        let d = std::env::temp_dir().join(format!("eqldb-state-one-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        {
            let c = Connection::open(d.join("state.sqlite")).unwrap();
            c.execute_batch(
                "CREATE TABLE contributor_tokens (digest TEXT PRIMARY KEY,
                     contributor TEXT NOT NULL, issued INTEGER NOT NULL,
                     last_used INTEGER NOT NULL DEFAULT 0,
                     expires INTEGER NOT NULL DEFAULT 0);",
            )
            .unwrap();
            for (tok, at) in [("old-a", 1), ("new-a", 2)] {
                c.execute(
                    "INSERT INTO contributor_tokens (digest, contributor, issued)
                     VALUES (?1, 'Ann', ?2)",
                    params![token_digest(tok), at],
                )
                .unwrap();
            }
        }
        let a = UploadState::open(&d).unwrap();
        let b = UploadState::open(&d).unwrap();
        assert_eq!(a.contributor_for_token("old-a").unwrap(), None);
        assert_eq!(
            a.contributor_for_token("new-a").unwrap().as_deref(),
            Some("Ann")
        );

        // A failed insert: Bob's new token collides with Ann's digest.
        a.issue_token("Bob", "bob-1", 0).unwrap();
        assert!(a.issue_token("Bob", "new-a", 0).is_err());
        assert_eq!(
            a.contributor_for_token("bob-1").unwrap().as_deref(),
            Some("Bob"),
            "a failed rotation left the contributor with no token"
        );

        // Two connections, rotating at once.
        let racers: Vec<_> = (0..2)
            .map(|i| {
                let d = d.clone();
                std::thread::spawn(move || {
                    let st = UploadState::open(&d).unwrap();
                    for n in 0..20 {
                        st.issue_token("Cat", &format!("cat-{i}-{n}"), 0).unwrap();
                    }
                })
            })
            .collect();
        for r in racers {
            r.join().unwrap();
        }
        let cats = b
            .tokens()
            .unwrap()
            .into_iter()
            .filter(|t| t.0 == "Cat")
            .count();
        std::fs::remove_dir_all(&d).ok();
        assert_eq!(
            cats, 1,
            "rotations left {cats} tokens live for one contributor"
        );
    }

    /// The backup scripts count the upload tables by name, and every name
    /// they use is a table this schema makes (EQLDB-313). `bundles` was not:
    /// an old empty table of that name answered 0 against 0 on production,
    /// and no bundle record was ever compared. Bundles are counted too, or a
    /// bundles-only state reads as empty and is refused.
    #[test]
    fn the_backups_count_tables_that_exist() {
        let st = UploadState::in_memory().unwrap();
        let has = |t: &str| -> bool {
            st.conn
                .query_row(
                    "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    params![t],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy");
        let pg = std::fs::read_to_string(root.join("pg-backup.sh")).unwrap();
        let line = pg
            .lines()
            .find(|l| l.trim_start().starts_with("for t in uploaded_logs"))
            .expect("pg-backup.sh no longer counts the upload tables");
        let tables: Vec<&str> = line
            .split_whitespace()
            .skip(3)
            .map(|t| t.trim_end_matches(';'))
            .filter(|t| *t != "do")
            .collect();
        let sq = std::fs::read_to_string(root.join("backup.sh")).unwrap();
        let mut lists: Vec<Vec<&str>> = vec![tables];
        for l in sq
            .lines()
            .filter(|l| l.contains("verify_db \"") && l.contains("uploaded_logs"))
        {
            let quoted = l.rsplit('"').nth(1).unwrap_or("");
            lists.push(quoted.split_whitespace().collect());
        }
        assert!(
            lists.len() >= 3,
            "backup.sh no longer verifies the upload tables"
        );
        for list in &lists {
            assert!(
                list.contains(&"uploaded_bundles"),
                "{list:?} leaves out bundles"
            );
            for t in list {
                assert!(
                    has(t),
                    "a backup counts {t}, which the upload state does not make"
                );
            }
        }
    }
}
