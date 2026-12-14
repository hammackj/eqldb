//! The site's database: bundles in, pages out.
//!
//! # How facts accumulate
//!
//! Every row belongs to the contributor who asserted it, and a bundle is a
//! contributor's complete statement of what they know (see [`crate::bundle`]).
//! Ingest therefore deletes everything that contributor previously said and
//! writes the new bundle in its place. That single rule is what keeps the
//! arithmetic honest:
//!
//! * Re-uploading is free and idempotent. The same machine exporting twice in
//!   an hour does not double its own kill counts, which is exactly what would
//!   happen if bundles were merged rather than substituted — the export is
//!   drawn from a cumulative history, so the second bundle *contains* the
//!   first.
//! * Two different people's observations add up, because they are genuinely
//!   different kills.
//!
//! # What the queries refuse to do
//!
//! Aggregation sums counts and takes the extremes of ranges. It never divides,
//! and it never averages an average. A drop page reports sightings and kills
//! side by side and leaves the division to a reader who can say what they mean
//! by it; a creature's health median is dropped rather than blended when more
//! than one contributor supplied it, because three medians do not make a
//! median.

use anyhow::{Context, Result};
use eqlparser_core::recipe::{Component, Recipe};
// The store speaks through `db`: `params!` builds `db::Val`s and
// `optional()` is the one for `db::Result`.
use crate::db_params as params;
use db::Optional as _;

use db::Db;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::aa::aa_key;
use crate::bundle::{Bundle, FactionHit};
use std::collections::BTreeMap;

/// A zone key with a leading "the " folded off.
///
/// The expansion catalogue and the game do not always agree about the
/// article: the catalogue says "Steamfont Mountains" where a log says "The
/// Steamfont Mountains". That much is mechanical and safe to fold.
///
/// What it does NOT do is guess at the rest. The catalogue's "North Ro" is a
/// log's "North Desert of Ro", and its single "Freeport" is three zones in
/// the game. Those need somebody to write the pairs down; inventing them from
/// a similarity score would put zones in expansions they were never in, and
/// look exactly as confident as the ones that are right.
/// A macro rather than a `const` so the ORDER BY can `concat!` it into a
/// `&'static str`. A constant beside a query that spells the number out again
/// documents a boundary the query need not agree with; this one cannot
/// disagree, because there is only the one copy.
macro_rules! not_a_level {
    () => {
        "250"
    };
}
pub struct Store {
    conn: Db,
    /// Whether to serve things that have not been released yet.
    ///
    /// False everywhere by default, so forgetting to set it shows less
    /// rather than more. The dev server turns it on; production never does.
    show_unpublished: bool,
}

/// The number in `Jewelcrafting (250)`, where the name ends in one.
///
/// What separates a rung of a ladder from an achievement that merely starts
/// with the same words. It used to be `GLOB '<skill> ([0-9]*)'`, which is
/// SQLite's alone; the same question is asked here, next to the sort that was
/// already reading the number out.
fn rung(name: &str) -> Option<i64> {
    let (_, rest) = name.rsplit_once(" (")?;
    rest.strip_suffix(')')?.parse::<i64>().ok()
}

/// Make a value literal inside a LIKE pattern.
///
/// A skill name arrives from a URL, and `%` in it would widen `<skill> (%)`
/// into something that matches far more than a ladder. Paired with
/// `ESCAPE '\\'` at the call site.
fn like_literal(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Where the site database lives: a PostgreSQL URL and the schema to read.
///
/// One value rather than a URL threaded through every caller, because the
/// schema travels with it -- the promote step is a rename, so which schema a
/// connection reads is part of where the database is.
///
/// It was an enum with a SQLite path beside this until EQLDB-179.
#[derive(Clone)]
pub struct Source {
    pub url: String,
    pub schema: String,
}

/// By hand, because the derived one printed `url` whole, password and all,
/// to anything that reached for `{:?}` (EQLDB-285).
impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.describe())
    }
}

/// The schema a PostgreSQL store reads unless told otherwise.
///
/// `game` is the live one; an import builds `game_next` and the promote step
/// renames. See [`crate::pg`].
pub const DEFAULT_SCHEMA: &str = "game";

impl Source {
    /// Read a database URL, as `$EQLDB_DATABASE` gives it.
    ///
    /// Anything that is not a `postgresql://` URL is refused by name. Every
    /// binary here took a SQLite path in the same place until EQLDB-179, and
    /// a path given now is somebody's muscle memory or an old unit file: the
    /// useful answer is where the database went, not "connection refused".
    pub fn parse(s: &str, schema: &str) -> Result<Source> {
        if s.starts_with("postgres://") || s.starts_with("postgresql://") {
            Ok(Source {
                url: s.to_string(),
                schema: if schema.is_empty() {
                    DEFAULT_SCHEMA.to_string()
                } else {
                    schema.to_string()
                },
            })
        } else if s.is_empty() {
            anyhow::bail!(
                "no database. Set EQLDB_DATABASE to the site's postgresql:// URL \
                 (deploy/deploy.dev.env's DEPLOY_DB is the build box's)."
            )
        } else {
            // Not quoted back: whatever it is, it may hold a password.
            anyhow::bail!(
                "the database setting is not a postgresql:// URL. The site database \
                 is PostgreSQL only since EQLDB-179; there is no SQLite site \
                 database any more."
            )
        }
    }

    /// Say where this is without saying the password.
    ///
    /// A URL carries a credential and this string reaches logs and the
    /// startup line, so it names the host and the schema and nothing else.
    pub fn describe(&self) -> String {
        format!(
            "{} schema {}",
            crate::pg::describe_url(&self.url),
            self.schema
        )
    }

    /// A connection that may write.
    pub fn open(&self) -> Result<Store> {
        Store::open_pg(&self.url, &self.schema, false)
    }

    /// A connection that writes `game` data, inside the rebuild fence.
    ///
    /// Refused while a rebuild holds [`crate::pg::REBUILD_FENCE`]. What it
    /// wrote would land in the schema being replaced, and the worker would
    /// mark the bundle ingested (EQLDB-294). Held until this process's
    /// connection closes, so the rebuild waits for an ingest already running.
    pub fn open_writer(&self) -> Result<Store> {
        let store = self.open()?;
        crate::pg::enter_write_fence(&store.conn)?;
        Ok(store)
    }

    /// A second connection to a database somebody has already opened.
    pub fn reader(&self, show_unpublished: bool) -> Result<Store> {
        Store::open_pg(&self.url, &self.schema, show_unpublished)
    }
}

impl Store {
    /// A store on PostgreSQL, reading the schema named by `schema`.
    ///
    /// No migration: the schema is `schema.pg.sql`, applied whole to a fresh
    /// namespace by `--pg-build` and promoted by rename. See [`crate::pg`].
    pub fn open_pg(url: &str, schema: &str, show_unpublished: bool) -> Result<Store> {
        Ok(Store {
            conn: Db::open_pg(url, schema)?,
            show_unpublished,
        })
    }

    /// A store of its own on the test database, holding the `game` tables
    /// and nothing in them. Dropped with the last connection to it.
    ///
    /// This is what the tests stand on. It was `in_memory`, a SQLite
    /// database, until 23 Sep 2026: the suite proved an engine production
    /// does not run. See [`crate::pg::test_url`] for what happens without a
    /// test database.
    pub fn scratch() -> Result<Store> {
        let s = crate::pg::Scratch::new("store", true)?;
        Ok(Store {
            conn: Db::open_scratch(s)?,
            show_unpublished: false,
        })
    }

    /// A second connection to the same scratch store, as a web server and an
    /// import each hold one.
    pub fn another(&self, show_unpublished: bool) -> Result<Store> {
        let conn = self
            .conn
            .another_scratch()
            .ok_or_else(|| anyhow::anyhow!("another() is for a scratch store"))??;
        Ok(Store {
            conn,
            show_unpublished,
        })
    }

    /// Whether this connection is still worth returning to a pool.
    /// See [`crate::store::db::Db::is_usable`].
    pub fn is_usable(&self) -> bool {
        self.conn.is_usable()
    }
}

impl Store {
    // ---------------------------------------------------------------- ingest

    /// Read a log off this machine's disk into the database.
    ///
    /// No parser process, no second database, no HTTP. What is new since the
    /// last read is found with [`crate::uploads`] — the identity is the first
    /// 64 KiB and the digest covers everything already counted, so an append
    /// is checked rather than assumed — and understood with
    /// [`crate::logread`].
    ///
    /// Only spell grants so far. This is the first phase of taking the
    /// ingestion off eqlparserd, and grants are the right thing to prove it
    /// with: they need no encounter attribution, but they *do* need state
    /// carried across runs, which is the part a byte offset alone gets wrong.
    ///
    /// Idempotent by the nature of what it writes. A grant row is
    /// `(contributor, spell, level)` with a count, and the count comes from
    /// the rows already held plus what this span added — so reading the same
    /// span twice is prevented by the offset rather than tolerated by the
    /// arithmetic. Where the offset cannot help, it is because the span was
    /// held back, and a held-back span has written nothing.
    pub fn read_log(&mut self, path: &std::path::Path, who: &str, now: i64) -> Result<LogRead> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        // The whole-file digest is not wanted: what gets stored covers the
        // settled span, which is usually shorter.
        let (log_key, _, size) = crate::uploads::fingerprint(path)?;

        let tx = self.conn.transaction()?;
        // One reader at a time per contributor. Two runs over the same log
        // would otherwise both read from the same offset, both add the span's
        // grants, and leave one progress row behind them: every grant counted
        // twice, and nothing on file to say so.
        tx.execute(
            "SELECT pg_advisory_xact_lock(hashtext($1))",
            &params![format!("eqldb log_progress {who}")],
        )?;

        let mut held: Option<Progress> = tx
            .query_row(
                "SELECT bytes, digest, level FROM log_progress
                  WHERE contributor = $1 AND log_key = $2",
                &params![who, log_key],
                |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if held.is_none() {
            // A log read while it was shorter than the key prefix was keyed
            // on all of itself, so every append since has moved its key.
            // Find it by what was read instead: the row whose digest is this
            // file's prefix of the same length. The longest wins, and the row
            // takes the new key, so the next run finds it directly.
            if let Some((old_key, row)) = provisional_progress(&tx, who, path, size)? {
                tx.execute(
                    "UPDATE log_progress SET log_key = $3
                      WHERE contributor = $1 AND log_key = $2",
                    &params![who, old_key, log_key],
                )?;
                held = Some(row);
            }
        }
        let (had, from_level) = match &held {
            Some((b, _, lv)) => (*b, *lv),
            None => (0, 0),
        };

        let verdict = crate::uploads::classify_file(
            path,
            size,
            held.as_ref().map(|(b, d, _)| (*b, d.as_str())),
        )?;
        if let crate::uploads::Verdict::Diverged { had, differs_at } = verdict {
            anyhow::bail!(
                "{name} disagrees with what was already read from it, at or before \
                 byte {differs_at} of the {had} held. It shares a beginning with a \
                 log on file but was edited rather than appended to. Refusing \
                 rather than reading it as new, which would double every count it \
                 has already contributed."
            );
        }
        // Shorter has nothing past what is held, and reading on would store
        // the digest of a span the file no longer has.
        if matches!(
            verdict,
            crate::uploads::Verdict::Unchanged { .. } | crate::uploads::Verdict::Shorter { .. }
        ) {
            tx.commit()?;
            return Ok(LogRead {
                name,
                log_key,
                read: 0,
                settled: 0,
                grants: 0,
                level: from_level,
            });
        }

        // Only the tail. `had` is where the last run's understanding ended,
        // which is not always where its reading did.
        let mut file = std::fs::File::open(path)?;
        if had > 0 {
            use std::io::Seek;
            file.seek(std::io::SeekFrom::Start(had))?;
        }
        let mut span = Vec::new();
        {
            use std::io::Read;
            file.read_to_end(&mut span)?;
        }

        let scan = crate::logread::scan(&span, from_level);
        for g in &scan.grants {
            tx.execute(
                "INSERT INTO spell_grants (contributor, spell, spell_key, level, observations)
                 VALUES ($1, $2, $3, $4, 1)
                 ON CONFLICT(contributor, spell_key, level)
                 DO UPDATE SET observations = spell_grants.observations + 1",
                &params![who, g.spell.trim(), key(&g.spell), g.level],
            )?;
        }
        // Progress stops at what could be placed, not at what was read.
        tx.execute(
            "INSERT INTO log_progress
                 (contributor, log_key, name, bytes, digest, level, read_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7)
             ON CONFLICT (contributor, log_key) DO UPDATE SET
                    name = excluded.name,
                    bytes = excluded.bytes,
                    digest = excluded.digest,
                    level = excluded.level,
                    read_at = excluded.read_at",
            &params![
                who,
                log_key,
                name,
                (had + scan.settled as u64) as i64,
                crate::uploads::prefix_digest(path, had + scan.settled as u64)?,
                scan.level,
                now
            ],
        )?;
        tx.commit()?;

        Ok(LogRead {
            name,
            log_key,
            read: span.len(),
            settled: scan.settled,
            grants: scan.grants.len(),
            level: scan.level,
        })
    }

    // ----------------------------------------------------------------- pages

    /// The servers a game has evidence for, with their rules.
    ///
    /// Ordered so the picker is stable: by display name. A game with one
    /// server needs no choice offered, which is what EverQuest Legends is.
    /// Servers for the picker: only the ones with evidence behind them.
    /// Every server, for the picker.
    ///
    /// It used to offer only the ones something had been observed on, which
    /// meant a reader could not say "show me Vaniki" until somebody had
    /// already played there — and the whole point of choosing a server is to
    /// ask what its ruleset does. All of them are offered; the ones with
    /// nothing behind them yet say so.
    pub fn servers(&self) -> Result<Vec<ServerView>> {
        self.servers_inner(true)
    }

    /// Every server the registry lists, for the servers page.
    pub fn servers_all(&self) -> Result<Vec<ServerView>> {
        self.servers_inner(true)
    }

    fn servers_inner(&self, all: bool) -> Result<Vec<ServerView>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.server, s.display, s.ruleset,
                    COALESCE(r.display, s.ruleset),
                    COALESCE(r.random_loot, 0),
                    s.client_ruleset, s.expansion, s.true_box, s.all_access,
                    s.free_trade, s.observed
             FROM servers s
             LEFT JOIN rulesets r ON r.id = s.ruleset
             WHERE ($1 OR s.observed = 1)
             ORDER BY s.display",
        )?;
        let rows = stmt
            .query_map(&params![all as i64], |r| {
                Ok(ServerView {
                    on: false,
                    server: r.get(0)?,
                    display: r.get(1)?,
                    ruleset: r.get(2)?,
                    ruleset_display: r.get(3)?,
                    random_loot: r.get::<_, i64>(4)? != 0,
                    client_ruleset: r.get(5)?,
                    expansion: r.get(6)?,
                    true_box: r.get::<_, i64>(7)? != 0,
                    all_access: r.get::<_, i64>(8)? != 0,
                    free_trade: r.get::<_, i64>(9)? != 0,
                    observed: r.get::<_, i64>(10)? != 0,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Which ruleset a server plays by, or `None` if it is not one we know.
    pub fn ruleset_of(&self, server: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT ruleset FROM servers WHERE server = $1",
                &params![server.trim().to_lowercase()],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Mark the spells nobody can obtain, so the lists stop offering them.
    ///
    /// The client's file is not a list of what a character can learn. It is
    /// every spell the engine has ever held, and that includes entries cut
    /// before release, replaced by a later version, or never attached to a
    /// trainer, a merchant or a drop. Six Bard level 1 "Chant of" entries are
    /// the reported case: Chant of Battle is the real one and is on eqlwiki;
    /// Chant of Chaos, Flame, Frost, Magic, Plague and Venom are not, in this
    /// game or in classic EverQuest.
    ///
    /// Hidden rather than deleted. `/spell/{id}` keeps answering, because an
    /// id that resolved yesterday should resolve today, and because the
    /// judgement here is about the game as it stands — a spell wired up in a
    /// later patch needs a page to have existed at.
    ///
    /// **Marks, never unmarks.** Every load sets `obtainable = 1` first, so a
    /// spell removed from the file comes back rather than staying hidden by a
    /// decision nobody can now see. That makes the file the whole statement,
    /// the way a bundle is.
    pub fn mark_unobtainable(&mut self, file: &UnobtainableFile) -> Result<(usize, usize)> {
        check_file_game(&file.game, "the unobtainable spell list")?;
        let tx = self.conn.transaction()?;
        let out = Self::write_unobtainable(&tx, file)?;
        tx.commit()?;
        Ok(out)
    }

    pub(crate) fn write_unobtainable(
        tx: &db::Tx<'_>,
        file: &UnobtainableFile,
    ) -> Result<(usize, usize)> {
        tx.execute(
            "UPDATE spells SET obtainable = 1 WHERE obtainable <> 1",
            &[],
        )?;
        let (mut marked, mut absent) = (0usize, 0usize);
        {
            let mut find = tx.prepare("SELECT name FROM spells WHERE id = $1")?;
            let mut mark = tx.prepare("UPDATE spells SET obtainable = 0 WHERE id = $1")?;
            for row in &file.spells {
                let have: Option<String> =
                    find.query_row(&params![row.id], |r| r.get(0)).optional()?;
                let Some(have) = have else {
                    // Not an error: the list is maintained against one client
                    // and the database may be loaded from another, or from
                    // none yet.
                    absent += 1;
                    continue;
                };
                // The name is a checksum on the id. A patch that renumbers
                // spells would otherwise silently hide whatever moved into
                // 22486, and the symptom — one arbitrary spell missing from
                // the lists — is not one anybody would trace back to here.
                anyhow::ensure!(
                    row.name.trim().is_empty() || key(&row.name) == key(&have),
                    "the unobtainable list says {} is {:?}, but this database has {:?}. \
                     Refusing to mark it: either the list is stale or the ids have \
                     moved, and marking the wrong spell is invisible once done",
                    row.id,
                    row.name,
                    have,
                );
                marked += mark.execute(&params![row.id])?;
            }
        }
        Ok((marked, absent))
    }

    /// Serve unreleased things as well. The dev server only.
    pub fn show_unpublished(&mut self, yes: bool) {
        self.show_unpublished = yes;
    }

    /// The released-only condition on a quest, or nothing in dev mode.
    ///
    /// One string, used by every quest reader and by the counts, so a quest
    /// held back cannot come out through a zone page or a census total while
    /// its own page 404s. `q` is the quests table.
    ///
    /// **Both marks are required.** Publishing says a quest is ready to be
    /// shown and verifying says somebody has run it against the game, and a
    /// walkthrough that is public and unchecked is the one combination worth
    /// preventing: it is indistinguishable on the page from one somebody
    /// stood behind. 58 of the 60 published quests were Sky imports nobody
    /// had walked through.
    ///
    /// So the gate is the conjunction rather than a habit to remember.
    /// Verifying a quest that is not published still shows nothing, which is
    /// the right way round — the editorial decision to show it stays
    /// separate from the factual one that it is correct.
    /// The recipe release gate. See [`keys::RecipeGate`].
    ///
    /// Recipes are held back the way quests are, and for a sharper reason: a
    /// combine in a log yields a *name* and a floor on the ingredients, which
    /// is enough to list a recipe the site cannot actually state. Collecting
    /// those is worth doing; publishing them unreviewed is the site asserting
    /// a recipe nobody has established.
    /// The raid release gate.
    ///
    /// Decided 24 Aug 2026: raids go through the same drafting gate recipes
    /// and quests do. A raid is a stated thing, and stating it is not the
    /// same act as publishing it — the six on file were written in one
    /// sitting and none of them has been read back against the game.
    ///
    /// Keyed on `raid_key`, which is the raid's own name and stable: unlike a
    /// recipe's id it is not derived from the contents, so correcting an
    /// encounter list does not detach the mark.
    fn raid_gate(&self) -> String {
        if self.show_unpublished {
            return String::new();
        }
        " AND EXISTS (SELECT 1 FROM published p
                       WHERE p.kind = 'raid' AND p.key = r.raid_key)
          AND EXISTS (SELECT 1 FROM published v
                       WHERE v.kind = 'raid-verified' AND v.key = r.raid_key)"
            .to_string()
    }

    fn recipe_gate(&self) -> keys::RecipeGate {
        keys::RecipeGate::new(self.show_unpublished)
    }

    fn published_only(&self) -> &'static str {
        if self.show_unpublished {
            ""
        } else {
            " AND EXISTS (SELECT 1 FROM published p
                          WHERE p.kind = 'quest' AND p.key = q.name_key)
              AND EXISTS (SELECT 1 FROM published v
                          WHERE v.kind = 'quest-verified' AND v.key = q.name_key)"
        }
    }

    /// The game's own spelling of a skill, from whichever table knows it.
    ///
    /// Ungated on purpose. The tradeskill page used to take its heading from
    /// the rows it was about to draw, which was right while a page with no
    /// rows was a rarity. Holding recipes back for review makes an empty page
    /// the ordinary case, and the fallback was the URL segment -- so every
    /// unreleased skill was titled `alchemy`. What a skill is *called* is not
    /// something the release gate has any opinion about.
    ///
    /// `None` when nothing on file names it, which is the caller's cue to
    /// keep whatever it already had rather than print an empty heading.
    pub fn skill_display_name(&self, skill: &str) -> Result<Option<String>> {
        let k = key(skill);
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT skill FROM (
                     SELECT skill, skill_key FROM skills_seen
                     UNION ALL SELECT skill, skill_key FROM recipes
                     UNION ALL SELECT skill, skill_key FROM observed_recipes)
                  WHERE skill_key = $1 AND skill <> '' LIMIT 1",
                &params![k],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found)
    }

    /// Every key the site routes a page on, and the kind of page it is.
    ///
    /// One list, because the slug index is built from it and so is the check
    /// that no two pages want the same address. Those two have to be asking
    /// about the same set or the check proves nothing about what is served.
    ///
    /// The three bespoke ones come first because their key sets are folded
    /// expressions rather than columns — an item's key is `ITEM_KEYS` across
    /// six tables, and a creature's has the `Hunter of %` arm that lives
    /// outside `NPC_KEYS`. The rest each keep their key in a column.
    ///
    /// Spells, recipes and patches are not here: they are addressed by a
    /// numeric id or a date, which needs no slug.
    pub fn page_keys(&self, live: &[&str]) -> Result<Vec<(&'static str, String)>> {
        let mut out: Vec<(&'static str, String)> = Vec::new();
        // The achievements from the list the page itself answers from, not
        // from the window's table: the page hides an achievement rooted in an
        // expansion this server does not run, and the Traveler or Explorer
        // of a zone group the zone list hides. Read from the table, the index
        // offered all of them, and `/patch/2026-09-15` linked four that were
        // withdrawn that day -- each a 404, on production. One list, so the
        // two cannot disagree again.
        let achievements: std::collections::BTreeSet<String> = self
            .achievements(live)?
            .into_iter()
            .map(|a| key(&a.name))
            .collect();
        for (kind, keys) in [
            ("item", self.item_page_keys()?),
            ("npc", self.npc_page_keys()?),
            ("zone", self.zone_page_keys()?),
            ("achievement", achievements),
        ] {
            out.extend(keys.into_iter().map(|k| (kind, k)));
        }

        const COLUMNS: &[(&str, &str)] = &[
            ("quest", "SELECT DISTINCT name_key FROM quests"),
            // Both sources, for the same reason the tradeskills need both.
            // `factions` is the client's own table and the game uses more
            // factions than it lists: `Clan Grikbar` and `Frogloks of
            // Kunark` are named by the client itself, in the line that says
            // your standing with them moved, and appear in no faction file
            // it ships. The list showed them and linked them, and the link
            // 404'd -- the slug never resolved back to a name, so
            // `clan_grikbar` reached the lookup with its underscore still
            // in it.
            //
            // A faction the game adjusted is a faction. The catalogue adds
            // the starting standings and the category; it is not what makes
            // one real.
            (
                "faction",
                "SELECT DISTINCT name_key FROM factions
                         UNION SELECT faction_key FROM faction_hits
                          WHERE faction_key <> ''
                         UNION SELECT faction_key FROM turnins
                          WHERE faction_key <> ''",
            ),
            ("aa", "SELECT DISTINCT name_key FROM aa"),
            ("ability", "SELECT DISTINCT name_key FROM abilities"),
            ("skill", "SELECT DISTINCT skill_key FROM skills_seen"),
            // Both sources. Reading the book alone left Blacksmithing and
            // Brewing out of the slug index, so they were addressed by their
            // encoded display name while Alchemy — the one skill with a book
            // recipe — had a slug.
            (
                "tradeskill",
                "SELECT DISTINCT skill_key FROM recipes
                            UNION SELECT skill_key FROM observed_recipes
                             WHERE skill_key <> ''",
            ),
            // From the stamp on the items, not from the `expansions` table,
            // which is a display-order list and is empty here. What has a
            // page is what something was stamped with.
        ];
        // Its key is computed in the query rather than read from a key
        // column, so it is built with the same rule the rest are stored by.
        let expansion = format!(
            "SELECT DISTINCT {} FROM item_expansion",
            sql_key("expansion")
        );
        for (kind, sql) in COLUMNS
            .iter()
            .map(|(k, q)| (*k, q.to_string()))
            .chain(std::iter::once(("expansion", expansion)))
        {
            let mut stmt = self.conn.prepare(&sql)?;
            for k in stmt.query_map(&[], |r| r.get::<_, String>(0))? {
                let k = k?;
                if !k.trim().is_empty() {
                    out.push((kind, k));
                }
            }
        }
        Ok(out)
    }

    /// Two pages of one kind that want the same address.
    ///
    /// A slug drops characters, so this is the question the strict character
    /// set has to survive. It comes back empty today across every kind, and
    /// it is asked rather than assumed because the answer depends on the
    /// names in the database rather than on anything in the code: one new
    /// item called `Backpack!` would make it non-empty.
    pub fn slug_clashes(&self, live: &[&str]) -> Result<Vec<(&'static str, String, Vec<String>)>> {
        let mut by: std::collections::BTreeMap<(&'static str, String), Vec<String>> =
            Default::default();
        for (kind, key) in self.page_keys(live)? {
            by.entry((kind, crate::slug::slug(&key)))
                .or_default()
                .push(key);
        }
        Ok(by
            .into_iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|((kind, s), v)| (kind, s, v))
            .collect())
    }

    /// How many logs this contributor has on the site.
    ///
    /// What an ingest from them would replace, which is the question a caller
    /// building a partial bundle needs answered before it builds one.
    pub fn logs_for(&self, contributor: &str) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM logs WHERE contributor = $1",
            &params![contributor],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }
}

impl Store {
    /// Replace one game's faction catalogue.
    ///
    /// Per game and never across: EverQuest and EverQuest Legends ship
    /// different factions, and the two share neither ids nor names reliably.
    /// The file says which game it is and only that game's rows are touched,
    /// so loading one cannot disturb the other.
    pub fn load_factions(&mut self, file: &FactionFile) -> Result<usize> {
        check_file_game(&file.game, "the faction catalogue")?;
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM factions", &[])?;
        tx.execute("DELETE FROM faction_base", &[])?;

        for f in &file.factions {
            tx.execute(
                "INSERT INTO factions
                 (id, name, name_key, floor, ceiling, category)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (id) DO UPDATE SET
                        name = excluded.name,
                        name_key = excluded.name_key,
                        floor = excluded.floor,
                        ceiling = excluded.ceiling,
                        category = excluded.category",
                &params![f.id, f.name, key(&f.name), f.floor, f.ceiling, f.category],
            )?;
            for e in &f.starting {
                tx.execute(
                    "INSERT INTO faction_base
                     (faction, who, kind, adjust) VALUES ($1,$2,$3,$4)
                     ON CONFLICT (faction, who) DO UPDATE SET
                            kind = excluded.kind,
                            adjust = excluded.adjust",
                    &params![f.id, e.who, e.kind, e.adjust],
                )?;
            }
        }
        tx.commit()?;
        Ok(file.factions.len())
    }

    /// Replace one game's achievement catalogue. Per game, as above.
    pub fn load_achievements(&mut self, file: &AchievementFile) -> Result<usize> {
        check_file_game(&file.game, "the achievement catalogue")?;
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM achievement_catalogue", &[])?;
        tx.execute("DELETE FROM achievement_steps", &[])?;

        for a in &file.achievements {
            tx.execute(
                "INSERT INTO achievement_catalogue
                 (id, name, name_key, description, points, category, path, root)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                 ON CONFLICT (id) DO UPDATE SET
                        name = excluded.name,
                        name_key = excluded.name_key,
                        description = excluded.description,
                        points = excluded.points,
                        category = excluded.category,
                        path = excluded.path,
                        root = excluded.root",
                &params![
                    a.id,
                    a.name,
                    key(&a.name),
                    a.description,
                    a.points,
                    a.category,
                    serde_json::to_string(&a.path)?,
                    // The outermost category, in a column of its own.
                    //
                    // It was `json_extract(path, '$[0]')` at both places that
                    // wanted it -- SQLite's spelling, and one of them runs in
                    // the nav's census on every page of the site. A column
                    // costs nothing to fill and can be indexed, which JSON
                    // dug out at read time cannot.
                    a.path.first().cloned().unwrap_or_default()
                ],
            )?;
            for (seq, s) in a.components.iter().enumerate() {
                tx.execute(
                    "INSERT INTO achievement_steps
                     (achievement, seq, idx, kind, value, text, optional)
                     VALUES ($1,$2,$3,$4,$5,$6,$7)
                     ON CONFLICT (achievement, seq) DO UPDATE SET
                            idx = excluded.idx,
                            kind = excluded.kind,
                            value = excluded.value,
                            text = excluded.text,
                            optional = excluded.optional",
                    &params![
                        a.id,
                        seq as i64,
                        s.index,
                        s.kind,
                        s.value,
                        s.text,
                        s.optional as i64
                    ],
                )?;
            }
        }
        tx.commit()?;
        Ok(file.achievements.len())
    }
}

/// A log's progress row: bytes settled, their digest, the level reached.
type Progress = (u64, String, i64);

/// The progress row of a log first read while shorter than the key prefix.
///
/// Its key was the hash of the whole short file, so it cannot be found by the
/// key the longer file has now. What can be checked is the digest: a row whose
/// `bytes` is still under the prefix, and whose digest is this file's first
/// `bytes`, recorded the same bytes this file begins with. The longest such row
/// is the one this log grew from.
fn provisional_progress(
    tx: &db::Tx<'_>,
    who: &str,
    path: &std::path::Path,
    size: u64,
) -> Result<Option<(String, Progress)>> {
    let mut stmt = tx.prepare(
        "SELECT log_key, bytes, digest, level FROM log_progress
          WHERE contributor = $1 AND bytes > 0 AND bytes < $2 AND bytes <= $3
          ORDER BY bytes DESC",
    )?;
    let rows: Vec<(String, u64, String, i64)> = stmt
        .query_map(
            &params![who, crate::uploads::KEY_PREFIX as i64, size as i64],
            |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64, r.get(2)?, r.get(3)?)),
        )?
        .collect::<std::result::Result<_, _>>()?;
    for (key, bytes, digest, level) in rows {
        if crate::uploads::prefix_digest(path, bytes)? == digest {
            return Ok(Some((key, (bytes, digest, level))));
        }
    }
    Ok(None)
}

/// Refuse a catalogue file describing a game this site does not hold.
///
/// The spell database, the item catalogue and the client's faction and
/// achievement tables arrive as files rather than as bundles, because they are
/// not anybody's observation — they are what the client ships. Each one still
/// names its game, and for the same reason a bundle does: the two games ship
/// different tables, the files are otherwise indistinguishable, and loading
/// EverQuest's into eqldb would replace this game's catalogue with the other
/// one's in a single command.
///
/// The same check as [`Bundle::check_game`](crate::bundle::Bundle::check_game),
/// against the same constant. It reads a tag rather than a column because
/// there is exactly one of these per file — which is what the game column on
/// every row was, once the site stopped serving two games.
/// The item catalogue is the one file allowed to describe the other game.
///
/// Everything else `check_file_game` guards is a *claim about this game* —
/// a bundle, a wiki spell list, an unobtainable list — and one describing
/// EverQuest would be publishing another game's facts as this one's. The item
/// catalogue is not a claim. It is the community's collection, held as
/// reference, and the site shows a row from it only for an item eqldb has
/// independently met through a dump, a tooltip or a log. It cannot introduce
/// an item; it can only explain one already known to exist.
///
/// And EverQuest is where Legends' items come from. Measured rather than
/// assumed, against the 350 ungraded tooltip readings on file: 288 of them
/// appear in the EverQuest collection, and of the 83 where both sides state
/// an AC, **83 agree and none differ**. The 62 it does not carry are
/// Legends' own additions, which the gate would never show from it anyway.
///
/// Graded readings are deliberately not part of that measurement. A Legends
/// `+4` is a different set of numbers from the base item and the collection
/// has no such concept, so comparing them would be comparing two things.
///
/// Anything that is not one of those two games is still refused: this is a
/// statement about EverQuest and Legends sharing an item base, not a licence
/// to load any file at all.
fn check_catalogue_game(raw: &str) -> Result<()> {
    let declared = raw.trim();
    anyhow::ensure!(
        !declared.is_empty(),
        "the item catalogue does not say which game it describes"
    );
    let known = eqlparser_core::game::Game::parse(declared).with_context(|| {
        format!("the item catalogue is tagged game {declared:?}, which is not a game this knows")
    })?;
    anyhow::ensure!(
        matches!(
            known,
            eqlparser_core::game::Game::EverQuest | eqlparser_core::game::Game::EverQuestLegends
        ),
        "the item catalogue describes {known}, which shares no item base with {}",
        crate::bundle::SITE_GAME.label(),
    );
    Ok(())
}

pub fn check_file_game(raw: &str, what: &str) -> Result<()> {
    let declared = raw.trim();
    anyhow::ensure!(
        !declared.is_empty(),
        "{what} does not say which game it describes. Re-export it with a \
         current importer rather than assuming it is {}",
        crate::bundle::SITE_GAME.label(),
    );
    let known = eqlparser_core::game::Game::parse(declared).with_context(|| {
        format!("{what} is tagged game {declared:?}, which is not a game this knows")
    })?;
    anyhow::ensure!(
        known == crate::bundle::SITE_GAME,
        "{what} describes {known}, but this site holds {}. Loading it would \
         replace this game's catalogue with another game's",
        crate::bundle::SITE_GAME.label(),
    );
    Ok(())
}

/// The file `tools/import-item-catalogue.py` writes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemCatalogueFile {
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub items: Vec<CatalogueItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CatalogueItem {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub lore: String,
    #[serde(default)]
    pub icon: i64,
    #[serde(default)]
    pub itemtype: i64,
    #[serde(default)]
    pub slots: i64,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub weight: i64,
    #[serde(default)]
    pub req_level: i64,
    #[serde(default)]
    pub rec_level: i64,
    #[serde(default)]
    pub classes: i64,
    #[serde(default)]
    pub races: i64,
    #[serde(default)]
    pub stack_size: i64,
    #[serde(default)]
    pub no_drop: bool,
    #[serde(default)]
    pub no_drop_fv: bool,
    #[serde(default)]
    pub no_rent: bool,
    #[serde(default)]
    pub magic: bool,
    #[serde(default)]
    pub attunable: bool,
    #[serde(default)]
    pub prestige: bool,
    #[serde(default)]
    pub heirloom: bool,
    #[serde(default)]
    pub tradeskills: bool,
    #[serde(default)]
    pub stats: std::collections::BTreeMap<String, i64>,
    #[serde(default)]
    pub effects: std::collections::BTreeMap<String, i64>,
    #[serde(default)]
    pub augslots: Vec<i64>,
    #[serde(default)]
    pub submitter: String,
    #[serde(default)]
    pub verified: String,
    #[serde(default)]
    pub verified_by: String,
    #[serde(default)]
    pub collected: String,
}

/// What a catalogue row says about an item eqldb has met.
#[derive(Debug, Clone, Serialize)]
pub struct CatalogueEntry {
    pub id: i64,
    pub name: String,
    pub lore: String,
    pub icon: i64,
    pub weight: i64,
    pub req_level: i64,
    pub rec_level: i64,
    pub stack_size: i64,
    pub no_drop: bool,
    pub no_drop_fv: bool,
    pub no_rent: bool,
    pub magic: bool,
    pub attunable: bool,
    pub prestige: bool,
    pub heirloom: bool,
    pub tradeskills: bool,
    pub stats: std::collections::BTreeMap<String, i64>,
    /// Effect name to the spell it is, resolved against the spell table.
    pub effects: Vec<(String, i64, String)>,
    pub augslots: Vec<i64>,
    pub submitter: String,
    pub verified: String,
    pub verified_by: String,
    pub source: String,
}

impl Store {}

/// What a patch changed, as `assets/patches.json` records it.
///
/// A separate file rather than part of the bundle: a patch is something the
/// *game* did, not something a contributor observed, so it does not belong to
/// anybody and an ingest must not clear it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PatchFile {
    #[serde(default)]
    pub note: String,
    pub patches: Vec<PatchRow>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchRow {
    pub label: String,
    pub date: String,
    #[serde(default)]
    pub previous: String,
    #[serde(default)]
    pub files_changed: u32,
    #[serde(default)]
    pub files_added: u32,
    #[serde(default)]
    pub files_removed: u32,
    /// Files under the game directory that moved without the patch moving
    /// them. Counted, never mixed into the three above.
    #[serde(default)]
    pub files_local: u32,
    /// What the game called this patch, where anybody wrote it down.
    ///
    /// The label is a pair of snapshot names and the date is lifted out of
    /// it; neither is the announcement. `Hotfix 09/02/2026` is what a reader
    /// looking for this patch has in hand, and nothing derives it.
    #[serde(default)]
    pub name: String,
    /// What the game said this patch was, in whatever words it said it.
    ///
    /// Everything else here is derived from comparing two client trees, and a
    /// diff cannot say *why*. Markdown is not parsed: the text is rendered as
    /// paragraphs and list items, because a patch note is prose and a line
    /// beginning `-` is a bullet, and anything more would be a templating
    /// language on a field nobody templates.
    ///
    /// Only ever added, exactly as `name` is. `import-patches.py` rewrites
    /// this file from the snapshots each run and carries no notes; blanking
    /// somebody's paragraph because the diff was re-run would be the quiet
    /// kind of loss.
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub spells_added: Vec<PatchSpell>,
    #[serde(default)]
    pub spells_removed: Vec<PatchSpell>,
    #[serde(default)]
    pub spells_changed: Vec<PatchSpellChange>,
    /// What the client's own wording did. `eqstr_us.txt` is where every
    /// string the game prints lives, the name of every skill among them, and
    /// a patch that renames one says so here. Empty for a patch compared
    /// against a snapshot that only fingerprinted the file.
    #[serde(default)]
    pub strings_added: Vec<PatchString>,
    #[serde(default)]
    pub strings_removed: Vec<PatchString>,
    #[serde(default)]
    pub strings_changed: Vec<PatchStringChange>,
    /// The same for `dbstr_us.txt`, which is a different file and a different
    /// question: spell descriptions, item lore and the text of a promotion
    /// live there rather than in `eqstr_us.txt`. Kept apart because one id
    /// carries several kinds of text and the pair is the key.
    #[serde(default)]
    pub dbstrings_added: Vec<PatchDbString>,
    #[serde(default)]
    pub dbstrings_removed: Vec<PatchDbString>,
    #[serde(default)]
    pub dbstrings_changed: Vec<PatchDbStringChange>,
    /// What the client's achievement table did. Where a withdrawal stops
    /// being an absence and becomes a record with a date on it.
    #[serde(default)]
    pub achievements_added: Vec<PatchAchievement>,
    #[serde(default)]
    pub achievements_removed: Vec<PatchAchievement>,
    #[serde(default)]
    pub achievements_changed: Vec<PatchAchievementChange>,
    /// Which files, not just how many. Absent from rows written before the
    /// names were kept, which is why the counts above are not derived from
    /// it -- an empty list beside a count of ten means nobody wrote them
    /// down, and that is worth being able to say.
    #[serde(default)]
    pub files: PatchFiles,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchAchievement {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub points: i64,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchAchievementChange {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub fields: Vec<PatchField>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchField {
    pub field: String,
    #[serde(default)]
    pub was: String,
    #[serde(default)]
    pub now: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchDbString {
    pub id: i64,
    /// The row's second field. One id holds several: a promotion is a title
    /// at 30 and its body at 31.
    #[serde(default, rename = "type")]
    pub kind: i64,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchDbStringChange {
    pub id: i64,
    #[serde(default, rename = "type")]
    pub kind: i64,
    #[serde(default)]
    pub was: String,
    #[serde(default)]
    pub now: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchString {
    pub id: i64,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchStringChange {
    pub id: i64,
    #[serde(default)]
    pub was: String,
    #[serde(default)]
    pub now: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchFiles {
    #[serde(default)]
    pub changed: Vec<String>,
    #[serde(default)]
    pub added: Vec<String>,
    #[serde(default)]
    pub removed: Vec<String>,
    /// Written where the game lives but not shipped with it: the client's own
    /// settings and logs, the patcher's bookkeeping, the player's dumps. Kept
    /// apart from the three above because they are not the patch's doing.
    #[serde(default)]
    pub local: Vec<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchSpell {
    pub id: i64,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchSpellChange {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub changes: Vec<PatchChange>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PatchChange {
    pub field: String,
    /// The change already rendered into a sentence — "Shadowknight 8 → 5".
    /// Done at import while both sides are in hand; see the tool's header.
    pub said: String,
}

/// One patch as a page wants it.
#[derive(Debug, Clone, Default)]
pub struct PatchView {
    pub label: String,
    pub date: String,
    pub previous: String,
    pub files_changed: u32,
    pub files_added: u32,
    pub files_removed: u32,
    pub files_local: u32,
    pub name: String,
    /// The announcement. Empty where nobody has written one.
    pub notes: String,
    pub added: Vec<(i64, String)>,
    pub removed: Vec<(i64, String)>,
    // A changed spell: its id, its name, and each field with what it now says.
    // Read in one place, the patch page.
    #[allow(clippy::type_complexity)]
    pub changed: Vec<(i64, String, Vec<(String, String)>)>,
    /// What the client's wording did, when the two snapshots both kept the
    /// string table. `(id, text)` for the first two, `(id, was, now)` for the
    /// third.
    pub strings_added: Vec<(i64, String)>,
    pub strings_removed: Vec<(i64, String)>,
    pub strings_changed: Vec<(i64, String, String)>,
    /// The same for the database strings. `(id, type, text)` for the first
    /// two, `(id, type, was, now)` for the third.
    pub dbstrings_added: Vec<(i64, i64, String)>,
    pub dbstrings_removed: Vec<(i64, i64, String)>,
    pub dbstrings_changed: Vec<(i64, i64, String, String)>,
    /// `(name, points)` for the first two. The third is one row per field
    /// that moved: `(name, field, was, now)`.
    pub achievements_added: Vec<(String, i64)>,
    pub achievements_removed: Vec<(String, i64)>,
    pub achievements_changed: Vec<(String, String, String, String)>,
    /// The file names, when the row has them. A page tells "no file moved"
    /// from "the names were not recorded" by comparing these with the counts
    /// above rather than by their being empty.
    pub files: PatchFiles,
}

/// A patch as a list shows it: the counts, without the rows behind them.
///
/// Separate from [`PatchView`] rather than a half-filled one. A `PatchView`
/// whose vectors are empty because nobody filled them is indistinguishable
/// from a patch that changed nothing, and every reader of it asks `.len()` —
/// so the failure would be a page of zeroes rather than an error. A type that
/// has no vectors cannot be read that way by mistake.
///
/// See [`Store::patch_summaries`] for how each count is taken.
#[derive(Debug, Clone, Default)]
pub struct PatchSummary {
    pub label: String,
    pub date: String,
    pub name: String,
    /// Whether somebody has written the announcement down. The text itself is
    /// on the patch's own page; a list of ten patches wants to say which one
    /// is worth opening, not to carry ten paragraphs to do it.
    pub has_notes: bool,
    /// Whether two client snapshots were ever taken either side of this patch.
    ///
    /// Every count below is a diff of those two trees, so a row with no
    /// snapshot pair is **zero everywhere and was never measured** --- which
    /// is a different fact from a patch that moved nothing, and reads
    /// identically without this. The patches announced before the snapshots
    /// began are on file for their announcements alone.
    pub compared: bool,
    pub files_changed: u32,
    pub files_added: u32,
    pub files_removed: u32,
    /// Spells: one per row added, one per row removed, and one per *spell*
    /// changed however many of its fields moved.
    pub spells_added: usize,
    pub spells_removed: usize,
    pub spells_changed: usize,
    /// Client strings and achievements, as the list shows them: one number
    /// each, because that is what both pages print.
    pub strings: usize,
    pub achievements: usize,
}

impl PatchSummary {
    /// Every spell this patch touched, which is what `/patches` prints.
    pub fn spells(&self) -> usize {
        self.spells_added + self.spells_removed + self.spells_changed
    }

    /// Every file, from the scalar columns on `patches` — the same three the
    /// front page and `/patches` were already adding up, and the reason
    /// `patch_files` is not read here.
    pub fn files(&self) -> usize {
        (self.files_changed + self.files_added + self.files_removed) as usize
    }
}

/// One line of a spell's own history.
#[derive(Debug, Clone, Default)]
pub struct SpellChange {
    pub date: String,
    pub label: String,
    /// `added`, `removed`, or the field that moved.
    pub field: String,
    pub said: String,
}

impl Store {
    /// Load an AA catalogue on its own, without a bundle.
    ///
    /// The catalogue is what the wiki and the client say the game holds, not
    /// what anybody saw --- and correcting it should not mean rebuilding the
    /// history from the three logs `tools/refresh.sh` re-parses, which is
    /// most of why `assets/aa.json` sat corrected and unpublished. Same road
    /// `--patches` takes, and the same write the bundle path makes, so the
    /// two cannot come to disagree.
    ///
    /// -> how many abilities this contributor now has.
    pub fn ingest_aa(
        &mut self,
        who: &str,
        abilities: &[crate::bundle::AaAbility],
    ) -> Result<usize> {
        let tx = self.conn.transaction()?;
        crate::store::ingest::write_aa(&tx, who, abilities)?;
        let n = tx.query_row(
            "SELECT COUNT(*) FROM aa WHERE contributor = $1",
            &params![who],
            |r| r.get::<_, i64>(0),
        )? as usize;
        tx.commit()?;
        Ok(n)
    }

    /// Record what a patch changed. Additive: a patch that happened stays
    /// happened, and re-reading the asset replaces only the rows it names.
    pub fn ingest_patches(&mut self, file: &PatchFile) -> Result<(usize, usize)> {
        let tx = self.conn.transaction()?;
        let (mut patches, mut changes) = (0usize, 0usize);
        for p in &file.patches {
            tx.execute(
                "INSERT INTO patches
                 (label, date, previous, files_changed, files_added, files_removed,
                  files_local, name, notes)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
                 ON CONFLICT (label) DO UPDATE SET
                        date = excluded.date,
                        previous = excluded.previous,
                        files_changed = excluded.files_changed,
                        files_added = excluded.files_added,
                        files_removed = excluded.files_removed,
                        files_local = excluded.files_local,
                        -- Only ever added. A re-import from a diff that
                        -- carries no name must not blank one somebody typed.
                        name = CASE WHEN excluded.name = ''
                                    THEN patches.name ELSE excluded.name END,
                        -- Same rule, and the one that matters more: the diff
                        -- is re-run whenever two snapshots are compared, and
                        -- it has never heard of the announcement.
                        notes = CASE WHEN excluded.notes = ''
                                     THEN patches.notes ELSE excluded.notes END",
                &params![
                    p.label,
                    p.date,
                    p.previous,
                    p.files_changed,
                    p.files_added,
                    p.files_removed,
                    p.files_local,
                    p.name,
                    p.notes
                ],
            )?;
            patches += 1;
            tx.execute(
                "DELETE FROM patch_spells WHERE label = $1",
                &params![p.label],
            )?;
            tx.execute(
                "DELETE FROM patch_files WHERE label = $1",
                &params![p.label],
            )?;
            tx.execute(
                "DELETE FROM patch_strings WHERE label = $1",
                &params![p.label],
            )?;
            tx.execute(
                "DELETE FROM patch_dbstrings WHERE label = $1",
                &params![p.label],
            )?;
            tx.execute(
                "DELETE FROM patch_achievements WHERE label = $1",
                &params![p.label],
            )?;
            {
                let put = |id: i64,
                           name: &str,
                           kind: &str,
                           seq: i64,
                           field: &str,
                           was: &str,
                           now: &str| {
                    tx.execute(
                        "INSERT INTO patch_achievements
                         (label, achievement_id, name, kind, seq, field, was, now)
                         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                         ON CONFLICT (label, achievement_id, kind, seq) DO UPDATE SET
                                name = excluded.name,
                                field = excluded.field,
                                was = excluded.was,
                                now = excluded.now",
                        &params![p.label, id, name, kind, seq, field, was, now],
                    )
                };
                for a in &p.achievements_added {
                    put(a.id, &a.name, "added", 0, "", "", &a.points.to_string())?;
                }
                for a in &p.achievements_removed {
                    put(a.id, &a.name, "removed", 0, "", &a.points.to_string(), "")?;
                }
                for a in &p.achievements_changed {
                    // One row per field that moved, numbered, because an
                    // achievement can have fifteen of them -- Hunter of The
                    // Lavastorm Mountains turned fifteen requirements
                    // optional in one patch -- and the key has to hold them
                    // all rather than the last one.
                    for (seq, f) in a.fields.iter().enumerate() {
                        put(
                            a.id, &a.name, "changed", seq as i64, &f.field, &f.was, &f.now,
                        )?;
                    }
                }
            }
            {
                let put = |id: i64, sub: i64, kind: &str, was: &str, now: &str| {
                    tx.execute(
                        "INSERT INTO patch_dbstrings
                         (label, string_id, sub_id, kind, was, now)
                         VALUES ($1,$2,$3,$4,$5,$6)
                         ON CONFLICT (label, string_id, sub_id, kind) DO UPDATE SET
                                was = excluded.was,
                                now = excluded.now",
                        &params![p.label, id, sub, kind, was, now],
                    )
                };
                for t in &p.dbstrings_added {
                    put(t.id, t.kind, "added", "", &t.text)?;
                }
                for t in &p.dbstrings_removed {
                    put(t.id, t.kind, "removed", &t.text, "")?;
                }
                for t in &p.dbstrings_changed {
                    put(t.id, t.kind, "changed", &t.was, &t.now)?;
                }
            }
            {
                let put = |id: i64, kind: &str, was: &str, now: &str| {
                    tx.execute(
                        "INSERT INTO patch_strings
                         (label, string_id, kind, was, now) VALUES ($1,$2,$3,$4,$5)
                         ON CONFLICT (label, string_id, kind) DO UPDATE SET
                                was = excluded.was,
                                now = excluded.now",
                        &params![p.label, id, kind, was, now],
                    )
                };
                for t in &p.strings_added {
                    put(t.id, "added", "", &t.text)?;
                }
                for t in &p.strings_removed {
                    put(t.id, "removed", &t.text, "")?;
                }
                for t in &p.strings_changed {
                    put(t.id, "changed", &t.was, &t.now)?;
                }
            }
            for (kind, paths) in [
                ("changed", &p.files.changed),
                ("added", &p.files.added),
                ("removed", &p.files.removed),
                ("local", &p.files.local),
            ] {
                for path in paths {
                    tx.execute(
                        "INSERT INTO patch_files (label, path, kind)
                         VALUES ($1,$2,$3)
                         ON CONFLICT (label, path, kind) DO NOTHING",
                        &params![p.label, path, kind],
                    )?;
                }
            }
            let put = |id: i64, name: &str, kind: &str, field: &str, said: &str| {
                tx.execute(
                    "INSERT INTO patch_spells
                     (label, spell_id, name, kind, field, said)
                     VALUES ($1,$2,$3,$4,$5,$6)
                     ON CONFLICT (label, spell_id, kind, field) DO UPDATE SET
                            name = excluded.name,
                            said = excluded.said",
                    &params![p.label, id, name, kind, field, said],
                )
            };
            for s in &p.spells_added {
                put(s.id, &s.name, "added", "", "")?;
                changes += 1;
            }
            for s in &p.spells_removed {
                put(s.id, &s.name, "removed", "", "")?;
                changes += 1;
            }
            for s in &p.spells_changed {
                for c in &s.changes {
                    put(s.id, &s.name, "changed", &c.field, &c.said)?;
                    changes += 1;
                }
            }
            // The announcement arrives before the diff and lands on a row of
            // its own. `tools/import-patch-notes.py` places notes by date and
            // adds a row labelled by the bare date when no snapshot exists
            // yet, which on patch day is always -- the patch has not been
            // applied. The diff then arrives under the snapshot's label.
            //
            // On the asset side `tools/import-patches.py` adopts that row. On
            // this side nothing did, and this ingest is additive by label, so
            // production kept both: `2026-09-09` holding the announcement and
            // an empty diff, and `2026-09-09-post-patch` holding 34 changed
            // files. `/patches` would have listed the same patch twice.
            //
            // So a real diff clears the announcement-only twin for its date.
            // The `previous = ''` clause is what keeps a two-patch day safe:
            // 25 August has `-post-patch` and `-post-patch-2`, and neither can
            // be cleared by the other because both carry a diff of their own.
            if !p.previous.is_empty() && p.label != p.date {
                // The parent goes first and its own `previous = ''` decides
                // it, so the children are only cleared for a row that was
                // actually an announcement. Reversing these two would have the
                // delete of the children answer a question the guard is on the
                // parent to answer.
                let cleared = tx.execute(
                    "DELETE FROM patches
                      WHERE label = $1 AND date = $1 AND previous = ''",
                    &params![p.date],
                )?;
                if cleared > 0 {
                    for t in [
                        "patch_spells",
                        "patch_files",
                        "patch_strings",
                        "patch_dbstrings",
                        "patch_achievements",
                    ] {
                        tx.execute(
                            &format!("DELETE FROM {t} WHERE label = $1"),
                            &params![p.date],
                        )?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok((patches, changes))
    }

    pub fn patches(&self) -> Result<Vec<PatchView>> {
        let mut stmt = self.conn.prepare(
            "SELECT label, date, previous, files_changed, files_removed,
                    files_added, files_local, name, notes
             FROM patches ORDER BY date DESC, label DESC",
        )?;
        let rows: Vec<PatchView> = stmt
            .query_map(&[], |r| {
                Ok(PatchView {
                    label: r.get(0)?,
                    date: r.get(1)?,
                    previous: r.get(2)?,
                    files_changed: r.get(3)?,
                    files_removed: r.get(4)?,
                    files_added: r.get(5)?,
                    files_local: r.get(6)?,
                    name: r.get(7)?,
                    notes: r.get(8)?,
                    ..Default::default()
                })
            })?
            .collect::<db::Result<_>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for mut p in rows {
            self.fill_patch(&mut p)?;
            out.push(p);
        }
        Ok(out)
    }

    /// Every patch, with the counts a list shows and none of the rows behind
    /// them.
    ///
    /// # Why this exists beside `patches`
    ///
    /// `patches()` called `fill_patch` once per patch, and `fill_patch` runs
    /// five queries. Both callers were list pages, and **both used only
    /// `.len()`** of what those queries returned — the front page shows three
    /// spell counts and a file count, `/patches` shows four totals. So the
    /// site was reading every spell change, every string, every database
    /// string, every achievement field and every file path of every patch, to
    /// display eight numbers.
    ///
    /// Two of the five tables it read are not consulted by either page at all:
    /// `patch_files`, because both take the file count from the scalar columns
    /// on `patches`, and `patch_dbstrings`, which no list mentions.
    ///
    /// With five patches on file that was 26 statements; this is 4, and it
    /// stays 4 as patches accumulate. It was the largest real repetition on
    /// the site — five statements five times each on the front page — and it
    /// only became visible once the SQL tap stopped double-counting.
    ///
    /// The detail page still uses [`Self::patch`], which still fills
    /// everything: that page shows the rows.
    ///
    /// # The counts are the vectors' own, not a fresh interpretation
    ///
    /// Each bucket below counts what `fill_patch` would have pushed into the
    /// corresponding vector, which is not always `COUNT(*)`:
    ///
    /// * a spell **changed** is one *spell*, not one changed field —
    ///   `fill_patch` groups those rows by `spell_id`, so this counts distinct
    ///   ids;
    /// * an achievement row whose `kind` is none of the three is dropped by
    ///   `fill_patch`, so it is not counted here either;
    /// * every `patch_strings` row lands in one of the three string vectors,
    ///   so there the total really is `COUNT(*)`.
    ///
    /// `a_patch_summary_counts_what_the_full_read_would_have` holds the two
    /// against each other rather than trusting this note.
    pub fn patch_summaries(&self) -> Result<Vec<PatchSummary>> {
        let mut stmt = self.conn.prepare(
            // `notes <> ''` rather than the notes themselves: the list says
            // *that* there is an announcement so a reader can find the row
            // worth opening, and carrying every paragraph to draw a marker
            // would be the shape this method exists to have stopped doing.
            "SELECT label, date, name, files_changed, files_added, files_removed,
                    CASE WHEN notes <> '' THEN 1 ELSE 0 END,
                    CASE WHEN previous <> '' THEN 1 ELSE 0 END
             FROM patches ORDER BY date DESC, label DESC",
        )?;
        let mut rows: Vec<PatchSummary> = stmt
            .query_map(&[], |r| {
                Ok(PatchSummary {
                    label: r.get(0)?,
                    date: r.get(1)?,
                    name: r.get(2)?,
                    files_changed: r.get(3)?,
                    files_added: r.get(4)?,
                    files_removed: r.get(5)?,
                    has_notes: r.get::<_, i64>(6)? != 0,
                    compared: r.get::<_, i64>(7)? != 0,
                    ..Default::default()
                })
            })?
            .collect::<db::Result<_>>()?;

        // Indexed by label so the three grouped queries below can find their
        // row without a scan each.
        let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, r) in rows.iter().enumerate() {
            at.insert(r.label.clone(), i);
        }

        // `SUM(CASE ...)` rather than `COUNT(*) FILTER (WHERE ...)`: FILTER is
        // in both engines now, but CASE is in every version of both and this
        // is not the place to find out where the floor is.
        let mut stmt = self.conn.prepare(
            "SELECT label,
                    SUM(CASE WHEN kind = 'added'   THEN 1 ELSE 0 END),
                    SUM(CASE WHEN kind = 'removed' THEN 1 ELSE 0 END),
                    COUNT(DISTINCT CASE WHEN kind NOT IN ('added','removed')
                                        THEN spell_id END)
               FROM patch_spells GROUP BY label",
        )?;
        for row in stmt.query_map(&[], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })? {
            let (label, added, removed, changed) = row?;
            if let Some(i) = at.get(&label) {
                rows[*i].spells_added = added as usize;
                rows[*i].spells_removed = removed as usize;
                rows[*i].spells_changed = changed as usize;
            }
        }

        let mut stmt = self
            .conn
            .prepare("SELECT label, COUNT(*) FROM patch_strings GROUP BY label")?;
        for row in stmt.query_map(&[], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (label, n) = row?;
            if let Some(i) = at.get(&label) {
                rows[*i].strings = n as usize;
            }
        }

        let mut stmt = self.conn.prepare(
            "SELECT label,
                    SUM(CASE WHEN kind IN ('added','removed','changed')
                             THEN 1 ELSE 0 END)
               FROM patch_achievements GROUP BY label",
        )?;
        for row in stmt.query_map(&[], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (label, n) = row?;
            if let Some(i) = at.get(&label) {
                rows[*i].achievements = n as usize;
            }
        }

        Ok(rows)
    }

    /// One patch by its label, or by its date for a link written before a
    /// date stopped being unique.
    ///
    /// An exact label wins over a date that matches some other patch's, and
    /// a date shared by two resolves to the first by label rather than to
    /// whichever the query planner reached first.
    pub fn patch(&self, date: &str) -> Result<Option<PatchView>> {
        let mut stmt = self.conn.prepare(
            "SELECT label, date, previous, files_changed, files_removed,
                    files_added, files_local, name, notes
             FROM patches WHERE label = $1 OR date = $1
             ORDER BY (label = $1) DESC, label LIMIT 1",
        )?;
        let mut p = stmt
            .query_row(&params![date], |r| {
                Ok(PatchView {
                    label: r.get(0)?,
                    date: r.get(1)?,
                    previous: r.get(2)?,
                    files_changed: r.get(3)?,
                    files_removed: r.get(4)?,
                    files_added: r.get(5)?,
                    files_local: r.get(6)?,
                    name: r.get(7)?,
                    notes: r.get(8)?,
                    ..Default::default()
                })
            })
            .optional()?;
        if let Some(p) = p.as_mut() {
            self.fill_patch(p)?;
        }
        Ok(p)
    }

    fn fill_patch(&self, p: &mut PatchView) -> Result<()> {
        let mut stmt = self.conn.prepare(
            "SELECT spell_id, name, kind, field, said FROM patch_spells
             WHERE label = $1 ORDER BY name, field",
        )?;
        let mut changed: std::collections::BTreeMap<i64, (String, Vec<(String, String)>)> =
            std::collections::BTreeMap::new();
        for row in stmt.query_map(&params![p.label], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })? {
            let (id, name, kind, field, said) = row?;
            match kind.as_str() {
                "added" => p.added.push((id, name)),
                "removed" => p.removed.push((id, name)),
                _ => changed
                    .entry(id)
                    .or_insert_with(|| (name, Vec::new()))
                    .1
                    .push((field, said)),
            }
        }
        p.changed = changed
            .into_iter()
            .map(|(id, (name, cs))| (id, name, cs))
            .collect();
        p.changed.sort_by(|a, b| a.1.cmp(&b.1));

        let mut stmt = self
            .conn
            .prepare("SELECT path, kind FROM patch_files WHERE label = $1 ORDER BY path")?;
        for row in stmt.query_map(&params![p.label], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (path, kind) = row?;
            match kind.as_str() {
                "added" => p.files.added.push(path),
                "removed" => p.files.removed.push(path),
                "local" => p.files.local.push(path),
                _ => p.files.changed.push(path),
            }
        }

        let mut stmt = self.conn.prepare(
            "SELECT name, kind, field, was, now FROM patch_achievements
             WHERE label = $1 ORDER BY name, seq",
        )?;
        for row in stmt.query_map(&params![p.label], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })? {
            let (name, kind, field, was, now) = row?;
            match kind.as_str() {
                "added" => p.achievements_added.push((name, now.parse().unwrap_or(0))),
                "removed" => p
                    .achievements_removed
                    .push((name, was.parse().unwrap_or(0))),
                "changed" => p.achievements_changed.push((name, field, was, now)),
                _ => {}
            }
        }

        let mut stmt = self.conn.prepare(
            "SELECT string_id, sub_id, kind, was, now FROM patch_dbstrings
             WHERE label = $1 ORDER BY string_id, sub_id",
        )?;
        for row in stmt.query_map(&params![p.label], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })? {
            let (id, sub, kind, was, now) = row?;
            match kind.as_str() {
                "added" => p.dbstrings_added.push((id, sub, now)),
                "removed" => p.dbstrings_removed.push((id, sub, was)),
                "changed" => p.dbstrings_changed.push((id, sub, was, now)),
                _ => {}
            }
        }

        let mut stmt = self.conn.prepare(
            "SELECT string_id, kind, was, now FROM patch_strings
             WHERE label = $1 ORDER BY string_id",
        )?;
        for row in stmt.query_map(&params![p.label], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })? {
            let (id, kind, was, now) = row?;
            match kind.as_str() {
                "added" => p.strings_added.push((id, now)),
                "removed" => p.strings_removed.push((id, was)),
                _ => p.strings_changed.push((id, was, now)),
            }
        }
        Ok(())
    }
}

pub(crate) mod book_notes;
pub(crate) mod book_search;
pub(crate) mod books;
pub(crate) mod clicks;
mod creatures;
mod focus;
pub use focus::{
    focus_mechanics, FocusAug, FocusCarrier, FocusEffectPage, FocusFamily, FocusHosts,
    FocusMechanics, FocusRank,
};
pub(crate) mod db;
mod ingest;
mod preview;
mod roster;
pub use book_notes::{book_kind_label, BookCitation, BookRecipeEdit, BookTags, BOOK_KINDS};
pub use book_search::{PageHit, PAGE_SEARCH_MIN};
pub use books::{BookPageEdit, BookPageView, BookRow};
pub use clicks::{read_click, ClickDetail, ClickEffect, ClickItem, Equip, GrantedClick};
pub use ingest::INGEST_CLEARS;
pub use preview::{carried_by, label_for, BundlePreview, Section};
pub use spells::SpellRelease;
mod achievements;
mod alternate_abilities;
mod census;
mod characters;
mod factions;
mod grade;
mod items;
mod keys;
mod marks;
mod quests;
mod raidkills;
mod search;
mod skills;
mod spells;
mod tradeskills;
mod types;
mod zones;

// Re-exported, so `eqldb_core::store::key` still resolves. The split is
// about where the code lives, not about who may call it.
pub use grade::{base_from_grades, shown_reading};
pub use items::{
    abbrev_class, can_dual_wield, focus_family, two_handed_only, weight_of, BestInSlot, BookRecipe,
    ClassArmorPiece, ClassArmorSet, FilterVocabulary, FocusItem, IconWantRow, ItemFlag, ItemTagRow,
    RaidEncounter, RaidLoot, RaidPlace, RaidView, Ranking, ScoredItem, SlotRanking, StatFilter,
    StatedComponent, StatedRaid, StatedRecipe, WantedItem, AC_WEIGHT_ON_ARMOUR,
    AC_WEIGHT_ON_SHIELD, ANY_SLOT, DUAL_WIELD, ITEM_KINDS, ITEM_TAGS, NUMERIC_FIELDS,
    OVERLAY_CONTRIBUTOR, PRIMARY_1H, PRIMARY_2H, RATIO_WEIGHT_ON_WEAPONS, SECONDARY_SHIELD,
    SECONDARY_WEAPON, SLOTS, STAT_WEIGHTS, TWO_HANDED_ONLY,
};
pub use keys::*;
pub use raidkills::{
    bestiary_name, Leaderboard, RaidKill, RaidKillDoc, RaidKillFile, RaidKillScope, RaidRecord,
    SavedRaidKills, BOSS_NAMES,
};
pub use types::*;

// At the foot, not with the others. `macro_rules!` is textually scoped: a
// macro is visible to a module declared after it and invisible to one
// declared before, and `not_a_level!` sits half way up this file.
#[cfg(test)]
pub(crate) mod tests;
