# eqldb

EverQuest Legends: items, creatures, zones, quests, spells and alternate
advancement, built from parsed logs and the client's own tables.

**Archive.** eqldb.hammackj.com, the site this code ran, is no longer
updated and goes offline on January 1, 2027. What it knew is here: the code,
and the site's whole database as CSV in [`data/`](data/), which loads back
into PostgreSQL and serves the same pages. See
[The archived data](#the-archived-data).

Contact: Jacob Hammack <jacob.hammack@hammackj.com>.

It was split from eqdb, which serves classic EverQuest. The two games share a
lineage and a parser and diverge everywhere else: different items, different
AA, different zones, and an instance system only one of them has. One schema
carrying both meant a game column on every table and a filter on every query,
so they are two sites now. See [The game, named once](#the-game-named-once).

Data comes in as *bundles* exported from the history that
[Norrlog](https://github.com/hammackj/norrlog), the log parser, keeps. The site
serves it read-only. Public read, private write: the way in is `eqldb-ingest`
on the host, or, where it is switched on, a screenshot or a bundle posted by
someone the operator lists in `EQLDB_UPLOADERS`. See
[Contributions over HTTP](#contributions-over-http).

---

## The archived data

`data/` is the production database as it stood when the site was retired,
one CSV per table:

- `data/game/` is all 76 tables of the `game` schema: items and their
  readings, creatures, drops, vendors, quests, recipes, spells, AA,
  achievements, factions, zones, patches and the rest. It includes what the
  editors never released; the `published` table carries the release marks.
- `data/site/` is what the editors wrote and decided: authored content,
  release marks, item flags, and icon picks and suggestions. The site already
  carries the result of these in `game`; they are here to be read.
- `data/MANIFEST.json` lists every file with its row count and sha256.

Accounts, password hashes, sessions and upload records are not included,
and the dump refuses to write anything that looks like a key or a password.
Every contributor's characters, the author's included, appear under
pseudonyms everywhere they were named, log file names included. Other
players are left out: quest dialogue read from logs keeps the contributor's
own lines and the NPCs' answers to them, and players' pets and mounts
recorded as creatures are gone.

In the CSVs, `\N` is NULL and an empty field is an empty string.

Whose data it is: the spells, items and other tables read from the client
are Daybreak's game data; the rest was observed in play, from logs and
screenshots taken by the author and a handful of contributors.

To serve it again you need PostgreSQL with `pg_trgm`, `psql` and Python 3.
The connection comes from libpq's environment, never from the command line:

```sh
export PGHOST=localhost PGUSER=eqldb PGDATABASE=eqldb   # and PGPASSWORD, or ~/.pgpass
tools/archive-load.sh            # builds schema.pg.sql in `game` and loads data/game/

cargo build --release --locked -p eqldb-web
EQLDB_DATABASE=postgresql://eqldb:PASSWORD@localhost/eqldb \
EQLDB_SECTIONS=spells,items,zones,factions,achievements,skills,aa,servers,quests,expansions,patches,tradeskills \
EQLDB_EXPANSIONS="EverQuest,Rulers of Kunark" EQLDB_LEVEL_CAP=55 \
  target/release/eqldb-web --listen 127.0.0.1:8778
```

Those settings are the ones the site ran with at the end. Add
`EQLDB_SHOW_UNPUBLISHED=1` to see what was held back. The load is one
transaction and checks every row count; `--schema NAME` loads somewhere other
than `game`, and `--replace` drops an existing schema of that name first.
Icons and maps are not in the repository (see
[below](#icons-and-maps-are-not-in-the-repository)); without them the pages
work and show none.

`tools/archive-dump.py` is what wrote `data/`, from a running deployment.

## The shape of it

```
game logs ──► eqldb-logscan ──► history.db ──► eqldb-export ──► bundle.json ──► eqldb-ingest ──► PostgreSQL ──► eqldb-web
                                                                (a contract)                                    (the site)
```

Six crates:

| Crate | What it is |
|---|---|
| `eqldb-core` | The site database, its schema and migrations, and the formatters |
| `eqldb-logscan` | Reads logs into a history database, and the per-log reports |
| `eqldb-export` | Reads a history database, writes a bundle |
| `eqldb-ingest` | Loads a bundle, or one of the client's tables, into the site database |
| `eqldb-web` | Serves the site; also administers accounts, tokens and authored content |
| `eqldb-worker` | Ingests bundles posted to `POST /api/bundle` |

The domain model is **not redeclared**. `eqldb-core` depends on the parser's
crate, `norrlog-core` (aliased to its old name, `eqlparser-core`, in
`Cargo.toml`), so a recipe, a creature profile, a zone mode, the game tag and
the bundle format itself are the same Rust types the parser emits. The two
sides cannot drift into disagreeing about what a fact is, which is the main
reason the site is written in Rust.

## Building

A Rust toolchain is all a build needs. `norrlog-core` comes from
[its public repository](https://github.com/hammackj/norrlog-engine) at the commit
`Cargo.toml` pins, so a fresh clone builds on its own:

```sh
cargo build --release --locked
```

To build against a local checkout of the parser while changing both, override
it in `.cargo/config.toml` (gitignored; the deploy refuses to build with it):

```toml
[patch."https://github.com/hammackj/norrlog-engine"]
norrlog-core = { path = "../norrlog-engine/crates/norrlog-core" }
```

The code is rustfmt-formatted. Run `cargo fmt -p <crate>` per crate rather
than `cargo fmt --all`, which also reaches a patched-in parser checkout.

## A local PostgreSQL

The site database is PostgreSQL and nothing else. The URL is read from
`EQLDB_DATABASE` and never from a flag, because it carries a password and a
process's arguments are world-readable. `--db` is refused.

Three things are required of the database:

- **`C.UTF-8` collation.** Name-ordered lists depend on it, and a database's
  collation cannot be changed after it is created.
- **`pg_trgm` installed in `public`.** `schema.pg.sql` names the operator
  class as `public.gin_trgm_ops` for the spell-name search index.
- **The ingest role can create schemas.** A load builds `game_next` beside
  the live `game` and then renames it into place, and a rename needs
  ownership.

On a Debian or Ubuntu server, `deploy/postgres-setup.sh` does all of this as
root: it installs PostgreSQL, creates the `eqldb` database and three roles
(`eqldb_web`, `eqldb_ingest`, `eqldb_backup`), applies the grants, reads them
back, and prints the new passwords once. It is idempotent.

Elsewhere (Arch, macOS, a container), do the same by hand as a superuser:

```sql
CREATE ROLE eqldb_ingest LOGIN PASSWORD 'change-me';
CREATE ROLE eqldb_web    LOGIN PASSWORD 'change-me';
CREATE DATABASE eqldb OWNER eqldb_ingest ENCODING 'UTF8'
    LC_COLLATE 'C.UTF-8' LC_CTYPE 'C.UTF-8' TEMPLATE template0;
\c eqldb
CREATE EXTENSION IF NOT EXISTS pg_trgm SCHEMA public;
GRANT CONNECT ON DATABASE eqldb TO eqldb_web;
GRANT USAGE ON SCHEMA public TO eqldb_web;
-- Every table the importer creates is readable by the site.
ALTER DEFAULT PRIVILEGES FOR ROLE eqldb_ingest GRANT SELECT ON TABLES TO eqldb_web;
-- Accounts, sessions and authored content. The importer never touches it.
CREATE SCHEMA IF NOT EXISTS site;
REVOKE ALL ON SCHEMA site FROM eqldb_ingest;
GRANT USAGE, CREATE ON SCHEMA site TO eqldb_web;
```

If your platform's libc has no `C.UTF-8` locale, PostgreSQL 17's builtin
provider supplies one (`LOCALE_PROVIDER builtin BUILTIN_LOCALE 'C.UTF-8'`).

The default privilege covers reads; `--grant-read eqldb_web` on each
`--pg-build` (see below) adds usage on the new schema and write access to the
few tables an editor writes, so nothing on `game` needs granting by hand.

A test database needs the same collation and `pg_trgm` in `public`, and a role
that may create schemas in it.

### Tests

The suite runs on PostgreSQL. Point `EQLDB_PG_TEST` at a database the tests
may scribble on (each makes and drops a scratch schema of its own) and run
`tools/test.sh`, which also checks rustfmt crate by crate and the deploy
scripts. `.github/workflows/ci.yml` does the same with a throwaway Postgres 16.

```sh
EQLDB_PG_TEST='postgresql://user:password@127.0.0.1/eqldb_test' tools/test.sh
```

The variable can also come from `deploy/deploy.pgtest.env` (gitignored).

## A first data load

End to end on one machine, with the roles above. `eqldb-logscan` reads game
logs into a history database; `eqldb-export` turns that into a bundle;
`eqldb-ingest` loads the bundle and the client's own tables into a fresh
schema, which is then promoted to `game`.

```sh
# 1. Read the logs. --emit writes build/history.db plus per-log reports.
./target/release/eqldb-logscan --emit build --game eql \
    "/path/to/EverQuest Legends/Logs/eqlog_<character>_<server>.txt"

# 2. Export a bundle. The history defaults to build/history.db.
./target/release/eqldb-export --contributor <you> \
    --servers assets/servers.json -o build/bundle.json

# 3. The client's spell file, read straight from an installation.
python3 tools/import-spells.py "/path/to/EverQuest Legends" --game eql -o build/spells.json

# 4. Build a new schema, load everything into it, then promote it.
export EQLDB_DATABASE='postgresql://eqldb_ingest:...@127.0.0.1/eqldb'
./target/release/eqldb-ingest --pg-build game_next --grant-read eqldb_web
export EQLDB_PG_SCHEMA=game_next
./target/release/eqldb-ingest build/bundle.json
./target/release/eqldb-ingest --spells build/spells.json \
    --wiki-spells assets/wiki-spells.json \
    --unobtainable assets/unobtainable-spells.json
unset EQLDB_PG_SCHEMA
./target/release/eqldb-ingest --pg-promote game_next

# 5. Serve it.
EQLDB_DATABASE='postgresql://eqldb_web:...@127.0.0.1/eqldb' \
    ./target/release/eqldb-web
```

The site listens on `127.0.0.1:8778` unless `--listen` or `EQLDB_LISTEN` says
otherwise. `--pg-promote` swaps in the new schema in one transaction and keeps
the previous one as `game_old`; a running site needs no restart.

**Load the spell tables together.** `--spells` replaces the spell table
wholesale, which removes what `--wiki-spells` and `--unobtainable` write onto
its rows. Given in one command, as above, all three commit in one
transaction, so a bad tag file leaves the previous release in place. Alone,
`--spells` loads the table bare. `eqldb-web` warns at start when either set
looks missing.

Other client tables load the same way, each from its importer in `tools/`:
`--factions` (`import-faction-client.py`), `--achievements`
(`import-achievements-client.py`), `--items` (`import-item-catalogue.py`),
`--patches` (`assets/patches.json`) and `--aa` (`assets/aa.json`).
`eqldb-ingest --help` prints the full list.

### Icons and maps are not in the repository

`assets/spells/`, `assets/items/` and `assets/maps/` are gitignored. The
icons are the game's artwork, extracted from a local installation; the maps
come from [eqmaps](https://github.com/hammackj/eqmaps). Without them the site
runs and shows no icons or maps.

```sh
python3 tools/extract-spell-icons.py "/path/to/EverQuest Legends" \
    -o assets/spells/everquest-legends
python3 tools/extract-item-icons.py "/path/to/EverQuest Legends"   # writes assets/items
mkdir -p assets/maps && cp ../eqmaps/site-maps/*.svg assets/maps/
```

`extract-item-icons.py` needs ImageMagick to re-encode the client's DDS
sheets. Serving the icons publicly is a decision for whoever runs the site;
nothing here makes it on their behalf.

### The whole pipeline, from one file

A full refresh has more in it than the steps above: several importers read
the log for what the parser does not model, others read the client's dumps,
and the export then takes a dozen paths. That lives in one config file rather
than a command line:

```sh
cp eqldb.example.json eqldb.json    # then edit the paths
tools/refresh.sh eqldb.json
```

`refresh.sh` runs the log scan, the importers, the spell and icon extraction
(when the config names a `game_dir`), the map copy (`site_maps`) and the
export, and then ingests everything on the build box named by `build_env`
through `deploy/worker.sh`. Setting up that env file is covered in
[deploy/DEPLOY.md](deploy/DEPLOY.md). It ends by listing every configured
source it could not include, since a bundle replaces everything its
contributor asserted and a skipped source is a removed one.

`eqldb-export --config eqldb.json` reads the same file if you want only that
step; a flag on the command line still wins over the file. Keys the exporter
does not use (`game`, `logs`, `game_dir`, `work_dir` and so on) are there so
one file describes the whole pipeline. An unknown key is rejected.

The wiki AA catalogue is not part of a refresh. Its output is committed; run
`tools/import-aa.py` by hand when it needs updating.

## Configuration

Every binary takes its database from `EQLDB_DATABASE` and its schema from
`EQLDB_PG_SCHEMA` (default `game`).

**`eqldb-web`**

| Variable | Default | Meaning |
|---|---|---|
| `EQLDB_LISTEN` | `127.0.0.1:8778` | Address to bind; `--listen` overrides |
| `EQLDB_ASSETS` | `./assets` | Where icons, maps and the JSON assets are read from |
| `EQLDB_BASE_URL` | empty | Absolute URL for link previews; `--base-url` overrides |
| `EQLDB_SECTIONS` | everything | Comma-separated sections to release; the rest answer 404 |
| `EQLDB_LEVEL_CAP` | `50` | Spells above it are hidden from the lists; a non-level refuses to start |
| `EQLDB_EXPANSIONS` | `EverQuest` | Expansions this server runs, spelled as the client spells them |
| `EQLDB_ACCOUNTS` | unset | `1` turns on logins, using the `site` schema; failure to open it is fatal |
| `EQLDB_UPLOADS` | unset | Directory for uploads and `state.sqlite`; unset, the upload endpoints are 404 |
| `EQLDB_UPLOADERS` | empty | Comma-separated contributors whose tokens are accepted; empty refuses all |
| `EQLDB_SHOW_UNPUBLISHED` | unset | `1` shows held-back content and gives the server an editor's rights; development only |
| `EQLDB_ERROR_DETAIL` | unset | `1` puts the reason on error pages |
| `EQLDB_MAX_DB_CONNS` | `24` | Most connections to `game` at once |
| `EQLDB_MAX_SITE_CONNS` | `8` | Most connections to `site` at once |

Section names are `SECTION_KEYS` in `crates/eqldb-core/src/store/types.rs`
(`items`, `spells`, `quests`, `aa`, `characters` and so on). A misspelt name
releases nothing, so the site prints what it released at start.

**`eqldb-ingest`**

| Variable | Meaning |
|---|---|
| `EQLDB_PG_READER` | Role `--pg-build` grants read access to; same as `--grant-read` |
| `EQLDB_UPLOADS` | Upload directory, for the token and upload commands; same as `--uploads-dir` |

**`eqldb-worker`**

| Variable | Meaning |
|---|---|
| `EQLDB_UPLOADS` | Where `eqldb-web` filed the posted bundles; same as `--uploads` |
| `EQLDB_WEB_DB` | The `site` role's URL, so the worker can record what it ingested there |

`EQLDB_SQL_TAP=<file>` makes any of them append every SQL statement to that
file, for profiling.

## Accounts

There is no signup. Accounts are made at a terminal on a machine that can
reach the database, with `EQLDB_DATABASE` set to the `eqldb_web` URL:

```sh
./target/release/eqldb-web --add-account <name> --role admin
```

It asks for the password twice. The first account has to be an admin, since
nothing else can make the second. Roles are `contributor`, `editor` and
`admin`; `--accounts`, `--set-role`, `--set-password`, `--disable-account`
and `--enable-account` manage them. The site uses them only when started with
`EQLDB_ACCOUNTS=1`, and `/login`, `/admin` and the review queue need it.

For local work without accounts, `EQLDB_SHOW_UNPUBLISHED=1` shows everything
and lets the server act as an editor.

## Spells, and why they are not in a bundle

Everything else here is somebody's observation, keyed on who observed it and
replaced wholesale when they contribute again. The spell database is not. It
is a file the client ships, `spells_us.txt`, caret-separated with no header and
identical on every installation. There is nobody to attribute it to, so it
bypasses the bundle and loads on its own with `eqldb-ingest --spells`.

The file has no documentation, so every field read from it was identified by
testing a guess against spells whose behaviour is already known: the class
array against Spirit of Wolf and Burst of Flame, the resist column against
seven elements, the icon column against the pictures. Fields that could not be
pinned down are not exported, and the spell pages print an undecoded target
type or effect as its number rather than inventing a name.
`crates/eqldb-core/src/spells.rs` records what was checked and how.

### Which of those spells this game has

The client ships the modern EverQuest spell file, and this server is Classic
plus its own additions at a level cap. Most of the file describes content
nobody here can reach, and nothing in the file says which part. Two settings
and two lists narrow it:

- **`EQLDB_LEVEL_CAP`** hides spells above the cap and says how many it is
  hiding. Spells above the cap and spells that name no level at all are
  counted apart: one is a measurement, the other is the absence of one.
- **`EQLDB_EXPANSIONS`** names the expansions this server runs, defaulting to
  the base game. There is no expansion chooser on the page: a chooser with one
  option only takes choices away.
- **`--wiki-spells`** tags every spell [eqlwiki](https://eqlwiki.com) lists as
  a player spell (`tools/import-wiki-spells.py` writes
  `assets/wiki-spells.json`; `eqldb-ingest` does the name matching). It
  deliberately files every listed spell under the base game even where the
  client says otherwise, since nothing reachable here belongs to a later
  expansion, so a spell page's expansion is not always the client's.
- **`--unobtainable`** hides the spells in `assets/unobtainable-spells.json`:
  entries the file holds that were cut or never attached to a trainer,
  merchant or drop. It is hand-maintained and short on purpose; a spell goes
  on it only with reason to believe it is unobtainable, not merely unattested.
  Each entry carries its reason, and the name beside the id is a checksum, so
  a renumbered spell makes the load refuse. Hidden spells leave the lists and
  the search and keep their pages, which say why.

### Spell upgrades, and what is not known about them

EverQuest Legends upgrades spells the way it upgrades gear and writes the rank
into the name: `Chords of Dissonance IV`. As with an item's `+4`, **the rank
is not in the game's data files**. A ranked spell appears in `spells_us.txt`
only under its base name, so the numbers eqldb holds are the base spell's.

What a rank adds is unknown, and the spell pages say so. Screenshots do not
settle it easily: where a character modifies a spell the client prints the
spell's value and then that character's in brackets (`Mana: 203 (135)`), and
the effect sentence already includes the character's modifiers. Item tooltips
have the same trap unless "Unmodified" is ticked, so readings carry an
`unmodified` field (`null` where it was not recorded).

A ranked name still resolves by stripping the numeral, but only after an exact
lookup has failed, so a real `Rk. II` name is never second-guessed.

### Linking spells to the items that carry them

Two routes, and they are different kinds of claim, so the pages keep them
apart.

**A scroll is inferred from its name.** An item called `Song: Cassindra's
Chorus of Clarity` is taken to teach the spell it is named after. Nothing in a
log or a tooltip states that; the name is the whole of the evidence.

**An effect is read off a tooltip.** `Combat Effect: Earthquake (Req Level
45)` on an item makes it a source of Earthquake, and Earthquake's page lists
it.

Names are matched exactly first, then by a punctuation-insensitive key only
where it resolves to a single spell (Frost Bolt and Frostbolt are different
spells). An effect that matches nothing is still shown, greyed, since it is
usually a transcription slip worth fixing.

### Spells the game gives you

`You have been granted the following spell: Gate.` EverQuest Legends hands
some spells over rather than selling them as scrolls, and the client's spell
file does not say which. A grant answers three questions at once: the spell is
real, it is reachable, and it costs nothing. The parser records grants; the
export aggregates them to `spell, level, observations`; the spell page says
so.

- **The log states the effect before the cause.** Three grants print, then
  `Welcome to level 4!`, so grants are held and a level-up in the same second
  claims them.
- **Not every grant has a level.** A change of invocation hands over every
  spell the new classes qualify for; those rows carry no level. The game is
  reported to stop granting after level 20, which is a player's account
  rather than a measurement, so `eqldb-ingest` counts grants that would
  contradict it.
- **An ambiguous name is left unmatched.** The client's file has two spells
  called `Gate`, and a grant line says only the name.

## Servers, and why a drop needs one

EverQuest's servers do not agree about what an item is. Some make everything
tradeable, some shuffle the loot tables, some remove NO DROP. So "this mob
drops that item" means nothing until a ruleset is named, and summing across
servers produces a loot table no server has.

Whether an item exists and what it casts are facts about the game; how often
it drops and whether it is tradeable are facts about a ruleset, and only those
are filtered. Rows store the server and queries pool by ruleset, so a server
filed under the wrong ruleset can be moved without re-collecting anything.

`assets/servers.json` maps a log's server token to a ruleset. A server nobody
has listed is treated as standard, and the export names the ones it fell back
on:

```
eqldb-export: 1 server(s) are not in the registry and were treated as
'standard': <server>. Add them to assets/servers.json if they play by
different rules.
```

The server picker appears only when more than one server is on file. The
choice rides in the URL as `?s=<server>`, so a link shows the same thing to
whoever opens it.

## Zone maps, and clicking a mob on one

A zone page draws the zone and puts a marker on everything somebody has walked
up to. Clicking one opens that creature's page.

The picture and the markers arrive by different routes. The map is geometry
from the client's own archives, identical on every installation, so it travels
as an asset in `assets/maps`. A marker is an observation (somebody stood next
to the thing and typed `/loc`), so markers travel in the bundle, keyed on who
collected them:

```sh
python3 tools/import-labels.py ../eqmaps/labels --game eql -o build/labels.json
./target/release/eqldb-export --labels build/labels.json ...
```

`tools/refresh.sh` does both when the config names a `label_store` and a
`site_maps`.

Markers are keyed on the zone's archive name (`freportw`), learned from
`/who`, which prints `ZONE: West Freeport (freportw)`; a zone nobody has run
`/who` in shows no map. Position is part of a marker's key, since one zone can
hold several `a shadowknight`. The link resolves through the parser's own
`canonical_npc`, which drops the article. A marker with no creature page is
drawn hollow; eqldb files a creature only once something has killed it.

## Other things the client will tell you

`/outputfile achievements` writes the whole achievement window, categories and
requirements included. `/outputfile inventory` gives item ids. Listing your
alternate advancement abilities writes `Ability #119: Mental Clarity` blocks
into the log with a cost and description per rank. That listing shows only
the ranks you can still buy, so a rank is identified by its description, not
its position. The completion letter on each achievement row is dropped, like a
character's level, so the dump describes the game rather than the player.

## Contributions over HTTP

Off unless `EQLDB_UPLOADS` names a directory, and absent rather than closed
when it is not: the upload paths answer 404 like any other path the site does
not serve.

Where it is on, a contributor with a token, named in `EQLDB_UPLOADERS`, can
send two things:

- **Screenshots**, `POST /api/shots` (or `/api/shots/zip`): bearer token, the
  picture as the raw body. A person reads each one in the review queue before
  anything from it reaches an item page. `/upload` is the same thing with a
  form around it.
- **Bundles**, `POST /api/bundle`: an export built on the contributor's own
  machine. The endpoint stores it and answers `202`; `deploy/worker.sh
  --bundles` ingests it, behind the review gate.

Raw logs are not accepted.

Tokens are issued with `eqldb-web --issue-token WHO` (add `--expires-in 7d`
for one that should lapse), or from **/admin/tokens** in the browser by an
admin. They are stored as a digest, so a stolen database yields nobody's
token, and the value is shown once on a page sent `no-store`.

`<uploads>/state.sqlite` holds the tokens and the record of what was sent. It
is the server's own and no deploy or rebuild touches it, so `--issue-token`,
`--tokens`, `--uploads`, `--shots` and the `--forget-*` commands all need
`--uploads-dir` or `EQLDB_UPLOADS`. Operating this on a server is covered in
[deploy/DEPLOY.md](deploy/DEPLOY.md).

## What the server owns, and what a rebuild replaces

The `game` schema is **derived**. A rebuild replaces it wholesale with a
freshly built copy, because it is a rebuild of facts that live in logs and
assets. A few tables that belong to the box they are on (how far each log has
been read, what each ingested bundle asserted, and the character profiles) are
carried from the live schema into the new one rather than copied in.

The `site` schema is **authored**: accounts, sessions, review verdicts,
editorial marks, and the recipes, raids and quests written in the builders.
The import role has no rights on it at all. After a rebuild,
`eqldb-web --promote-content` lays the authored content back over `game`.

## The item review queue

No log records an item's stats, so they come from tooltip screenshots. The
reader that turns a screenshot into a reading lives outside this repository;
what is here is the queue a person judges its output in, at
**`/admin/reviews`**, behind an editor account.

```
reader ──► POST /api/shots      the crop, deduplicated by content
       └─► POST /api/readings   the reading, citing the crop's digest
                                      │
                         /admin/reviews   an editor accepts, corrects or declines
                                      │
reader ◄── GET /api/readings/verdicts
```

The reader's mistakes are confusions between glyphs a pixel apart, and they
arrive confident, so it abstains often and what it abstains on comes here.
`GET /api/readings/known` tells it which windows the queue already has.

**Accepting publishes the reading.** Accept (and Correct, which is a new
reading accepted) records the verdict in `site.content` and lays the reading
into `game` at once, so the item page shows it immediately. Because the
verdict lives in `site`, it survives every rebuild: `--promote-content` lays
it again. The most recent accepted reading of an item is the live one.

**Declining needs a reason, and the reason is the deliverable.** Every
declined window, with its crop, what the pixels said, the score and any
correction, is collected at **`/admin/reviews/prompt`** as one block to hand
to whoever works on the reader. A rejection is about the reader, never the
row: nothing is retyped into the dataset, and the window is read again once
the reader can read it.

## How facts accumulate

A bundle is **complete, not incremental**: it states everything its
contributor knows at the moment it was written, because the history it is
drawn from is already cumulative over every log parsed on that machine.

Ingest therefore **replaces** a contributor's facts rather than adding to
them. Re-uploading is idempotent (merging would double your own kill counts,
since the second bundle contains the first), while two different people's
observations add up, because they are different kills.

A bundle that would remove more than a tenth of what its contributor holds in
a table is refused unless `--allow-shrink` is given; `--dry-run` shows what it
would remove, by key.

## The game, named once

Every table used to carry a `game` column. After the split it held one value
everywhere, and a filter that can only ever match can only ever be forgotten.
So the column is gone, and what it protected is checked at the boundary:

- **The bundle names its game once, at the top.** The two games share a
  client and a log format, so nothing inside a bundle can tell them apart.
  `Bundle::check_game` runs before ingest writes or deletes anything, and a
  bundle that does not say is refused. The catalogue files (spells, items,
  factions, achievements) name their game too, checked by `check_file_game`.
- **The exporter filters.** One machine can play both games, so a parser
  history can hold both. The export leaves out the other game's rows, recipes
  from the EQTraders crawl included, and says how many. The importers keep
  their `--game` because that stamp is what it filters on.
- **One tag survives inside a bundle.** `assets/servers.json` lists every
  server both games have, so the game there is a fact about the server.

The URLs are flat: `/item/Fine Steel Dagger`, with no game prefix.

## What the site refuses to say

The parser is careful about the difference between what a log proves and what
it suggests, and the site preserves that rather than rounding it into
confident numbers.

**A drop count is not a drop rate.** A loot line names the corpse, so a
sighting is solid. Kills are counted whether or not the corpse was looted, so
sightings over kills is a **floor**. Item pages print `≥17%` with both raw
numbers beside it and never a bare rate. More sightings than kills reads as
`≥100%`, which means the kill count is missing kills.

**Medians do not merge.** A creature's health is shown as the observed spread.
The median appears only when a single contributor supplied every sample.

**A turn-in's worth is per exchange, not per item.** Handing something over
moves faction by a fixed amount each time, and that is what a quest page
shows. The count of acknowledgements is a floor, because the client collapses
repeated messages, and the site never divides one by the other.

**An absent component list is not an empty one.** A recipe nobody has written
the inputs down for says so, and hashes differently from one recorded as
taking nothing.

**Merchants are not averaged.** The same reagent costs different amounts from
different vendors and at different factions.

## What is not collected

- **Log file paths.** A log is identified by a digest of its opening content,
  not its path. Character and server names travel, since those are public in
  play; the filesystem does not.
- **Chat.** Tells, guild and group chat are parsed locally for alerts and
  never enter a bundle.
- **Derived rates.** Counts and their denominators travel; the division is
  left to whoever can say what they mean by it.
- **Progression.** Character levels, AA purchases and class levels are one
  player's progress rather than facts about the world. The parser's `status`
  field on a quest is dropped for the same reason.

## Character profiles

`/character/{server}/{name}` shows what one character is wearing, laid out
like the client's Inventory window, with a tab per class loadout. It is the
only page that is *not* about the game, and it is built the opposite way round
from everything else:

```sh
python3 tools/import-profile.py <character>_<server>-Inventory.txt -o profile.json
./target/release/eqldb-ingest --profile profile.json
```

- **No bundle carries it.** It names no contributor and nothing exports it.
  The key is the character, the server and the moment.
- **It stays where it was loaded.** `characters` is a section like any other
  in `EQLDB_SECTIONS`, and a rebuild never carries the `character_*` tables
  from one box to another.
- **The loadout is looked up, not stated.** The dump does not say which
  classes were being run; the parser's history does, against a timestamp, and
  the page says which record it came from.

## Raid kills

`/raids/leaderboard` ranks class loadouts against the raid bosses at each
instance tier, and `/raid-kill/{server}/{name}/{at}` is one attempt. Like a
character profile it is not a fact about the game, and unlike one it is kept
in order to be published.

```sh
# the parser's /api/raid-kills, saved to a file
./target/release/eqldb-ingest --raid-kills kills.json
```

The load replaces the kills of each character and server the file declares it
covers, and touches no other.

- **A time is measured, not taken.** The parser's own duration can be a
  snapshot written while the fight was still running. The site uses the
  encounter starting to the boss dying, and keeps the parser's figure beside
  it as `parser_seconds`.
- **Nothing is ranked across a tier, and nothing is ranked on an absence.**
  The instance tier changes the fight and not the reward, so times are
  compared within a tier. A kill whose zone line never said solo or group is
  `mode = instance` and sets no record.
- **Bosses arrive under the bestiary's spelling.** The parser writes
  `Innoruuk`; `assets/raids.json` writes `Innoruuk, the Prince of Hate`.
  `BOSS_NAMES` reconciles them once, at ingest.

## API

Most pages have a JSON twin, serialising the same view structs.

Each answer carries an `ETag`, a hash of the bytes sent, and a conditional
request that matches gets `304` and no body. Freshness is five minutes for
anything that moves when somebody contributes, which is now nearly everything;
with a validator, revalidating costs almost nothing.

| Endpoint | Purpose |
|---|---|
| `GET /api/census` | What the site holds |
| `GET /api/item/{id}` | Drop sources with kill denominators, vendors, recipes |
| `GET /api/item?name=` | Items matching that name, with ids |
| `GET /api/items/wanted` | Items with no photographed tooltip or no icon, most looted first |
| `GET /api/npc/{id}` | Profile, health spread, drops, melee |
| `GET /api/npc?name=` | Creatures matching that name, with ids |
| `GET /api/zone/{name}` | Creatures, loot, merchants |
| `GET /api/quest/{name}` | One quest, behind the same release gate as its page |
| `GET /api/spell/{id}` | The spell, and where the game grants it |
| `GET /api/spell?name=` | Spells matching that name, with ids |
| `GET /api/skill/{name}` | What is filed under a skill, and its ability |
| `GET /api/ability/{name}` | An invocation, stance or command, as the client describes it |
| `GET /api/ability?name=` | Everything whose name contains that |
| `GET /api/recipes` | Every released recipe, and every released product only seen made (`source: observed`) |
| `GET /api/card/{kind}/{key}` | The hover card as HTML, for the site's own `hover.js` |

`/api/spell/{id}` is shaped for a consumer that draws its own tooltip, as
hammackj.com does: coded values arrive as `{code, name}` and the icon as
fields rather than CSS. `/embed/spell/{id}` is the finished card for an
iframe.

A spell's `granted` is a list, one entry per level the game has been seen to
hand it over at, with `level: null` where no level was gained. Empty means
nobody has been observed being granted it, which is not the same as the game
not granting it.

Items and creatures are addressed by **eqldb's own id**, a hash of the
canonical name. The client writes an item's game id only into a few dumps, so
not every item has one, and creatures have none. A name hash is stable across
rebuilds, the same on every machine, and shared by every grade of an item. An
item renamed by a patch gets a new id, and the old one resolves to nothing
rather than to the wrong item.

A name is not a key, so `?name=` is how a caller with one finds the id. It
answers `{name, count, matches}`, and the matches are names containing it,
not only the exact one.

## Item grades

EverQuest Legends grades gear from base up to +10, and a *Fine Steel Dagger
+2* is the same item as a *Fine Steel Dagger* with better numbers. Items are
keyed on the base name with the grade kept on each row, so every spelling
reaches one page, and that page shows which creature dropped which grade.

A grade is the item's experience: +N is floor(log2(exp)), and merging copies
adds experience. With G = log2(exp), every result truncated toward zero:

- A stat (attribute, resist, HP, mana, endurance, AC, heroic) gains
  max(G, 0.1 x G x value). A penalty shrinks by the same amount and stops at 0.
- Regeneration and haste gain G where present. SV Void gains G on an item
  with at least two positive stats.
- Weapon damage gains 0.1 x G x damage; weight falls by 9% of itself per grade.
- Attack, heal amount, spell damage, clairvoyance, delay and backstab do not
  move.
- +11, Exaltation, adds a fifth of the base on top: to resists, HP, mana,
  endurance and AC, and to each heroic from its attribute. Haste gains 5 more,
  SV Void 2, and damage a fifth of the base, rounded.

The item page's grade slider projects a reading by these rules, and an item
seen only at grades has its base worked back from them.

## Status

Archived. It worked end to end on real data (export, ingest, browse) with
items, creatures, zones, recipes, quests, spells, AA, achievements, factions
and patches until the site was retired, and the code is left as it was then.

**The spell database and icons** are read out of the game's own files rather
than out of any log. Permission covers a site that carries no advertising and
sells nothing, and the About page says where the data and the art come from.

**Upgrading a live site** needs no re-collection and no downtime beyond the
restart. A schema change is a step in `eqldb_core::pg::MIGRATIONS` and an edit
to `schema.pg.sql`; `eqldb-ingest --pg-migrate` applies pending steps and
checks the schema matches before the new binaries go in.

**Deploying** is `deploy/`: a static musl binary, a systemd unit and a Caddy
snippet, driven by `deploy/deploy.sh`, with the data published separately by
`deploy/rebuild.sh`. See [deploy/DEPLOY.md](deploy/DEPLOY.md).

## How it was built

Built with [Claude Code](https://claude.com/claude-code), Anthropic's AI coding
assistant, working under the author's direction.

## License

MIT; see [LICENSE](LICENSE). EverQuest and EverQuest Legends, and the game data
and artwork read from their client, belong to Daybreak Game Company.
