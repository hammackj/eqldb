//! Accounts, sessions and roles: the half of the database a deploy cannot
//! reach.
//!
//! # Why this is a separate store and not more tables in `Store`
//!
//! Because the two halves have opposite lifecycles, and mixing them loses
//! the only property that makes this safe.
//!
//! Everything in `Store` is *derived*. A publish builds `game_next` from the
//! bundles, verifies it, and renames it over `game`; the previous schema
//! becomes `game_old` and is eventually dropped. Nothing in there is worth
//! backing up, because the assets on the workstation are the source and the
//! database is a rebuild of them.
//!
//! Nothing here is derived. An account exists in this schema and nowhere
//! else, and there is no file to rebuild it from. So it lives in `site`,
//! which a promote does not touch — not because a rule says so, but because
//! `ALTER SCHEMA game_next RENAME TO game` cannot name a schema it does not
//! mention. The protection is structural, which is the only kind that
//! survives being forgotten.
//!
//! `eqldb_ingest` — the role a publish runs as — has no privilege on this
//! schema at all. See `deploy/postgres-setup.sh`.
//!
//! # Why the SQL is dialect-neutral when only PostgreSQL will serve it
//!
//! Production is PostgreSQL and this schema will never be anywhere else. The
//! DDL below is still written in the subset both engines accept, for one
//! reason: it lets the tests run on an in-memory SQLite database. A test that
//! needs a server is a test that does not run, and the things worth proving
//! here — that a wrong password fails, that an expired session is not
//! honoured — are exactly the ones that must run on every commit.
//!
//! The one place that costs something is the account id, and it is worth
//! naming: an auto-incrementing integer is spelled differently by the two
//! engines, so ids here are 128 bits of randomness in hex instead. That is
//! not a workaround dressed up as a decision. An opaque id never appears in
//! a URL as a number a stranger can walk, and it survives a dump and restore
//! without a sequence to reset.

use anyhow::{Context, Result};

/// Creating and administering accounts from a terminal, which is the only
/// way an account is made: there is no signup and must not be one yet.
pub mod admin;
pub mod census;
/// Authored content -- drafts, the review queue, and what is live. The other
/// half of what a publish cannot reach.
pub mod content;
pub mod decisions;
pub mod icons;
pub mod ingest;
pub mod marks;

// Split out of this file by EQLDB-204, and re-exported so `site::X` still
// resolves.
mod migrations;
mod passwords;
mod sessions;

pub use migrations::*;
pub use passwords::*;
pub use sessions::*;

use crate::db_params as params;
use crate::store::db::{self, Db, Optional as _};
use crate::store::key;

/// The schema this store lives in. Not configurable: `game` moves under a
/// publish and this does not, which is the whole distinction, and a flag
/// that let them be the same schema would erase it.
pub const SCHEMA: &str = "site";

/// Seconds since the epoch.
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// What an account may do.
///
/// Ordered, and the order is the point: every gate in the web server is
/// `role >= Editor`, never a set membership test. Four names that had to be
/// compared pairwise would be four chances to write `==` where `>=` belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// Not signed in. Never stored — it is what a request without a session
    /// has, so that a handler asking "what is this reader" always gets an
    /// answer rather than an `Option` it has to remember to treat as denial.
    Anonymous,
    /// Signed in, may upload and submit. May not publish.
    Contributor,
    /// May approve a submission and edit game data through the site.
    Editor,
    /// May create and disable accounts.
    Admin,
}

impl Role {
    /// How the role is spelled in the database.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Anonymous => "anonymous",
            Role::Contributor => "contributor",
            Role::Editor => "editor",
            Role::Admin => "admin",
        }
    }

    /// Read a role back.
    ///
    /// An unrecognised string is `Anonymous`, not an error and not a default
    /// of `Contributor`. A row this code cannot understand is a row whose
    /// privileges it must not guess upward: the failure of a rename or a
    /// downgrade should lock somebody out, which is noticed, rather than let
    /// them in, which is not.
    pub fn parse(s: &str) -> Role {
        match s.trim().to_lowercase().as_str() {
            "contributor" => Role::Contributor,
            "editor" => Role::Editor,
            "admin" => Role::Admin,
            _ => Role::Anonymous,
        }
    }

    /// Every role that can be given to an account, in order. `Anonymous` is
    /// absent because it is the absence of an account.
    pub fn assignable() -> [Role; 3] {
        [Role::Contributor, Role::Editor, Role::Admin]
    }
}

/// An account, as the site reads it.
#[derive(Debug, Clone)]
pub struct Account {
    pub id: String,
    pub display_name: String,
    pub display_key: String,
    pub role: Role,
    pub created: i64,
    /// When the account was disabled, or 0. A timestamp rather than a flag
    /// so that "when did this stop working" is answerable without a log.
    pub disabled: i64,
}

impl Account {
    pub fn enabled(&self) -> bool {
        self.disabled == 0
    }
}

/// A live session, and the account it belongs to.
#[derive(Debug, Clone)]
pub struct Session {
    pub digest: String,
    pub account: Account,
    pub issued: i64,
    pub expires: i64,
    pub last_seen: i64,
}

impl Session {
    /// Whether `last_seen` is old enough to be worth writing.
    ///
    /// Reads the clock rather than taking one, because the caller that needs
    /// this is the web server's extractor and the clock is this module's.
    pub fn stale(&self) -> bool {
        now() - self.last_seen >= TOUCH_AFTER
    }
}

/// The `site` schema: accounts, credentials and sessions.
///
/// Holds `&self` for every operation, like `Store` and for the same reason —
/// the web server hands each request its own connection rather than sharing
/// one behind a mutex.
pub struct Site {
    conn: Db,
}

/// The provider name for a username and password. Discord and anything else
/// that arrives later is a different string in the same column, which is why
/// `credentials` is a table and not three columns on `accounts`.
pub const PASSWORD: &str = "password";

impl Site {
    /// Open the `site` schema on PostgreSQL and bring it up to date.
    pub fn open_pg(url: &str) -> Result<Site> {
        Site::open_pg_in(url, SCHEMA)
    }

    /// The same, in a schema the caller names.
    ///
    /// Private, and it stays private: the tests need a throwaway namespace
    /// per run, and nothing else has any business pointing this at a schema
    /// that is not `site`. Making it public would give somebody a way to put
    /// the accounts in `game`, which is the one thing this module exists to
    /// prevent -- so the ability to name a schema is exactly as wide as the
    /// module, and no wider.
    fn open_pg_in(url: &str, schema: &str) -> Result<Site> {
        let conn =
            Db::open_pg(url, schema).with_context(|| format!("opening the {schema} schema"))?;
        let site = Site { conn };
        site.migrate()?;
        Ok(site)
    }

    /// Whether this connection is still worth returning to a pool.
    /// See [`crate::store::db::Db::is_usable`].
    pub fn is_usable(&self) -> bool {
        self.conn.is_usable()
    }

    /// A second connection to a schema somebody has already migrated.
    ///
    /// Separate from [`Site::open_pg`] because the pool opens one of these
    /// per request and the migration is not work to repeat sixty times a
    /// minute. It is also the honest shape: a reader that migrates is a
    /// reader that can change the database, which is not what a pool should
    /// be able to do.
    pub fn reader_pg(url: &str) -> Result<Site> {
        let conn =
            Db::open_pg(url, SCHEMA).with_context(|| format!("opening the {SCHEMA} schema"))?;
        Ok(Site { conn })
    }

    /// A throwaway `site` schema on the test database, migrated.
    pub fn scratch() -> Result<Site> {
        let s = crate::pg::Scratch::new("site", false)?;
        let site = Site {
            conn: Db::open_scratch(s)?,
        };
        site.migrate()?;
        Ok(site)
    }

    /// Build the schema.
    ///
    /// # Why this is a migration and `Store`'s is not
    ///
    /// `Store::migrate` can be `CREATE TABLE IF NOT EXISTS` and nothing else,
    /// because a shape change there is applied by throwing the database away
    /// and importing the bundles again. There is nothing to throw away here.
    /// So the version is recorded and each step runs once, in order, forever.
    ///
    /// Step 1 is below. When there is a step 2 it is appended, never edited:
    /// a deployed database has already run step 1 and will not run it again,
    /// so a column added by editing step 1 exists only on databases created
    /// after the edit. That is the classic way a migration system lies, and
    /// the only defence is the rule.
    fn migrate(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS site_meta (
                 key   TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             )",
        )?;
        let at: i64 = self
            .conn
            .query_row(
                "SELECT value FROM site_meta WHERE key = 'schema_version'",
                &[],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);

        if at < 1 {
            self.conn.execute_batch(STEP_1)?;
            self.set_version(1)?;
        }
        if at < 2 {
            self.conn.execute_batch(STEP_2)?;
            self.set_version(2)?;
        }
        if at < 3 {
            self.conn.execute_batch(STEP_3)?;
            self.set_version(3)?;
        }
        if at < 4 {
            self.conn.execute_batch(STEP_4)?;
            self.set_version(4)?;
        }
        if at < 5 {
            self.conn.execute_batch(STEP_5)?;
            self.set_version(5)?;
        }
        if at < 6 {
            self.conn.execute_batch(STEP_6)?;
            self.set_version(6)?;
        }
        if at < 7 {
            self.conn.execute_batch(STEP_7)?;
            self.set_version(7)?;
        }
        if at < 8 {
            self.conn.execute_batch(STEP_8)?;
            self.set_version(8)?;
        }
        if at < 9 {
            self.conn.execute_batch(STEP_9)?;
            self.set_version(9)?;
        }
        debug_assert_eq!(
            self.schema_version()?,
            STEPS,
            "a migration step was added without STEPS being raised"
        );
        Ok(())
    }

    fn set_version(&self, v: i64) -> Result<()> {
        // Written as delete-then-insert rather than an upsert because the two
        // engines spell `ON CONFLICT ... DO UPDATE` compatibly but SQLite
        // only learned it in 3.24, and this is a two-statement operation that
        // runs once per migration step. There is nothing to optimise.
        self.conn
            .execute("DELETE FROM site_meta WHERE key = 'schema_version'", &[])?;
        self.conn.execute(
            "INSERT INTO site_meta (key, value) VALUES ('schema_version', $1)",
            &params![v.to_string()],
        )?;
        Ok(())
    }

    /// What migration step the schema is at. For the admin CLI and the tests.
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM site_meta WHERE key = 'schema_version'",
                &[],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0))
    }
}

#[cfg(test)]
mod tests;

/// The schema itself: what `Site::migrate` builds, and the paths that need
/// a namespace this module names rather than one `Site::scratch` made.
///
/// A second module from when the tests above ran on SQLite and only these
/// reached PostgreSQL (until 23 Sep 2026). Everything is on PostgreSQL now;
/// the split is kept because these tests are about the migration and the
/// namespace, which the ones above take as given.
#[cfg(test)]
mod pg_tests;
