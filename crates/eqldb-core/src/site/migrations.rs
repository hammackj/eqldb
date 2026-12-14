//! The site schema's migration steps, in order.
//! Moved out of site.rs by EQLDB-204.

/// The first migration step. Appended to, never edited — see [`Site::migrate`].
/// How many steps there are. Named so the tests assert against the
/// migration rather than against a number somebody has to remember to bump
/// in four places -- which is how the first three of them went stale.
pub const STEPS: i64 = 9;

pub(crate) const STEP_1: &str = "
CREATE TABLE IF NOT EXISTS accounts (
    id           TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    display_key  TEXT NOT NULL UNIQUE,
    role         TEXT NOT NULL,
    created      BIGINT NOT NULL,
    disabled     BIGINT NOT NULL DEFAULT 0
);

-- A password is not a column on an account, and that is the decision this
-- schema is shaped around. `provider` says what kind of proof this is:
-- 'password' with the username as `subject` and a PHC string as `secret`,
-- and later 'discord' with a snowflake as `subject` and an empty secret.
-- Same rows, no schema change, and one account can hold both -- which is
-- what lets somebody link Discord to a login they already have.
CREATE TABLE IF NOT EXISTS credentials (
    provider   TEXT NOT NULL,
    subject    TEXT NOT NULL,
    account_id TEXT NOT NULL,
    secret     TEXT NOT NULL,
    created    BIGINT NOT NULL,
    last_used  BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (provider, subject)
);
CREATE INDEX IF NOT EXISTS credentials_account ON credentials (account_id);

-- The digest of a session token, never the token. Copied from
-- `contributor_tokens`, which has worked in production since uploads opened:
-- a database that can print a session cookie is a session cookie that leaks
-- with every backup.
--
-- Expiry is compared on read rather than swept by a job, so a session is
-- dead the moment it expires and not the next time something runs.
CREATE TABLE IF NOT EXISTS sessions (
    digest     TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    issued     BIGINT NOT NULL,
    expires    BIGINT NOT NULL,
    last_seen  BIGINT NOT NULL,
    user_agent TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS sessions_account ON sessions (account_id);
CREATE INDEX IF NOT EXISTS sessions_expires ON sessions (expires);
";

/// The second migration step: authored content.
///
/// # Why one table and not one per kind
///
/// Because the thing being modelled is a *workflow*, and the workflow is the
/// same for all of them: something is written, somebody looks at it, and it
/// goes live or it does not. A recipe, a raid, a quest and an item read off a
/// screenshot differ in what they say and not at all in how they are
/// reviewed. Four tables would be four copies of the state machine, and the
/// review queue -- which is one list, sorted by age, across every kind --
/// would be a four-way union to build the most-used page.
///
/// The cost is that `payload` is JSON and the database does not check its
/// shape. That cost is smaller than it looks: the shape is checked in Rust on
/// the way in, which is where it is checked today as well -- `assets/
/// recipes.json` has no schema either, and the builder is what refuses a
/// recipe with no components.
///
/// # The partial unique index is the whole publishing model
///
/// At most one row per (kind, key) may be `published`. That single constraint
/// is what makes "mark it good and it goes live" mean something: publishing a
/// second version of a recipe has to move the first out of that state, and
/// the database refuses any arrangement where two rows both claim to be the
/// live one. Both engines support the partial index.
pub(crate) const STEP_2: &str = "
CREATE TABLE IF NOT EXISTS content (
    id         TEXT PRIMARY KEY,
    -- 'recipe', 'raid', 'quest', 'item'. Not an enum: a new kind is a new
    -- string and a match arm, not a migration.
    kind       TEXT NOT NULL,
    -- The identity within the kind, folded the way the rest of the site folds
    -- names -- see `store::key`. Two people stating 'Fish Scales' and 'fish
    -- scales' are editing one thing.
    key        TEXT NOT NULL,
    -- 'draft', 'review', 'published', 'rejected'. See `State`.
    state      TEXT NOT NULL,
    -- The kind's own shape, as JSON. For a recipe this is the object
    -- assets/recipes.json held, which is what makes the import a copy.
    payload    TEXT NOT NULL,
    -- 'web', 'ocr', 'import'. Where it came from, which the review queue
    -- shows: a reading off a screenshot deserves a different amount of
    -- suspicion from a recipe somebody typed.
    source     TEXT NOT NULL,
    -- site.accounts.id, or '' for something no person authored.
    author_id  TEXT NOT NULL DEFAULT '',
    created    BIGINT NOT NULL,
    updated    BIGINT NOT NULL,
    -- Who decided, and when. `published` in the game schema records that a
    -- decision was made and has never been able to say by whom, because until
    -- now there was no whom. This is that column.
    decider_id TEXT NOT NULL DEFAULT '',
    decided    BIGINT NOT NULL DEFAULT 0,
    -- Why it was rejected, or a note from whoever wrote it.
    note       TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX IF NOT EXISTS content_live
    ON content (kind, key) WHERE state = 'published';
CREATE INDEX IF NOT EXISTS content_queue ON content (state, created);
CREATE INDEX IF NOT EXISTS content_kind ON content (kind, key);
CREATE INDEX IF NOT EXISTS content_author ON content (author_id);
";

/// Editorial marks, moved out of `game` where a publish deleted them.
///
/// The shape is `game.published`'s, plus the column that was missing:
/// `decider_id`. The primary key is the same pair, so a row carries across
/// unchanged and every gate query that reads `published` reads the same thing
/// after the copy is laid down. See `site::marks`.
///
/// `flags` is `game.item_flags` with the same addition. It holds nothing on
/// production today, which is exactly why moving it now is cheap.
pub(crate) const STEP_3: &str = "
    CREATE TABLE IF NOT EXISTS marks (
        kind       TEXT NOT NULL,
        key        TEXT NOT NULL,
        marked     BIGINT NOT NULL,
        -- Empty for anything carried across from `game`, because nothing
        -- recorded who decided and an invented answer is worse than none.
        decider_id TEXT NOT NULL DEFAULT '',
        PRIMARY KEY (kind, key)
    );
    CREATE INDEX IF NOT EXISTS marks_kind ON marks (kind);
    CREATE INDEX IF NOT EXISTS marks_decider ON marks (decider_id);

    CREATE TABLE IF NOT EXISTS flags (
        base_key   TEXT PRIMARY KEY,
        note       TEXT NOT NULL,
        flagged_at BIGINT NOT NULL,
        decider_id TEXT NOT NULL DEFAULT ''
    );
";

/// What has been ingested into this server directly, and by whom.
///
/// # Why it is here and not in `game`
///
/// `game.bundles` already records a row per bundle -- id, contributor,
/// generator, when -- and it has 285 of them. It is not this, because a
/// rebuild replaces the whole of `game` with a copy of the workstation's
/// SQLite, and a bundle ingested on the server is exactly what that file does
/// not have. Measured on eqldb-dev on 4 September: `bundles 286 live, 285
/// incoming`, and the run deleted the row for the ingest that had happened
/// there an hour earlier.
///
/// So the record of what reached *this server* has to live where a rebuild
/// cannot reach, which is `site` -- the same reason the editorial marks moved
/// there in EQLDB-190. `deploy/rebuild.sh` re-lays `site` over `game` after
/// every promote and never the other way round.
///
/// # What it is for
///
/// Answering "did that land, and what did it change" without reading a
/// terminal's scrollback, and being the denominator for any later claim about
/// coverage. It is deliberately not a guard on anything: nothing reads it to
/// decide whether to proceed, so a missing row cannot break a deploy, and a
/// row is written after the ingest has already succeeded.
///
/// # Why the site credential writes it
///
/// `eqldb_ingest` is revoked from `site` on purpose, so that an import cannot
/// destroy what a person wrote. That revocation is worth more than the
/// convenience of letting the importer append here, so the worker is handed
/// `EQLDB_WEB_DB` for this one step -- the same arrangement `--publish` has
/// always used to lay the overlay back after a promote.
pub(crate) const STEP_4: &str = "
    CREATE TABLE IF NOT EXISTS ingest_log (
        -- The bundle's own id, which is a digest of its contents, so the same
        -- bundle ingested twice is two rows with one id rather than two
        -- unrelated events. Not a primary key for that reason: re-ingesting
        -- is ordinary and each occurrence is a fact.
        bundle_id    TEXT NOT NULL,
        contributor  TEXT NOT NULL,
        -- What the bundle said it was complete for, or empty for the whole of
        -- a contributor. Nothing sets this yet; the column is here so that a
        -- scope-limited bundle does not need a migration to be recorded. See
        -- the `scope` work on lisy6p6.
        scope        TEXT NOT NULL DEFAULT '',
        generator    TEXT NOT NULL,
        generated_at BIGINT NOT NULL,
        ingested_at  BIGINT NOT NULL,
        -- How it arrived: `worker` for a log parsed on this server, `api` for
        -- a bundle posted to it. A rebuild is not in here -- it is not an
        -- ingest, and it is the thing this table exists to survive.
        arrived_by   TEXT NOT NULL,
        -- Free text from the ingest's own summary, so a row says what it did
        -- rather than only that it happened.
        summary      TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX IF NOT EXISTS ingest_log_who ON ingest_log (contributor);
    CREATE INDEX IF NOT EXISTS ingest_log_when ON ingest_log (ingested_at);
";

/// An icon chosen by a person looking at the window, rather than matched.
///
/// `game.item_icons` is where the reader looks, and a publish replaces the
/// whole of `game` --- so a pick made on the site and written only there
/// survives until the next publish and no longer. That is the same trap
/// `marks` was moved out of, and this is the same shape of answer: the site
/// holds the source, `--promote-content` lays the copy down again afterwards.
///
/// Keyed on `base_key` alone, unlike the copy, which is keyed on
/// `(contributor, base_key)`. Contributed icons are evidence --- two people
/// photographing the same item and matching different icons is a
/// disagreement worth keeping --- while a pick is a decision, and a second
/// decision about one item replaces the first rather than sitting beside it.
///
/// `score` and `gap` are the matcher's, carried through when the pick came
/// from a ranked candidate and left at zero when somebody chose it by eye.
/// Zero is not a low score here, it is the absence of one, and the two are
/// worth telling apart when a pick is later questioned.
pub(crate) const STEP_5: &str = "
    CREATE TABLE IF NOT EXISTS icon_picks (
        base_key   TEXT PRIMARY KEY,
        item       TEXT NOT NULL,
        icon       BIGINT NOT NULL,
        score      REAL NOT NULL DEFAULT 0,
        gap        REAL NOT NULL DEFAULT 0,
        -- The crop it was picked off, so the decision can be re-examined
        -- against the same pixels.
        evidence   TEXT NOT NULL DEFAULT '',
        picked     BIGINT NOT NULL,
        decider_id TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX IF NOT EXISTS icon_picks_decider ON icon_picks (decider_id);
";

/// What an editor decided about a bundle that arrived over the API.
///
/// # Why it is here and not beside the bundle
///
/// The upload record lives in `state.sqlite` beside the uploads (see
/// `uploads::state`), which only records arrival and ingest; `game` is
/// rebuilt by a publish --- and a decision a publish can reset is a decision
/// that has to be made twice. `site` is what survives one, which is the same argument
/// `site.marks` is here for.
///
/// # Why the importer can read it at all
///
/// It cannot, with its own credential: `eqldb_ingest` has no rights on this
/// schema, deliberately. `deploy/worker.sh` already hands the worker a
/// *second* credential for `site.ingest_log`, and this is read through that
/// one. So the worker holds both for the length of a run and the endpoint
/// holds neither --- which keeps the property that matters, that a form on a
/// page cannot write what a bundle says.
pub(crate) const STEP_6: &str = "
    CREATE TABLE IF NOT EXISTS bundle_decisions (
        contributor TEXT   NOT NULL,
        bundle_id   TEXT   NOT NULL,
        -- 'accepted' or 'rejected'. A string rather than a boolean because
        -- the third state is the important one and it is the *absence* of a
        -- row: undecided, which is where every bundle starts and which the
        -- importer refuses to act on.
        decision    TEXT   NOT NULL,
        -- Required for a rejection, as `/reviews` already insists: the reason
        -- is what the sender is given to fix, and a rejection without one is
        -- a submission nobody can act on.
        why         TEXT   NOT NULL DEFAULT '',
        decider_id  TEXT   NOT NULL DEFAULT '',
        decided     BIGINT NOT NULL,
        PRIMARY KEY (contributor, bundle_id)
    );
    CREATE INDEX IF NOT EXISTS bundle_decisions_state
        ON bundle_decisions (decision);
";

/// What each stored bundle carried, per table.
///
/// Recorded so that a bundle can be read against the sender's own history
/// rather than against a number somebody picked. 1,673 new drops is either a
/// good evening or a parser fault, and nothing on the page could tell the
/// difference while every bundle was the first one anybody had counted.
///
/// In `site` and not `game` for the reason the decisions are: a publish
/// rebuilds `game`, and a history a publish resets is not a history. It is
/// also the schema `eqldb_web` may write, and this is written by the endpoint
/// that receives the bundle -- which holds no importer credential and must
/// not need one to keep a count of what it was handed.
///
/// One row per table rather than a total: the outlier worth catching is a
/// single section out of proportion, and a total hides exactly that. Sections
/// carrying nothing are stored as zeroes rather than left out, so a section
/// that *stops* appearing is as visible as one that grows.
pub(crate) const STEP_7: &str = "
    CREATE TABLE IF NOT EXISTS bundle_census (
        contributor TEXT   NOT NULL,
        bundle_id   TEXT   NOT NULL,
        -- The table the rows land in, not the label the page shows. The
        -- label is presentation and has been reworded twice; the table name
        -- is what `INGEST_CLEARS` and the ingest itself use.
        table_name  TEXT   NOT NULL,
        rows        BIGINT NOT NULL,
        -- When the bundle was built, not when it was counted: the history
        -- this supports is ordered by when the evidence was gathered, and a
        -- bundle sent late is not thereby recent.
        generated_at BIGINT NOT NULL DEFAULT 0,
        recorded    BIGINT NOT NULL,
        PRIMARY KEY (contributor, bundle_id, table_name)
    );
    CREATE INDEX IF NOT EXISTS bundle_census_history
        ON bundle_census (contributor, table_name);
";

/// What the icon matcher thinks an item's sprite is, before anybody decides.
///
/// The picker could already draw a suggestion and a shortlist --- it was
/// written for the review queue, where a reading arrives carrying the
/// matcher's answer for the window it was cut from. An item that was accepted
/// long ago has no reading in front of it, so the same picker opened from an
/// item page had nothing to offer and fell back to a number box over 13,644
/// sprites. That is not a picker; it is a haystack with a form on it.
///
/// The ranking cannot be computed here. It needs the crop, the client's icon
/// atlases and about four seconds of numpy per item --- a workstation build
/// (`pipeline/rank_icons.py`), not a query. So the answer is carried in and
/// kept, and this is where it lands.
///
/// A suggestion is not a decision and is deliberately a different table from
/// [`icon_picks`]. Two things follow from that: a suggestion never reaches
/// `game.item_icons` and so never puts a sprite on a page by itself, and a
/// pick made against one leaves the suggestion in place --- so a decision can
/// still be re-examined against the ranking it was made from.
///
/// Keyed on `base_key`, like the pick: the ranking is about the item, and a
/// re-run over a better crop replaces the earlier answer rather than sitting
/// beside it.
pub(crate) const STEP_8: &str = "
    CREATE TABLE IF NOT EXISTS icon_suggestions (
        base_key   TEXT PRIMARY KEY,
        item       TEXT NOT NULL,
        icon       BIGINT NOT NULL,
        -- DOUBLE PRECISION, not REAL. On SQLite the two are the same eight
        -- bytes; on PostgreSQL `REAL` is float4 and a bound `f64` is refused
        -- outright with `incorrect binary data format in bind parameter 4`.
        -- That is what STEP_9 is repairing, and repeating the mistake in a
        -- table created after it would be a good joke at nobody's expense.
        score      DOUBLE PRECISION NOT NULL DEFAULT 0,
        gap        DOUBLE PRECISION NOT NULL DEFAULT 0,
        -- The runners-up, best first, as JSON `[[icon, score], ...]`. Text
        -- rather than a second table because nothing ever queries inside it:
        -- it is read whole, for one item, to draw twelve buttons.
        candidates TEXT NOT NULL DEFAULT '[]',
        -- The crop it was ranked off, so a wrong suggestion can be traced to
        -- the picture that produced it rather than argued about.
        evidence   TEXT NOT NULL DEFAULT '',
        ranked_at  BIGINT NOT NULL
    );
";

/// Give `icon_picks.score` and `.gap` a type PostgreSQL will accept.
///
/// # The bug
///
/// They were declared `REAL`. On SQLite that is an eight-byte float and the
/// declaration is barely more than a comment; on PostgreSQL it is `float4`,
/// and the driver refuses a bound `f64` against it:
///
/// ```text
/// ERROR: incorrect binary data format in bind parameter 4
/// ```
///
/// `Site::pick_icon` binds `f64`, and `$4` is `score`. So **every icon pick
/// made on the live site has failed**, since the day the site moved to
/// PostgreSQL. Read back off production on 10 September: `site.icon_picks`
/// held zero rows and `game.item_icons` held none under `site-pick`.
///
/// Found by writing the round-trip test this table never had. It is the
/// failure `EQLDB-209` and the `rowid` incident are both about, and the rule
/// they produced said exactly what would have caught it: new SQL is
/// SQLite-only until a PostgreSQL test *reads it back*. This table shipped
/// with neither.
///
/// # Why a rebuild rather than an ALTER
///
/// `ALTER TABLE ... ALTER COLUMN ... TYPE` is PostgreSQL-only; SQLite has no
/// such statement and would fail the whole step. Create, copy, drop, rename
/// is four statements both engines run, and it carries whatever a workstation
/// has picked locally --- which is the only place a pick can have survived.
pub(crate) const STEP_9: &str = "
    CREATE TABLE icon_picks_v2 (
        base_key   TEXT PRIMARY KEY,
        item       TEXT NOT NULL,
        icon       BIGINT NOT NULL,
        score      DOUBLE PRECISION NOT NULL DEFAULT 0,
        gap        DOUBLE PRECISION NOT NULL DEFAULT 0,
        evidence   TEXT NOT NULL DEFAULT '',
        picked     BIGINT NOT NULL,
        decider_id TEXT NOT NULL DEFAULT ''
    );
    INSERT INTO icon_picks_v2
        (base_key, item, icon, score, gap, evidence, picked, decider_id)
    SELECT base_key, item, icon, score, gap, evidence, picked, decider_id
      FROM icon_picks;
    DROP TABLE icon_picks;
    ALTER TABLE icon_picks_v2 RENAME TO icon_picks;
    CREATE INDEX IF NOT EXISTS icon_picks_decider ON icon_picks (decider_id);
";
