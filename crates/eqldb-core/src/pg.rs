//! The site database, on PostgreSQL.
//!
//! This is the foundation the port stands on and deliberately not the port
//! itself: it opens a connection, builds the schema into a named namespace,
//! and hands tests a throwaway one. `Store` still speaks SQLite; when its 558
//! call sites move over, they move onto this.
//!
//! # Why a named schema rather than a database
//!
//! Because the promote step is a rename. An import writes into `game_next`
//! and then, in one transaction:
//!
//! ```sql
//! ALTER SCHEMA game      RENAME TO game_old;
//! ALTER SCHEMA game_next RENAME TO game;
//! ```
//!
//! A reader sees one complete `game` or the other and never a half-built one
//! — the same property `eqldb.sqlite.new` has today, which is why the deploy
//! already builds beside the live file rather than over it.
//!
//! It is also what keeps user data safe by construction. `site` holds the
//! things that exist nowhere else and the ingest role has no rights on it at
//! all, so an import cannot destroy a comment because the credential cannot
//! express it. A permission that does not exist is not a mistake anybody can
//! make.

use anyhow::{Context, Result};
use postgres::{Client, GenericClient, NoTls};

/// The DDL, as a file rather than as Rust that emits two dialects.
///
/// See its header for what the translation from SQLite had to change. It is
/// applied into whichever schema `search_path` names, so `game` and
/// `game_next` are built by exactly the same statements.
pub const SCHEMA: &str = include_str!("../schema.pg.sql");

/// Open a connection.
///
/// `NoTls` because every path to this database is on the LAN or on the same
/// host — the workstation to the dev box, and the web server to a Postgres it
/// shares a machine with. A certificate here would be one nobody verifies.
/// The advisory lock a rebuild holds while it copies, verifies and promotes
/// a schema (EQLDB-294). `deploy/pg-copy-remote.sh` takes it exclusively;
/// every `eqldb-ingest` command that writes `game` takes it shared. The
/// script spells the same number, and check-deploy-scripts.py compares them.
pub const REBUILD_FENCE: i64 = 4_542_514_044_434_294;

/// Take the rebuild fence shared on this session, or refuse.
///
/// `try`, not wait: an ingest that queued behind a rebuild would write into
/// the schema the rebuild is about to replace. Refused, the bundle stays
/// waiting and the next worker run ingests it into the new schema.
pub fn enter_write_fence(conn: &crate::store::db::Db) -> Result<()> {
    let got: i64 = conn.query_row(
        "SELECT CASE WHEN pg_try_advisory_lock_shared($1) THEN 1 ELSE 0 END",
        &[crate::store::db::Val::Int(REBUILD_FENCE)],
        |r| r.get(0),
    )?;
    anyhow::ensure!(
        got == 1,
        "a rebuild is copying and promoting a new schema, and anything written \
         now would land in the one it replaces. Nothing was written; run this \
         again when the rebuild has finished."
    );
    Ok(())
}

pub fn connect(url: &str) -> Result<Client> {
    let mut client = Client::connect(url, NoTls)
        .with_context(|| format!("connecting to {}", describe_url(url)))?;
    client
        .batch_execute(SESSION)
        .context("setting session defaults")?;
    Ok(client)
}

/// Where a connection string points, with nothing in it that could be a
/// credential.
///
/// Built up from the parsed host, port and database name and nothing else
/// (EQLDB-285). Taking whatever followed the last `@` kept the query string,
/// and libpq accepts `?password=` there, so the "safe" description printed
/// the password on the startup line. An allowlist cannot carry a field
/// nobody named. A string that does not parse is described without quoting
/// it, since a malformed URL can still hold a real password.
pub fn describe_url(url: &str) -> String {
    let Ok(cfg) = url.parse::<postgres::Config>() else {
        return "an unparseable database URL".to_string();
    };
    let host = match cfg.get_hosts().first() {
        Some(postgres::config::Host::Tcp(h)) => h.clone(),
        #[cfg(unix)]
        Some(postgres::config::Host::Unix(p)) => p.display().to_string(),
        None => "localhost".to_string(),
    };
    let port = cfg
        .get_ports()
        .first()
        .map(|p| format!(":{p}"))
        .unwrap_or_default();
    let db = cfg
        .get_dbname()
        .map(|d| format!("/{d}"))
        .unwrap_or_default();
    format!("postgresql://{host}{port}{db}")
}

/// What every connection sets before it is used.
///
/// # Why JIT is off
///
/// Because it costs this site nine tenths of a page load and buys nothing.
///
/// PostgreSQL compiles a query to machine code when the planner's *estimated*
/// cost clears `jit_above_cost`, which is 100,000, and inlines and optimises
/// above 500,000. The item list estimates 12,572,139 — so it clears all three
/// by two orders of magnitude — and the estimate is wrong. Measured on the
/// dev box and again on the live site, the plan was identical:
///
/// ```text
/// JIT:
///   Functions: 183
///   Options: Inlining true, Optimization true, Expressions true, Deforming true
///   Timing: ... Optimization 980.726 ms, Emission 681.034 ms, Total 1827.079 ms
/// Execution Time: 1981.989 ms
/// ```
///
/// LLVM spent 1.83 seconds compiling a query that then ran in 155ms, on every
/// request, because a plan is compiled per execution and not cached. With
/// `jit = off` the same query is 193ms.
///
/// The estimate is high because `items_inner` builds its columns as ten
/// correlated subqueries and the planner prices each against a row count it
/// guesses at 27,875 when the answer is 3,310. That over-estimate is worth
/// fixing on its own — it is why the number is absurd — but it is not why the
/// query was slow, and a rewrite would still be one edit away from tripping
/// the same threshold again.
///
/// JIT earns its keep on a query that scans millions of rows for seconds. The
/// largest table here is 74,000 spells and the slowest honest query is under
/// a fifth of a second; there is no query in this store that runs long enough
/// to repay a compile. Off is not a workaround for one statement, it is the
/// right setting for this size of database.
/// Applied by [`connect`] and by [`crate::store::db::Db::open_pg`], which is
/// the connection the site actually serves from — the reason this is `pub`
/// rather than private to this module. Setting it in only one of the two is
/// the mistake that made this look unfixed for a deploy.
pub const SESSION: &str = "SET jit = off;";

/// Build the schema into `name`, which must already exist and be empty.
///
/// Not a migration: it is the whole DDL, applied once to an empty namespace.
/// A schema already serving is brought up to date by [`migrate`], and this
/// records every step in [`MIGRATIONS`] as applied, because `schema.pg.sql`
/// carries each of them already.
pub fn build_schema(client: &mut impl GenericClient, name: &str) -> Result<()> {
    build_schema_with(client, name, MIGRATIONS)
}

fn build_schema_with(
    client: &mut impl GenericClient,
    name: &str,
    steps: &[Migration],
) -> Result<()> {
    check_schema_name(name)?;
    // `public` stays on the path for pg_trgm's operator class, which lives
    // where the extension was created rather than where the index is.
    client
        .batch_execute(&format!("SET search_path TO {name}, public;"))
        .with_context(|| format!("setting search_path to {name}"))?;
    client
        .batch_execute(SCHEMA)
        .with_context(|| format!("building the schema in {name}"))?;
    client
        .batch_execute(MIGRATIONS_TABLE)
        .with_context(|| format!("building the migration record in {name}"))?;
    for m in steps {
        record(client, m.id)?;
    }
    Ok(())
}

/// Create `name` and build the schema into it, replacing anything there.
///
/// What an import runs before it writes: a namespace of its own to fill,
/// beside the one being served. Destructive by design and named so — it
/// exists to be handed `game_next`, and handing it `game` would drop the
/// live site.
/// `read` is a role granted USAGE on the new namespace, or empty for none.
///
/// The tables inside it need no grant: the deploy sets
/// `ALTER DEFAULT PRIVILEGES FOR ROLE <ingest> GRANT SELECT ON TABLES TO
/// <web>` with no `IN SCHEMA`, so anything the import creates anywhere is
/// already readable. Both that and this USAGE survive the promote — a
/// rename carries a schema's privileges with it, which was measured rather
/// than assumed.
///
/// Without this the site answers 500 from the moment a schema is promoted
/// until somebody runs a GRANT by hand, which is a step that gets forgotten
/// exactly once.
/// The tables in `game` the web process may write, and the only ones.
///
/// # Why the web role writes any of the game schema at all
///
/// Because the editor's controls are on the live site and always have been,
/// and until this list existed not one of them worked there. `eqldb_web` held
/// `SELECT` on `game` and nothing else, so every mark button, every item flag
/// and every tag failed against production while succeeding on the
/// workstation, where the same binary talks to SQLite and owns the file.
/// Measured on 3 September: `has_table_privilege` said `f` for INSERT, UPDATE
/// and DELETE on all six of these.
///
/// # Why a list and not `ALL TABLES`
///
/// `ALTER DEFAULT PRIVILEGES ... GRANT INSERT ON TABLES` would be one line
/// and would hand the web process the right to rewrite `items`, `spells`,
/// `drops` and the character tables. The separation between `eqldb_web` and
/// `eqldb_ingest` is the whole reason those two roles exist: what a bundle
/// says is the importer's to write, and a form on a page must not be able to
/// reach it. So the exception is enumerated, and adding to it is a decision
/// somebody makes on purpose.
///
///   * `published` and `item_flags` are the marks: what an editor has
///     released, verified, held back or flagged. They were already written
///     from the site.
///   * `recipes`, `recipe_components`, `raids` and `raid_encounters` carry
///     the overlay -- authored content that lives in `site.content` and is
///     copied here so the reader's pages find it by the path they already
///     use. See `Store::promote_recipe`.
///   * `quests` and `quest_items` are the same arrangement for a quest
///     written on the site rather than parsed out of a log. A quest is the
///     one kind whose contributed rows and authored rows sit in the same
///     table and are told apart by `contributor` alone, so this grant is
///     narrower than it looks: `promote_quest` writes only the
///     `OVERLAY_CONTRIBUTOR` row, and the reader's aggregate already merges
///     what several contributors say about the same quest.
///   * `item_icons` is the same again, one step narrower still: a person
///     choosing an item's icon on the review page writes exactly one row,
///     under the reserved contributor `site::icons::PICKED_BY`, and
///     `Store::replace_icon_picks` deletes only that contributor's rows. What
///     somebody photographed is untouchable from the site — the grant lets it
///     record a decision about which of those readings is right, not edit the
///     readings.
///   * `item_facts`, `item_facts_stats`, `item_augments` and `item_effects`
///     are the widest of these and the only ones where the site writes a
///     *contributor's own* rows rather than a reserved name's. Decided
///     8 September 2026, and the reasoning is that the alternative is worse:
///     a reading posted by a contributor, photographed by them, reviewed and
///     accepted by an editor was landing nowhere at all -- 41 of them were
///     accepted and invisible, because `review_act` published to
///     `site.content` and nothing carried it into `game`. The route that
///     existed went back through the workstation, and the whole point of the
///     queue is that it does not.
///
///     What the grant actually permits is narrower than "the site can write
///     item facts": `Store::promote_item` takes a reading that is *live in
///     `site.content`*, which means an editor accepted it, and writes it
///     under the contributor who posted it. There is no path from a form to
///     an arbitrary row. It is still a real widening and it is the one
///     exception here that is not a reserved contributor, which is why it
///     says so.
///
/// Granted here rather than only in `postgres-setup.sh` because a publish
/// builds a *new* schema: the tables in `game_next` are new objects with no
/// privileges on them, and a grant made against today's `game` does not
/// follow. Without this the editor's controls would work until the next
/// publish and then stop, which is the failure that is hardest to attribute.
pub const OVERLAY_TABLES: [&str; 18] = [
    "published",
    "item_flags",
    "recipes",
    "recipe_components",
    "raids",
    "raid_encounters",
    "quests",
    "quest_items",
    "item_icons",
    // An editor's corrections to a marker: where a merchant actually stands,
    // rather than where somebody stood to type `/loc`. The site writes only
    // its own `OVERLAY_CONTRIBUTOR` rows here; a contributor's observation is
    // never touched.
    "markers",
    "npc_notes",
    // An editor's correction to one page of a book, written as the overlay
    // contributor's row for that page number. `Store::book_pages` serves it
    // in place of every contributor's reading of the page.
    "book_pages",
    // What an editor says a book is, and which recipes it teaches. Only the
    // site writes either; both are wholly `OVERLAY_CONTRIBUTOR` rows.
    "book_tags",
    "book_recipes",
    // The accepted readings. See the note above: these four are the widest
    // of the exception and the only ones written under a real contributor's
    // name rather than a reserved one.
    "item_facts",
    "item_facts_stats",
    "item_augments",
    "item_effects",
];

/// The overlay tables the site may write and must not empty.
///
/// `item_facts` alone. Everything else in [`OVERLAY_TABLES`] is either the
/// site's own rows -- which it has to be able to lift again -- or a detail
/// table under a reading, where the delete is how a corrected window drops
/// the stat it no longer shows and is scoped to that one item.
///
/// A row in `item_facts` is never deleted by anything the site does: a
/// release is an upsert on `(base_key, tier)`, and a reading
/// taken back out is withdrawal's job and the importer's. So the privilege
/// is not granted, and `postgres-setup.sh` has asserted `item_facts DELETE
/// = false` since before any of this existed. Keeping that assertion true is
/// the point -- *a form must not delete tooltips* was written when the site
/// could not write them at all, and it is worth more now, not less.
pub const NEVER_DELETABLE_BY_THE_SITE: [&str; 1] = ["item_facts"];

/// The tables a promote writes that are not overlay tables.
///
/// `item_expansion` is stamped by `stamp_new_items` after the readings land,
/// to record when an item first appeared and when it stopped being a bare
/// name. It is not in [`OVERLAY_TABLES`] because `clear_overlay` would then
/// delete arrival dates, and it was therefore granted only by
/// `postgres-setup.sh` -- against the live schema, not the new one. So a
/// schema built here lacked it, and the first rebuild rehearsed through
/// `deploy/pg-copy.sh` said *the readings landed and the arrival dates did
/// not* for all 571 accepted readings on production. INSERT and UPDATE, no
/// DELETE: an arrival date is not a thing a form retracts.
pub const STAMPED_BY_THE_SITE: [&str; 1] = ["item_expansion"];

pub fn make_schema(client: &mut impl GenericClient, name: &str, read: &str) -> Result<()> {
    make_schema_with(client, name, read, MIGRATIONS)
}

fn make_schema_with(
    client: &mut impl GenericClient,
    name: &str,
    read: &str,
    steps: &[Migration],
) -> Result<()> {
    check_schema_name(name)?;
    client
        .batch_execute(&format!(
            "DROP SCHEMA IF EXISTS {name} CASCADE; CREATE SCHEMA {name};"
        ))
        .with_context(|| format!("creating the schema {name}"))?;
    if !read.is_empty() {
        check_schema_name(read).context("the reader role")?;
        client
            .batch_execute(&format!("GRANT USAGE ON SCHEMA {name} TO {read};"))
            .with_context(|| format!("granting {read} usage on {name}"))?;
    }
    build_schema_with(client, name, steps)?;
    if !read.is_empty() {
        // After the tables exist, and named one at a time: see OVERLAY_TABLES
        // for why this is a list rather than ALL TABLES.
        //
        // Two statements, because one table gets less than the others. See
        // NEVER_DELETABLE_BY_THE_SITE.
        let named = |list: &[&str]| {
            list.iter()
                .map(|t| format!("{name}.{t}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let full: Vec<&str> = OVERLAY_TABLES
            .iter()
            .copied()
            .filter(|t| !NEVER_DELETABLE_BY_THE_SITE.contains(t))
            .collect();
        client
            .batch_execute(&format!(
                "GRANT INSERT, UPDATE, DELETE ON {} TO {read};",
                named(&full)
            ))
            .with_context(|| format!("granting {read} the overlay tables in {name}"))?;
        client
            .batch_execute(&format!(
                "GRANT INSERT, UPDATE ON {} TO {read};",
                named(&NEVER_DELETABLE_BY_THE_SITE)
            ))
            .with_context(|| format!("granting {read} the release tables in {name}"))?;
        client
            .batch_execute(&format!(
                "GRANT INSERT, UPDATE ON {} TO {read};",
                named(&STAMPED_BY_THE_SITE)
            ))
            .with_context(|| format!("granting {read} the arrival dates in {name}"))?;
    }
    Ok(())
}

/// One change to the shape of a schema that is already serving.
///
/// # Why these exist
///
/// `schema.pg.sql` is read by `--pg-build` into an empty namespace and never
/// again, so until EQLDB-179 a column added there reached a fresh schema and
/// no running one. Eleven one-off `alter` scripts (since removed) closed that gap by
/// hand, run with `sudo -u postgres` on each box, and two of them were found
/// missing from a box only when a page 500'd. A step here is the same ALTER,
/// run by [`migrate`] as the importer, which owns every table in `game`.
///
/// # The rule
///
/// Appended, never edited, and **also written into `schema.pg.sql`**. A
/// box that ran a step will not run it again, so an edited step exists only
/// where it ran after the edit; and a step that is not also in the file is
/// on every box that migrated and on none that was built. [`migrate`]
/// enforces the second half: after applying, it compares the schema with
/// one built fresh from the file, and a difference rolls the whole run back.
///
/// Name a step by date and subject, `2026-09-24-patch-notes`, as the alter
/// scripts were. Write it for the schema on the search path, unqualified, as
/// the file is. A table the site writes needs its own GRANT to `eqldb_web`
/// in the step, as [`make_schema`] makes for the overlay tables.
#[derive(Clone, Copy)]
pub struct Migration {
    pub id: &'static str,
    pub sql: &'static str,
}

/// Every step since the record began, oldest first.
///
/// The baseline is 23 Sep 2026: the eleven alter scripts had been run on
/// production and on eqldb-dev, and the first comparison found both boxes
/// matching `schema.pg.sql` in every column, index and grant but one --
/// the first step below.
pub const MIGRATIONS: &[Migration] = &[
    // EQLDB-179 took the upload records out of the site database and into
    // `uploads/state.sqlite`, and these four out of `schema.pg.sql` with
    // them. Nothing has read them since 21 Aug. Empty on both boxes when
    // this was written; a row in one would be somebody's record, so the
    // step refuses rather than dropping it.
    Migration {
        id: "2026-09-23-drop-the-upload-tables",
        sql: "DO $$
            DECLARE t TEXT;
            DECLARE n BIGINT;
            BEGIN
                FOREACH t IN ARRAY ARRAY['contributor_tokens', 'uploaded_logs',
                                         'uploaded_shots', 'uploaded_bundles'] LOOP
                    IF to_regclass(t) IS NOT NULL THEN
                        EXECUTE format('SELECT count(*) FROM %I', t) INTO n;
                        IF n > 0 THEN
                            RAISE EXCEPTION '% holds % row(s); the upload records live in uploads/state.sqlite, and these are not dropped with anything in them', t, n;
                        END IF;
                    END IF;
                END LOOP;
            END $$;
            DROP TABLE IF EXISTS contributor_tokens, uploaded_logs,
                                 uploaded_shots, uploaded_bundles;",
    },
    // Six fight tables (since removed) were created on production on 11 Sep
    // without the backup role's SELECT, and `deploy/pg-backup.sh` refuses a dump it
    // cannot take whole: no backup of production from 11 to 23 Sep. The
    // default privileges grant it on every table the importer creates, so
    // a rebuilt schema has it; this is for the schemas already serving.
    // Idempotent, and nothing where the role does not exist.
    Migration {
        id: "2026-09-23-let-the-backup-read-every-table",
        sql: "DO $$
            BEGIN
                IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'eqldb_backup') THEN
                    EXECUTE format('GRANT SELECT ON ALL TABLES IN SCHEMA %I TO eqldb_backup',
                                   current_schema());
                END IF;
            END $$;",
    },
    // And its sequences, which the step above missed and no default
    // privilege covers: the rehearsal of the first rebuild on 23 Sep took
    // the backup's one hand-made sequence grant away, and the next dump
    // refused on `character_snapshots_id_seq`. pg-copy now grants it on a
    // rebuilt schema; this is for the schemas already serving.
    Migration {
        id: "2026-09-23-let-the-backup-read-every-sequence",
        sql: "DO $$
            BEGIN
                IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'eqldb_backup') THEN
                    EXECUTE format('GRANT SELECT ON ALL SEQUENCES IN SCHEMA %I TO eqldb_backup',
                                   current_schema());
                END IF;
            END $$;",
    },
    // A numbered page is its number (EQLDB-249): a re-sent page replaces its
    // text rather than landing beside it, and an editor's correction has one
    // row to replace. Production had no two rows sharing a (contributor,
    // book, page) when this was written, so the index builds. And the site
    // may now write the table, for the book editor; `eqldb_web` by name
    // because that is the reader every box grants, and nothing where it
    // does not exist.
    Migration {
        id: "2026-11-13-a-book-page-is-its-number",
        sql: "CREATE UNIQUE INDEX book_pages_numbered
                  ON book_pages(contributor, book_key, page) WHERE page > 0;
            DO $$
            BEGIN
                IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'eqldb_web') THEN
                    GRANT INSERT, UPDATE, DELETE ON book_pages TO eqldb_web;
                END IF;
            END $$;",
    },
    // The rest of the book editor (EQLDB-249): tags, the recipes a book
    // teaches, and a page an editor could not settle. Both tables are the
    // site's alone, so they are created empty and granted to the reader;
    // SELECT comes from the importer's default privileges, as for every
    // table it creates.
    Migration {
        id: "2026-11-13-book-tags-recipes-and-uncertain-pages",
        sql: "ALTER TABLE book_pages ADD COLUMN uncertain BOOLEAN NOT NULL DEFAULT false;
            CREATE TABLE book_tags (
                contributor TEXT NOT NULL,
                book_key    TEXT NOT NULL,
                kind        TEXT NOT NULL DEFAULT '',
                tradeskill  TEXT NOT NULL DEFAULT '',
                expansion   TEXT NOT NULL DEFAULT '',
                obtainable  TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (contributor, book_key));
            CREATE TABLE book_recipes (
                contributor TEXT NOT NULL,
                book_key    TEXT NOT NULL,
                product     TEXT NOT NULL,
                product_key TEXT NOT NULL,
                skill       TEXT NOT NULL DEFAULT '',
                page        BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, book_key, product_key));
            CREATE INDEX book_recipes_product ON book_recipes(product_key);
            DO $$
            BEGIN
                IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'eqldb_web') THEN
                    GRANT INSERT, UPDATE, DELETE ON book_tags, book_recipes TO eqldb_web;
                END IF;
            END $$;",
    },
    // EQLDB-192: the fight feature is gone. hammackj, 13 Nov 2026: "lets
    // remove this fights feature. I do not plan to support uploading that
    // stuff now". Production held no fight when this was written. Dropped
    // without the upload tables' refusal because a fight is not anybody's
    // only record of anything: every row was parsed out of a log, and the log
    // is where it still is. `raid_kills.fight_start` pointed into them and
    // goes with them; the kill itself stays.
    Migration {
        id: "2026-11-13-remove-fights",
        sql: "DROP TABLE IF EXISTS fights, fight_actors, fight_actor_abilities,
                                 fight_actor_tallies, fight_ticks, fight_marks,
                                 fight_deaths, fight_loot, fight_resists,
                                 fight_timeline;
            ALTER TABLE raid_kills DROP COLUMN IF EXISTS fight_start;
            DELETE FROM published WHERE kind = 'fight';",
    },
    // EQLDB-194 Group A: an item reading is keyed on the item, not on who
    // read it. Measured on production 13 Nov 2026: one contributor across
    // all 2,705 `item_facts` rows and none of the five tables holds an item
    // twice, so the column had never reconciled anything. It stays, as the
    // credit for whoever's reading is on file, and leaves the key -- so a
    // second photographer's reading replaces the first instead of standing
    // beside it. A schema that does hold one item under two contributors
    // fails the ADD PRIMARY KEY, loudly, rather than losing either.
    //
    // `item_icons` keeps its contributor in the key: that is how an
    // editor's pick (`site-pick`) outranks the bundle's guess.
    Migration {
        id: "2026-11-13-item-readings-keyed-on-the-item",
        sql: "ALTER TABLE item_facts DROP CONSTRAINT item_facts_pkey,
                                    ADD PRIMARY KEY (base_key, tier);
            ALTER TABLE item_facts_stats DROP CONSTRAINT item_facts_stats_pkey,
                                    ADD PRIMARY KEY (base_key, tier, name);
            ALTER TABLE item_augments DROP CONSTRAINT item_augments_pkey,
                                    ADD PRIMARY KEY (base_key, tier, slot);
            ALTER TABLE item_effects DROP CONSTRAINT item_effects_pkey,
                                    ADD PRIMARY KEY (base_key, tier, kind, spell_key);
            ALTER TABLE item_ids DROP CONSTRAINT item_ids_pkey,
                                    ADD PRIMARY KEY (base_key, item_id);",
    },
    // EQLDB-183: a page in a language the reader could not read is shown as
    // captured and marked untranslated, by an editor, like `uncertain`.
    Migration {
        id: "2026-11-13-untranslated-book-pages",
        sql: "ALTER TABLE book_pages ADD COLUMN untranslated BOOLEAN NOT NULL DEFAULT false;",
    },
    // EQLDB-197: what a creature cast, from the parser's bestiary (eqlparser
    // 0846127). A bundle table like creature_melee, so it starts empty and
    // fills on the next ingest; SELECT comes from default privileges.
    Migration {
        id: "2026-11-13-creature-casts",
        sql: "CREATE TABLE creature_casts (
                    contributor  TEXT NOT NULL,
                    name_key     TEXT NOT NULL,
                    zone_key     TEXT NOT NULL,
                    mode         TEXT NOT NULL,
                    difficulty   BIGINT NOT NULL,
                    spell        TEXT NOT NULL,
                    spell_key    TEXT NOT NULL,
                    casts        BIGINT NOT NULL,
                    hits         BIGINT NOT NULL,
                    damage_total BIGINT NOT NULL,
                    damage_min   BIGINT NOT NULL,
                    damage_max   BIGINT NOT NULL,
                    element      TEXT NOT NULL DEFAULT '',
                    ticks        BIGINT NOT NULL,
                    tick_damage  BIGINT NOT NULL,
                    PRIMARY KEY (contributor, zone_key, mode, difficulty, name_key, spell_key)
                );
            CREATE INDEX casts_name ON creature_casts(name_key);",
    },
];

/// Which steps a schema has had. In the schema it describes, so it travels
/// with the schema through a promote and a rollback.
const MIGRATIONS_TABLE: &str = "
CREATE TABLE IF NOT EXISTS schema_migrations (
    id         TEXT PRIMARY KEY,
    applied_at BIGINT NOT NULL
);";

fn record(client: &mut impl GenericClient, id: &str) -> Result<()> {
    client
        .execute(
            "INSERT INTO schema_migrations (id, applied_at)
             VALUES ($1, EXTRACT(EPOCH FROM now())::BIGINT)
             ON CONFLICT (id) DO NOTHING",
            &[&id],
        )
        .with_context(|| format!("recording the migration {id}"))?;
    Ok(())
}

/// What [`migrate`] did, or with `dry_run` would have done.
pub struct Migrated {
    /// The steps applied, in order. Empty when the schema was current.
    pub applied: Vec<&'static str>,
    /// How the schema differs from one this build makes, after the steps.
    /// Anything here means nothing was committed.
    pub drift: Vec<String>,
}

/// Bring `name` up to this build's shape, in one transaction, and prove it.
///
/// Applies whatever of [`MIGRATIONS`] the schema has not had, then builds a
/// throwaway schema from `schema.pg.sql` beside it and compares the two:
/// every table, every column's type, nullability and default, every index,
/// and what `read` may do to each table. Commits only when they agree and
/// `dry_run` is unset; otherwise the steps and the throwaway are rolled back
/// together, and the differences are the answer.
///
/// The comparison is the check `the_two_schemas_hold_the_same_tables` used
/// to make between SQLite and PostgreSQL, asked of the box that serves
/// rather than of a schema the test built itself. Run with nothing pending,
/// it is a drift report and nothing more.
pub fn migrate(client: &mut Client, name: &str, read: &str, dry_run: bool) -> Result<Migrated> {
    migrate_with(client, name, read, dry_run, MIGRATIONS)
}

fn migrate_with(
    client: &mut Client,
    name: &str,
    read: &str,
    dry_run: bool,
    steps: &[Migration],
) -> Result<Migrated> {
    check_schema_name(name)?;
    let shape = format!("{name}_shape");
    check_schema_name(&shape)?;
    let exists: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname = $1)",
            &[&name],
        )?
        .get(0);
    anyhow::ensure!(exists, "there is no schema called {name} to migrate");

    let mut tx = client.transaction().context("beginning the migration")?;
    tx.batch_execute(&format!("SET LOCAL search_path TO {name}, public;"))?;
    tx.batch_execute(MIGRATIONS_TABLE)
        .with_context(|| format!("building the migration record in {name}"))?;
    let done: Vec<String> = tx
        .query("SELECT id FROM schema_migrations ORDER BY id", &[])?
        .iter()
        .map(|r| r.get(0))
        .collect();
    // A step this binary has never heard of was run by a newer one. Going on
    // would compare the box with an older shape and call the newer columns
    // drift, so say what it is instead.
    let unknown: Vec<&String> = done
        .iter()
        .filter(|d| !steps.iter().any(|m| m.id == d.as_str()))
        .collect();
    anyhow::ensure!(
        unknown.is_empty(),
        "{name} has had migration(s) this build does not know: {unknown:?}. A newer \
         eqldb-ingest ran here; deploy that build rather than migrating with this one"
    );

    let mut applied = Vec::new();
    for m in steps {
        if done.iter().any(|d| d == m.id) {
            continue;
        }
        tx.batch_execute(m.sql)
            .with_context(|| format!("applying the migration {}", m.id))?;
        record(&mut tx, m.id)?;
        applied.push(m.id);
    }

    make_schema_with(&mut tx, &shape, read, steps)?;
    let drift = compare(&mut tx, name, &shape, read)?;
    if dry_run || !drift.is_empty() {
        tx.rollback().context("rolling the migration back")?;
    } else {
        tx.batch_execute(&format!("DROP SCHEMA {shape} CASCADE;"))?;
        tx.commit().context("committing the migration")?;
    }
    Ok(Migrated { applied, drift })
}

/// Every way `live` differs from `built`, as sentences. Empty when they agree.
fn compare(
    client: &mut impl GenericClient,
    live: &str,
    built: &str,
    read: &str,
) -> Result<Vec<String>> {
    let have = shape_of(client, live, read)?;
    let want = shape_of(client, built, read)?;
    let say = |(t, c): &(String, Option<String>)| match c {
        None => format!("table {t}"),
        Some(c) => format!("{t}: {c}"),
    };
    let mut out = Vec::new();
    for (k, w) in &want {
        match have.get(k) {
            None => out.push(format!(
                "{} -- this build has it and {live} does not",
                say(k)
            )),
            Some(h) if h != w => {
                out.push(format!("{} -- {live} has `{h}`, this build `{w}`", say(k)))
            }
            Some(_) => {}
        }
    }
    for k in have.keys() {
        if !want.contains_key(k) {
            out.push(format!(
                "{} -- {live} has it and this build does not",
                say(k)
            ));
        }
    }
    Ok(out)
}

/// A schema's tables, columns, indexes and what `read` may do, keyed by
/// table and by the thing on it (none for the table itself).
fn shape_of(
    client: &mut impl GenericClient,
    schema: &str,
    read: &str,
) -> Result<std::collections::BTreeMap<(String, Option<String>), String>> {
    let rows = client
        .query(
            "SELECT t.table_name::TEXT, NULL::TEXT, ''
               FROM information_schema.tables t
              WHERE t.table_schema = $1 AND t.table_type = 'BASE TABLE'
             UNION ALL
             SELECT c.table_name::TEXT, c.column_name::TEXT,
                    c.data_type || CASE c.is_nullable WHEN 'NO' THEN ' NOT NULL' ELSE '' END
                    || COALESCE(' DEFAULT ' || c.column_default, '')
                    || CASE c.is_identity WHEN 'YES' THEN ' IDENTITY' ELSE '' END
               FROM information_schema.columns c
               JOIN information_schema.tables t
                 ON t.table_schema = c.table_schema AND t.table_name = c.table_name
                AND t.table_type = 'BASE TABLE'
              WHERE c.table_schema = $1
             UNION ALL
             SELECT i.tablename::TEXT, 'index ' || i.indexname, i.indexdef
               FROM pg_indexes i
              WHERE i.schemaname = $1
             UNION ALL
             SELECT g.table_name::TEXT, 'grant ' || g.privilege_type || ' to ' || g.grantee, ''
               FROM information_schema.role_table_grants g
              WHERE g.table_schema = $1 AND g.grantee = $2",
            &[&schema, &read],
        )
        .with_context(|| format!("reading the shape of {schema}"))?;
    // A default names a sequence by its schema, and an index its table.
    // Neither is a difference between two schemas.
    let qualified = format!("{schema}.");
    Ok(rows
        .iter()
        .map(|r| {
            let what: String = r.get(2);
            ((r.get(0), r.get(1)), what.replace(&qualified, ""))
        })
        .collect())
}

/// Put `from` in `live`'s place, in one transaction.
///
/// ```sql
/// ALTER SCHEMA game      RENAME TO game_old;
/// ALTER SCHEMA game_next RENAME TO game;
/// ```
///
/// # What a reader sees
///
/// One complete schema or the other, never a half-built one — DDL is
/// transactional here, so the two renames land together.
///
/// A reader already connected follows it in its *queries* without being told.
/// That was worth checking rather than assuming, because the obvious guess is
/// wrong: a prepared statement is planned against table OIDs, the rename does
/// not change them, so one might expect a running server to go on reading the
/// schema that is now `game_old`. Measured instead: PostgreSQL invalidates the
/// cached plan on the DDL and re-resolves through `search_path`, so the same
/// prepared statement returns the new schema's rows immediately and keeps
/// working after the old one is dropped. The statement cache in `store::db`
/// is safe across a promote.
///
/// **`eqldb-web` still has to be restarted afterwards.** Its queries follow
/// the swap; the state it computed once at startup does not.
/// `views::learn_slugs` builds the address index from `page_keys()` when the
/// process starts, and the released set, level cap and live expansions are
/// read the same way. After a promote that added items, the index does not
/// know them: their links come out as percent-encoded names instead of
/// slugs, and the slug address a reader would type answers 404 while the
/// encoded one works. Found on the live site, by looking at the links after
/// a publish rather than at the row counts.
///
/// The previous live schema is kept as `<live>_old` rather than dropped, so
/// a promote can be undone by running the rename the other way. The one
/// before it is dropped: two is a rollback, three is a disk-space problem.
pub fn promote(client: &mut Client, from: &str, live: &str) -> Result<()> {
    check_schema_name(from)?;
    check_schema_name(live)?;
    anyhow::ensure!(from != live, "{from} is already the live schema");
    let old = format!("{live}_old");
    check_schema_name(&old)?;

    let exists: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname = $1)",
            &[&from],
        )?
        .get(0);
    anyhow::ensure!(exists, "there is no schema called {from} to promote");

    let mut tx = client.transaction().context("beginning the promote")?;
    let live_exists: bool = tx
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname = $1)",
            &[&live],
        )?
        .get(0);

    if from == old {
        // Rolling back, which is a swap and not a replace.
        //
        // This is the case the obvious sequence destroys. Dropping `<live>_old`
        // to make room, then renaming the live schema into it, drops the very
        // schema being promoted — and the first thing anybody does with a
        // rollback is reach for the copy the last promote kept. Found by
        // running it: the data came back as an empty schema.
        //
        // Swapping instead leaves what was live sitting in `<live>_old`, so
        // rolling forward again is the same command with the same argument.
        let tmp = format!("{live}_swap");
        check_schema_name(&tmp)?;
        anyhow::ensure!(live_exists, "there is no {live} to swap {from} with");
        tx.batch_execute(&format!(
            "ALTER SCHEMA {live} RENAME TO {tmp};
             ALTER SCHEMA {old} RENAME TO {live};
             ALTER SCHEMA {tmp} RENAME TO {old};"
        ))?;
    } else {
        tx.batch_execute(&format!("DROP SCHEMA IF EXISTS {old} CASCADE;"))?;
        // Only if there is one. The first promote into an empty database has
        // nothing to move aside, and that is not an error.
        if live_exists {
            tx.batch_execute(&format!("ALTER SCHEMA {live} RENAME TO {old};"))?;
        }
        tx.batch_execute(&format!("ALTER SCHEMA {from} RENAME TO {live};"))?;
    }
    tx.commit().context("committing the promote")?;
    Ok(())
}

/// Where the test database is, or why the tests cannot run.
///
/// No fallback and no skip. Until 23 Sep 2026 a test that found this unset
/// returned early, and cargo counted it as a pass; the suite ran on SQLite,
/// which production does not. Now that PostgreSQL is the only engine the
/// tests have, a missing URL is a suite that cannot run, and it says so.
pub fn test_url() -> Result<String> {
    std::env::var(TestSchema::URL_VAR).map_err(|_| {
        anyhow::anyhow!(
            "{} is unset. The tests run on PostgreSQL: set it to a \
             postgresql:// URL for a database they may scribble on, or run \
             tools/test.sh, which reads it from deploy/deploy.pgtest.env.",
            TestSchema::URL_VAR
        )
    })
}

/// A name no other test in this run, or any other run, is using.
fn scratch_name(prefix: &str, label: &str) -> Result<String> {
    // Unique per process and per call, because `cargo test` runs tests in
    // parallel in one process and two of them asking at the same moment
    // would otherwise collide.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!(
        "{prefix}_{}_{}_{}",
        std::process::id(),
        n,
        label
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            })
            .take(24)
            .collect::<String>()
    );
    check_schema_name(&name)?;
    Ok(name)
}

/// A namespace on the test database, dropped with the last connection that
/// holds it.
///
/// What `Store::scratch` and `Site::scratch` stand on. Shared through an
/// `Arc` so a test can open a second connection to the same data --- the
/// shape of a web server and an import side by side --- and the schema goes
/// only when both have.
pub struct Scratch {
    url: String,
    pub name: String,
}

impl Scratch {
    /// An empty schema, or one holding the `game` tables when `game` is set.
    pub fn new(label: &str, game: bool) -> Result<std::sync::Arc<Scratch>> {
        let url = test_url()?;
        let name = scratch_name("t", label)?;
        let mut client = connect(&url)?;
        client
            .batch_execute(&format!(
                "DROP SCHEMA IF EXISTS {name} CASCADE; CREATE SCHEMA {name};"
            ))
            .with_context(|| format!("creating the test schema {name}"))?;
        // Owned from here, so a failure building it still drops it.
        let scratch = std::sync::Arc::new(Scratch { url, name });
        if game {
            build_schema(&mut client, &scratch.name)?;
        }
        Ok(scratch)
    }

    pub fn url(&self) -> &str {
        &self.url
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A fresh connection: the ones that used the schema are closed by
        // now, and one of them may have been what failed the test.
        if let Ok(mut c) = connect(&self.url) {
            let _ = c.batch_execute(&format!("DROP SCHEMA IF EXISTS {} CASCADE;", self.name));
        }
    }
}

/// A schema of its own, dropped when it goes out of scope.
///
/// What the test suite runs against. Every test gets its own namespace inside
/// one database, so 94 of them can run concurrently — against a shared server
/// on the LAN, where `CREATE DATABASE` per test would be far too slow and a
/// shared namespace would have them writing over each other.
///
/// Dropped on `Drop` rather than at the end of the test body, so a panicking
/// test cleans up after itself. A leaked schema is not merely untidy: the
/// next run picks a different name and the old one stays forever.
pub struct TestSchema {
    pub client: Client,
    pub name: String,
    url: String,
}

impl TestSchema {
    /// Where the test database lives.
    ///
    /// Read from the environment with **no fallback**. There is no local
    /// Postgres by decision — see the eqldb-dev card — so a default would
    /// point at something that is not there, and the failure would read as a
    /// broken test rather than as a missing box. A suite that silently tests
    /// nothing is the failure this project keeps finding.
    pub const URL_VAR: &'static str = "EQLDB_PG_TEST";

    pub fn new(label: &str) -> Result<TestSchema> {
        let url = test_url()?;
        let name = scratch_name("t", label)?;
        let mut client = connect(&url)?;
        client
            .batch_execute(&format!(
                "DROP SCHEMA IF EXISTS {name} CASCADE; CREATE SCHEMA {name};"
            ))
            .with_context(|| format!("creating the test schema {name}"))?;
        build_schema(&mut client, &name)?;
        Ok(TestSchema { client, name, url })
    }
}

impl Drop for TestSchema {
    fn drop(&mut self) {
        // A fresh connection, because the one in `self.client` may be poisoned
        // by whatever failed the test — and a schema that outlives its run is
        // a leak nothing later will notice.
        if let Ok(mut c) = connect(&self.url) {
            let _ = c.batch_execute(&format!("DROP SCHEMA IF EXISTS {} CASCADE;", self.name));
        }
    }
}

/// Refuse a schema name that is not a bare identifier.
///
/// Schema names cannot be bound as parameters — they are interpolated into
/// DDL — so this is the check that stands in for binding. Names here are
/// built from a process id, a counter and a test's own label, none of which a
/// stranger can influence; the check is here because that sentence is true
/// today and is exactly the kind of thing that stops being true quietly.
pub(crate) fn check_schema_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 63
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    anyhow::ensure!(ok, "{name:?} is not a usable schema name");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A writer is refused while a rebuild holds the fence, and a rebuild
    /// cannot take it while a writer is open (EQLDB-294).
    #[test]
    fn a_writer_and_a_rebuild_exclude_each_other() {
        use crate::store::db::{Db, Val};
        let url = test_url().unwrap();
        let schema = TestSchema::new("rebuild-fence").expect("a test schema");
        let source = crate::store::Source::parse(&url, &schema.name).unwrap();
        let rebuild = Db::open_pg(&url, &schema.name).unwrap();
        let k = [Val::Int(REBUILD_FENCE)];

        let _: i64 = rebuild
            .query_row("SELECT 1 FROM (SELECT pg_advisory_lock($1)) x", &k, |r| {
                r.get(0)
            })
            .unwrap();
        let refused = source
            .open_writer()
            .err()
            .expect("a writer inside a rebuild");
        assert!(format!("{refused:#}").contains("a rebuild"), "{refused:#}");
        let _: bool = rebuild
            .query_row("SELECT pg_advisory_unlock($1)", &k, |r| r.get(0))
            .unwrap();

        let writer = source.open_writer().unwrap();
        let took: bool = rebuild
            .query_row("SELECT pg_try_advisory_lock($1)", &k, |r| r.get(0))
            .unwrap();
        assert!(!took, "a rebuild took the fence with a writer still open");
        drop(writer);
    }

    /// The schema builds, and the constructs the port depends on work.
    #[test]
    fn the_schema_builds_and_the_port_has_what_it_needs() {
        let mut s = TestSchema::new("schema_builds").expect("a test schema");

        let tables: i64 = s
            .client
            .query_one(
                "SELECT count(*) FROM information_schema.tables
                  WHERE table_schema = $1 AND table_type = 'BASE TABLE'",
                &[&s.name],
            )
            .unwrap()
            .get(0);
        // A floor rather than an equality, and the names are checked
        // elsewhere: `migrate` compares each box with a schema built from
        // the file. A number compared to a number here said nothing was
        // wrong while `books`, `book_pages` and `npc_notes` were live on
        // SQLite and missing from PostgreSQL -- three tables the site read,
        // so every page behind them answered 500 on production while this
        // test was green.
        assert!(tables >= 73, "the schema built {tables} tables");

        // The two constructs 88 of the call sites turn into.
        s.client
            .batch_execute(
                "INSERT INTO kills (contributor, npc, npc_key, kills) VALUES ('x','A','a',1)
                 ON CONFLICT (contributor, npc_key) DO UPDATE SET kills = EXCLUDED.kills;
                 INSERT INTO kills (contributor, npc, npc_key, kills) VALUES ('x','A','a',7)
                 ON CONFLICT (contributor, npc_key) DO UPDATE SET kills = EXCLUDED.kills;",
            )
            .expect("ON CONFLICT DO UPDATE, which replaces INSERT OR REPLACE");
        let n: i64 = s
            .client
            .query_one("SELECT kills FROM kills WHERE npc_key = 'a'", &[])
            .unwrap()
            .get(0);
        assert_eq!(n, 7, "the second write updates rather than duplicating");

        let agg: String = s
            .client
            .query_one("SELECT string_agg(npc, ',') FROM kills", &[])
            .unwrap()
            .get(0);
        assert_eq!(agg, "A", "string_agg, which replaces group_concat");
    }

    /// A promote puts the new schema in place and keeps the old one.
    ///
    /// The property under test is the one the deploy depends on: a reader
    /// already connected, with a statement already prepared, follows the
    /// rename without being restarted.
    #[test]
    fn a_promote_swaps_the_schemas_under_a_live_reader() {
        let url = crate::pg::test_url().unwrap();
        let live = format!("live_{}", std::process::id());
        let next = format!("{live}_next");
        let old = format!("{live}_old");
        let mut c = connect(&url).unwrap();
        let _ = c.batch_execute(&format!(
            "DROP SCHEMA IF EXISTS {live} CASCADE;
             DROP SCHEMA IF EXISTS {next} CASCADE;
             DROP SCHEMA IF EXISTS {old} CASCADE;"
        ));

        // A live schema with one row, and a reader looking at it.
        c.batch_execute(&format!(
            "CREATE SCHEMA {live}; CREATE TABLE {live}.t(n bigint); INSERT INTO {live}.t VALUES (1);"
        ))
        .unwrap();
        let mut reader = connect(&url).unwrap();
        reader
            .batch_execute(&format!("SET search_path TO {live}, public;"))
            .unwrap();
        let stmt = reader.prepare("SELECT n FROM t").unwrap();
        let before: i64 = reader.query_one(&stmt, &[]).unwrap().get(0);
        assert_eq!(before, 1);

        // The next one, built beside it.
        c.batch_execute(&format!(
            "CREATE SCHEMA {next}; CREATE TABLE {next}.t(n bigint); INSERT INTO {next}.t VALUES (2);"
        ))
        .unwrap();
        promote(&mut c, &next, &live).unwrap();

        // The same connection, the same prepared statement, the new rows.
        let after: i64 = reader.query_one(&stmt, &[]).unwrap().get(0);
        assert_eq!(
            after, 2,
            "a live reader follows the promote without reconnecting"
        );

        // And what was live is kept, so the rename can be run back.
        let kept: i64 = c
            .query_one(&format!("SELECT n FROM {old}.t"), &[])
            .unwrap()
            .get(0);
        assert_eq!(kept, 1);

        // Dropping it does not break the reader either.
        c.batch_execute(&format!("DROP SCHEMA {old} CASCADE;"))
            .unwrap();
        let still: i64 = reader.query_one(&stmt, &[]).unwrap().get(0);
        assert_eq!(still, 2);

        let _ = c.batch_execute(&format!("DROP SCHEMA IF EXISTS {live} CASCADE;"));
    }

    /// Rolling back returns the rows, rather than deleting them.
    ///
    /// The first version of `promote` dropped `<live>_old` to make room
    /// before renaming, which meant promoting `<live>_old` — the rollback,
    /// and the only thing anybody promotes by that name — dropped the schema
    /// it was about to move into place. It came back empty. This is that,
    /// pinned.
    #[test]
    fn rolling_back_a_promote_brings_the_rows_back() {
        let url = crate::pg::test_url().unwrap();
        let live = format!("roll_{}", std::process::id());
        let next = format!("{live}_next");
        let old = format!("{live}_old");
        let mut c = connect(&url).unwrap();
        let _ = c.batch_execute(&format!(
            "DROP SCHEMA IF EXISTS {live} CASCADE; DROP SCHEMA IF EXISTS {next} CASCADE;
             DROP SCHEMA IF EXISTS {old} CASCADE; DROP SCHEMA IF EXISTS {live}_swap CASCADE;"
        ));
        c.batch_execute(&format!(
            "CREATE SCHEMA {live};  CREATE TABLE {live}.t(n bigint);  INSERT INTO {live}.t VALUES (1);
             CREATE SCHEMA {next};  CREATE TABLE {next}.t(n bigint);  INSERT INTO {next}.t VALUES (2);"
        ))
        .unwrap();

        let live_rows = |c: &mut Client| -> i64 {
            c.query_one(&format!("SELECT COALESCE(MAX(n), -1) FROM {live}.t"), &[])
                .unwrap()
                .get(0)
        };

        promote(&mut c, &next, &live).unwrap();
        assert_eq!(live_rows(&mut c), 2, "the new schema is live");

        // The rollback. This is what used to empty it.
        promote(&mut c, &old, &live).unwrap();
        assert_eq!(
            live_rows(&mut c),
            1,
            "rolling back brings the old rows back"
        );

        // And forward again, with the same command: what was live is in
        // `_old` after a swap, so the rollback is reversible too.
        promote(&mut c, &old, &live).unwrap();
        assert_eq!(live_rows(&mut c), 2, "and the swap goes both ways");

        let _ = c.batch_execute(&format!(
            "DROP SCHEMA IF EXISTS {live} CASCADE; DROP SCHEMA IF EXISTS {old} CASCADE;"
        ));
    }

    /// Promoting something that is not there is refused, not half-done.
    #[test]
    fn a_promote_of_a_schema_that_is_not_there_is_refused() {
        let url = crate::pg::test_url().unwrap();
        let mut c = connect(&url).unwrap();
        let e = promote(&mut c, "no_such_schema_here", "also_not_here").unwrap_err();
        assert!(format!("{e}").contains("no schema called"), "{e}");
        assert!(
            promote(&mut c, "game", "game").is_err(),
            "promoting onto itself"
        );
    }

    /// The column a step below puts back, as `schema.pg.sql` declares it.
    const NOTES: Migration = Migration {
        id: "2026-09-09-patch-notes",
        sql: "ALTER TABLE patches ADD COLUMN IF NOT EXISTS notes TEXT NOT NULL DEFAULT '';",
    };

    /// The real steps, which a scratch schema has already recorded, and one
    /// more.
    fn and(step: Migration) -> Vec<Migration> {
        MIGRATIONS.iter().copied().chain([step]).collect()
    }

    fn has_column(c: &mut Client, schema: &str, table: &str, column: &str) -> bool {
        c.query_one(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns
                             WHERE table_schema = $1 AND table_name = $2 AND column_name = $3)",
            &[&schema, &table, &column],
        )
        .unwrap()
        .get(0)
    }

    fn recorded(c: &mut Client, schema: &str) -> Vec<String> {
        c.query(
            &format!("SELECT id FROM {schema}.schema_migrations ORDER BY id"),
            &[],
        )
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect()
    }

    fn shape_left(c: &mut Client, schema: &str) -> bool {
        c.query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname = $1)",
            &[&format!("{schema}_shape")],
        )
        .unwrap()
        .get(0)
    }

    /// A schema built from the file is current, and matches the file.
    ///
    /// The case every box is in on the day this lands, so a false positive
    /// here would be a drift report nobody can clear.
    #[test]
    fn a_schema_built_from_the_file_has_nothing_to_migrate() {
        let s = Scratch::new("migrate-fresh", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        let m = migrate(&mut c, &s.name, "", false).unwrap();
        assert!(m.applied.is_empty(), "{:?}", m.applied);
        assert!(
            m.drift.is_empty(),
            "a fresh build drifts from itself: {:#?}",
            m.drift
        );
        assert!(
            !shape_left(&mut c, &s.name),
            "the throwaway shape was left behind"
        );
    }

    /// A box built before a step gets it, once.
    #[test]
    fn a_step_brings_an_older_schema_up_to_date_and_runs_once() {
        let s = Scratch::new("migrate-step", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        // What a box built before 9 Sep looked like.
        c.batch_execute(&format!(
            "ALTER TABLE {}.patches DROP COLUMN notes;",
            s.name
        ))
        .unwrap();

        let steps = and(NOTES);
        let m = migrate_with(&mut c, &s.name, "", false, &steps).unwrap();
        assert_eq!(m.applied, vec![NOTES.id]);
        assert!(m.drift.is_empty(), "{:#?}", m.drift);
        assert!(has_column(&mut c, &s.name, "patches", "notes"));
        assert!(recorded(&mut c, &s.name).contains(&NOTES.id.to_string()));

        let again = migrate_with(&mut c, &s.name, "", false, &steps).unwrap();
        assert!(again.applied.is_empty(), "a recorded step ran twice");
    }

    /// A dry run says what it would apply, and applies none of it.
    #[test]
    fn a_dry_run_changes_nothing() {
        let s = Scratch::new("migrate-dry", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        c.batch_execute(&format!(
            "ALTER TABLE {}.patches DROP COLUMN notes;",
            s.name
        ))
        .unwrap();

        let m = migrate_with(&mut c, &s.name, "", true, &and(NOTES)).unwrap();
        assert_eq!(
            m.applied,
            vec![NOTES.id],
            "the dry run did not see the pending step"
        );
        assert!(
            !has_column(&mut c, &s.name, "patches", "notes"),
            "a dry run altered the table"
        );
        assert!(!recorded(&mut c, &s.name).contains(&NOTES.id.to_string()));
        assert!(!shape_left(&mut c, &s.name));
    }

    /// A step `schema.pg.sql` does not also carry is refused, whole.
    ///
    /// The rule that keeps a migrated box and a built one the same shape,
    /// and the one a person forgets: the step runs, and the file is not
    /// edited. Every box that migrated then has a column no rebuild makes.
    #[test]
    fn a_step_the_file_does_not_carry_is_rolled_back() {
        let s = Scratch::new("migrate-unfiled", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        let step = Migration {
            id: "2026-09-24-only-here",
            sql: "ALTER TABLE patches ADD COLUMN only_here BIGINT;",
        };
        let m = migrate_with(&mut c, &s.name, "", false, &and(step)).unwrap();
        assert!(
            m.drift.iter().any(|d| d.starts_with("patches: only_here")),
            "the step's column was not reported: {:#?}",
            m.drift
        );
        assert!(
            !has_column(&mut c, &s.name, "patches", "only_here"),
            "it was committed anyway"
        );
        assert!(
            !recorded(&mut c, &s.name).contains(&step.id.to_string()),
            "the step was recorded as applied"
        );
    }

    /// Drift made by hand is found, whichever side it is on.
    ///
    /// A missing index and a changed default: the two kinds of difference a
    /// row count cannot see, and the ones the alter scripts made most.
    #[test]
    fn a_hand_change_is_reported_and_nothing_is_committed() {
        let s = Scratch::new("migrate-drift", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        c.batch_execute(&format!(
            "DROP INDEX {n}.creatures_zone_name;
             ALTER TABLE {n}.patches ALTER COLUMN name SET DEFAULT 'x';
             CREATE TABLE {n}.stray (n BIGINT);",
            n = s.name
        ))
        .unwrap();
        let m = migrate(&mut c, &s.name, "", false).unwrap();
        let has = |what: &str| m.drift.iter().any(|d| d.starts_with(what));
        assert!(
            has("creatures: index creatures_zone_name"),
            "{:#?}",
            m.drift
        );
        assert!(has("patches: name"), "{:#?}", m.drift);
        assert!(has("table stray"), "{:#?}", m.drift);
        assert!(!shape_left(&mut c, &s.name));
    }

    /// A box a newer build migrated is not compared with an older shape.
    #[test]
    fn a_step_this_build_does_not_know_is_refused() {
        let s = Scratch::new("migrate-newer", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        c.batch_execute(&format!(
            "INSERT INTO {}.schema_migrations VALUES ('2099-01-01-from-the-future', 0);",
            s.name
        ))
        .unwrap();
        let e = migrate(&mut c, &s.name, "", false).err().expect("refused");
        assert!(format!("{e}").contains("2099-01-01-from-the-future"), "{e}");
    }

    /// The upload tables go only when they are empty.
    ///
    /// The first real step, and a drop: it runs on production, so the
    /// refusal is the part worth pinning.
    #[test]
    fn the_upload_tables_are_dropped_only_when_empty() {
        let s = Scratch::new("migrate-uploads", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        let step = MIGRATIONS[0];
        let n = &s.name;
        // A box as it stood before the step, holding one token.
        c.batch_execute(&format!(
            "DELETE FROM {n}.schema_migrations WHERE id = '{id}';
             CREATE TABLE {n}.contributor_tokens (digest TEXT PRIMARY KEY);
             CREATE TABLE {n}.uploaded_logs (name TEXT PRIMARY KEY);
             INSERT INTO {n}.contributor_tokens VALUES ('x');",
            id = step.id
        ))
        .unwrap();

        let e = migrate(&mut c, n, "", false)
            .err()
            .expect("a row in one refuses the step");
        assert!(
            format!("{e:#}").contains("contributor_tokens holds 1 row"),
            "{e:#}"
        );
        let still: bool = c
            .query_one(
                "SELECT to_regclass($1) IS NOT NULL",
                &[&format!("{n}.uploaded_logs")],
            )
            .unwrap()
            .get(0);
        assert!(still, "a refused step dropped a table anyway");

        c.batch_execute(&format!("DELETE FROM {n}.contributor_tokens;"))
            .unwrap();
        let m = migrate(&mut c, n, "", false).unwrap();
        assert_eq!(m.applied, vec![step.id]);
        assert!(m.drift.is_empty(), "{:#?}", m.drift);
    }

    /// EQLDB-194: the step takes `contributor` out of five item keys. A
    /// schema at the old key moves to the new one with no drift; one that
    /// holds an item under two contributors is refused, whole, rather than
    /// losing either reading.
    #[test]
    fn item_readings_move_to_a_key_without_the_contributor() {
        let step = "2026-11-13-item-readings-keyed-on-the-item";
        // The old keys, put back by hand on a current schema.
        let old = |n: &str| {
            format!(
                "DELETE FROM {n}.schema_migrations WHERE id = '{step}';
                 ALTER TABLE {n}.item_facts DROP CONSTRAINT item_facts_pkey,
                     ADD PRIMARY KEY (contributor, base_key, tier);
                 ALTER TABLE {n}.item_facts_stats DROP CONSTRAINT item_facts_stats_pkey,
                     ADD PRIMARY KEY (contributor, base_key, tier, name);
                 ALTER TABLE {n}.item_augments DROP CONSTRAINT item_augments_pkey,
                     ADD PRIMARY KEY (contributor, base_key, tier, slot);
                 ALTER TABLE {n}.item_effects DROP CONSTRAINT item_effects_pkey,
                     ADD PRIMARY KEY (contributor, base_key, tier, kind, spell_key);
                 ALTER TABLE {n}.item_ids DROP CONSTRAINT item_ids_pkey,
                     ADD PRIMARY KEY (contributor, base_key, item_id);
                 INSERT INTO {n}.item_ids (contributor, item, base_key, item_id, grades_held)
                     VALUES ('a', 'Rusty Dagger', 'rusty dagger', 7, '[]');"
            )
        };

        let s = Scratch::new("migrate-item-keys", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        c.batch_execute(&old(&s.name)).unwrap();
        let m = migrate(&mut c, &s.name, "", false).unwrap();
        assert_eq!(m.applied, vec![step]);
        assert!(m.drift.is_empty(), "{:#?}", m.drift);

        let s = Scratch::new("migrate-item-keys-twice", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        c.batch_execute(&old(&s.name)).unwrap();
        c.batch_execute(&format!(
            "INSERT INTO {}.item_ids (contributor, item, base_key, item_id, grades_held)
                 VALUES ('b', 'Rusty Dagger', 'rusty dagger', 7, '[]');",
            s.name
        ))
        .unwrap();
        assert!(
            migrate(&mut c, &s.name, "", false).is_err(),
            "an item held under two contributors was migrated anyway"
        );
        let rows: i64 = c
            .query_one(&format!("SELECT count(*) FROM {}.item_ids", s.name), &[])
            .unwrap()
            .get(0);
        assert_eq!(rows, 2, "a refused step still lost a reading");
    }

    /// The fight tables, and the kill's link into them, come off a schema
    /// still carrying them, and what is left matches `schema.pg.sql`.
    ///
    /// Built on a current schema with the old shape put back by hand: two
    /// fight tables, a mark, and `raid_kills.fight_start`. Production carried
    /// all ten tables and the column when the step was written.
    #[test]
    fn a_schema_with_fights_loses_them() {
        let s = Scratch::new("migrate-fights", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        let step = "2026-11-13-remove-fights";
        let n = &s.name;
        c.batch_execute(&format!(
            "DELETE FROM {n}.schema_migrations WHERE id = '{step}';
             CREATE TABLE {n}.fights (character TEXT, server TEXT, start BIGINT);
             CREATE TABLE {n}.fight_timeline (character TEXT, seq BIGINT);
             ALTER TABLE {n}.raid_kills ADD COLUMN fight_start BIGINT;
             INSERT INTO {n}.published (kind, key, marked) VALUES
                 ('fight', 'freeport/Corwin/1', 1), ('quest', 'a quest', 1);"
        ))
        .unwrap();
        let m = migrate(&mut c, n, "", false).unwrap();
        assert_eq!(m.applied, vec![step]);
        assert!(m.drift.is_empty(), "{:#?}", m.drift);
        let left: i64 = c
            .query_one(
                "SELECT count(*) FROM information_schema.tables
                  WHERE table_schema = $1 AND table_name LIKE 'fight%'",
                &[n],
            )
            .unwrap()
            .get(0);
        assert_eq!(left, 0, "a fight table survived the step");
        let marks: Vec<String> = c
            .query(
                &format!("SELECT kind FROM {n}.published ORDER BY kind"),
                &[],
            )
            .unwrap()
            .iter()
            .map(|r| r.get(0))
            .collect();
        assert_eq!(marks, ["quest"], "only the fight's mark goes");
    }

    /// A table the backup cannot read is granted to it.
    #[test]
    fn the_backup_is_granted_every_table() {
        let s = Scratch::new("migrate-backup", true).unwrap();
        let mut c = connect(s.url()).unwrap();
        let exists: bool = c
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'eqldb_backup')",
                &[],
            )
            .unwrap()
            .get(0);
        assert!(
            exists,
            "the test box has no eqldb_backup role, so this proves nothing"
        );
        let step = "2026-09-23-let-the-backup-read-every-table";
        let seq_step = "2026-09-23-let-the-backup-read-every-sequence";
        let n = &s.name;
        c.batch_execute(&format!(
            "DELETE FROM {n}.schema_migrations WHERE id IN ('{step}', '{seq_step}');
             REVOKE SELECT ON {n}.character_gear FROM eqldb_backup;
             REVOKE SELECT ON SEQUENCE {n}.character_snapshots_id_seq FROM eqldb_backup;"
        ))
        .unwrap();
        let can_seq = |c: &mut Client| -> bool {
            c.query_one(
                "SELECT has_sequence_privilege('eqldb_backup', $1, 'SELECT')",
                &[&format!("{n}.character_snapshots_id_seq")],
            )
            .unwrap()
            .get(0)
        };
        let can = |c: &mut Client| -> bool {
            c.query_one(
                "SELECT has_table_privilege('eqldb_backup', $1, 'SELECT')",
                &[&format!("{n}.character_gear")],
            )
            .unwrap()
            .get(0)
        };
        assert!(!can(&mut c));
        assert!(!can_seq(&mut c));
        let m = migrate(&mut c, n, "", false).unwrap();
        assert_eq!(m.applied, vec![step, seq_step]);
        assert!(
            can(&mut c),
            "the step ran and the backup still cannot read character_gear"
        );
        assert!(
            can_seq(&mut c),
            "the backup still cannot read the one sequence pg-backup refused on"
        );
    }

    /// A schema name that is not a bare identifier is refused.
    #[test]
    fn a_schema_name_has_to_be_an_identifier() {
        assert!(check_schema_name("game_next").is_ok());
        assert!(check_schema_name("t_1234_0_probe").is_ok());
        assert!(check_schema_name("game; DROP SCHEMA site").is_err());
        assert!(
            check_schema_name("Game").is_err(),
            "uppercase would need quoting"
        );
        assert!(check_schema_name("").is_err());
    }

    /// EQLDB-285: neither a userinfo password nor a `?password=` one reaches
    /// the description, the store's `Debug`, a refused connection's error or
    /// a parse failure's. Port 1 on loopback refuses at once, so this needs
    /// no server.
    #[test]
    fn a_password_in_either_place_never_reaches_a_diagnostic() {
        const USERINFO: &str = "SENTINELuserinfo7731";
        const QUERY: &str = "SENTINELquery7731";
        let urls = [
            format!("postgresql://eqldb:{USERINFO}@127.0.0.1:1/eqldb"),
            format!("postgresql://eqldb@127.0.0.1:1/eqldb?password={QUERY}&sslmode=disable"),
            format!("postgresql://127.0.0.1:1/eqldb?user=eqldb&password={QUERY}"),
        ];
        for url in &urls {
            let src = crate::store::Source::parse(url, "game").unwrap();
            let err = connect(url).err().expect("port 1 refuses");
            let said = [
                src.describe(),
                format!("{src:?}"),
                format!("{err:#}"),
                format!("{err:?}"),
            ];
            for s in &said {
                assert!(
                    !s.contains(USERINFO) && !s.contains(QUERY),
                    "{s} leaks a password from {url}"
                );
            }
            // And still says where: an allowlist that dropped everything
            // would pass the line above.
            assert_eq!(src.describe(), "postgresql://127.0.0.1:1/eqldb schema game");
        }
        // A string that is not a URL is not quoted back either.
        let bad = format!("mysql://u:{USERINFO}@h/db");
        let e = crate::store::Source::parse(&bad, "game").unwrap_err();
        assert!(!format!("{e:#}").contains(USERINFO), "{e:#}");
        assert_eq!(
            describe_url(&format!("postgresql://u:{USERINFO}@[bad")),
            "an unparseable database URL"
        );
    }
}
