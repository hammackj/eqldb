# Deploying eqldb

The site is one Rust binary, `eqldb-web`, reading a PostgreSQL database on the
same server. There is no Node, no Python and no template directory on the
server. The code and the data travel separately:

| script | what it does |
|---|---|
| `deploy/deploy.sh` | builds the binaries, copies them up, brings the schema up to them, restarts the service. Code only. |
| `deploy/worker.sh` | ingests data on the server, adding to what is there. |
| `deploy/rebuild.sh` | replaces the server's whole `game` schema with a build box's. Rare and destructive. |

Everything here runs from your workstation over ssh. The server never holds
the repository or a Rust toolchain.

## What you need

| | |
|---|---|
| Server | Linux with systemd, 1 vCPU and 1 GB is enough. `postgres-setup.sh` uses `apt-get`, so Debian or Ubuntu is the easy path. |
| Disk | A few hundred MB: the database, the icon sheets, the binaries. |
| Front | Caddy, reverse-proxying to `127.0.0.1:$DEPLOY_PORT`. Ports 80 and 443 inbound; the binary binds localhost only. |
| Workstation | Rust (stable), `rustup`, `rsync`, `ssh`, `python3`. For the default static build, musl. |
| Build box | Optional. Another deployment that `rebuild.sh` copies from. See [The build box](#the-build-box). |

## Settings: `deploy/deploy.env`

```sh
cp deploy/deploy.env.example deploy/deploy.env
chmod 600 deploy/deploy.env
```

The file is gitignored and holds database passwords, so every script refuses
to read it unless it is owner-only (`600`). `deploy/lib.sh` also refuses to run
without:

| key | what it is |
|---|---|
| `DEPLOY_HOST` | the ssh target, `[user@]host`. The service runs as this account. |
| `DEPLOY_DB` | the site's `postgresql://` URL, from `postgres-setup.sh`. Nothing else is accepted. |
| `DEPLOY_BASE_URL` | the absolute URL the site answers on, e.g. `https://eqldb.example.com`. Link previews need it, and the Caddy block and fail2ban jails are filled in from its host name. There is no default because every default is wrong somewhere. |

The rest have defaults or are optional:

| key | default | what it does |
|---|---|---|
| `DEPLOY_DIR` | `/srv/eqldb` | where the site lives on the server |
| `DEPLOY_PORT` | `8778` | the localhost port the binary binds. The example file uses `8780`; any free port works. |
| `DEPLOY_PG_SCHEMA` | `game` | the schema the site reads |
| `DEPLOY_INGEST_DB` | unset | the importer's URL. Needed for schema steps, `worker.sh` and `rebuild.sh`. |
| `DEPLOY_BACKUP_DB` | unset | the backup role's URL, for `pg-backup.sh` |
| `DEPLOY_STATIC` | `1` | link against musl (see below) |
| `EQLDB_SECTIONS` | empty | which sections are public. See [What is released](#what-is-released). |
| `DEPLOY_ACCOUNTS` | `0` | sign-in, editors and admins. See [Accounts](#accounts). |
| `DEPLOY_UPLOADS` | `0` | accept uploads. See [Accepting uploads](#accepting-uploads). |
| `EQLDB_UPLOADERS` | empty | whose upload tokens may send |
| `DEPLOY_IGNOREIP` | empty | addresses fail2ban never bans, space separated |
| `DEPLOY_EMBED_ORIGINS` | empty | sites allowed to frame `/embed/*`, space separated |
| `EQLDB_MAX_DB_CONNS`, `EQLDB_MAX_SITE_CONNS` | 24, 8 | connection caps; past them the site answers 503 |
| `BACKUP_HOST`, `BACKUP_REMOTE_DIR` | unset | a second machine for backups |

Every script takes `--env FILE` to aim at another box (a test server, the build
box). `deploy.sh` without it always uses `deploy/deploy.env`; exporting
`DEPLOY_HOST` in your shell does nothing, because the file is sourced over it.

## Why the build is static

The binaries are built on your workstation. If its glibc is newer than the
server's, a dynamically linked binary fails at exec with a version error before
any of its code runs. `DEPLOY_STATIC=1` (the default) links against musl and
avoids the question:

```sh
sudo pacman -S musl          # Arch
sudo apt install musl-tools  # Debian / Ubuntu
rustup target add x86_64-unknown-linux-musl
```

If the server runs the same distro as your workstation, set
`DEPLOY_STATIC=0` and skip musl.

The parser (`norrlog-core`) is a git dependency pinned in `Cargo.lock`, and
the build is `--locked`. The deploy refuses to build while `.cargo/config.toml`
holds a `[patch]` override, because that would ship a local working tree
instead of the pinned commit. Move it aside to deploy.

All five binaries come from one `cargo` invocation. Cargo unifies features
across a build, so one package built alone is a different binary at the same
path; build all five together if you compare against the server.

## First deploy

### 1. Prepare the server (root, once)

Pick the account the service runs as (here `deploy`); it needs no sudo
afterwards.

```sh
sudo mkdir -p /srv/eqldb && sudo chown deploy:deploy /srv/eqldb
sudo loginctl enable-linger deploy    # or the service dies with the ssh session
```

`deploy.sh` tries `enable-linger` itself and ignores a failure, so a missing
linger does not fail the deploy. It fails later, the next time nobody is logged
in.

Install Caddy from its own instructions. The site block comes in step 9.

### 2. Set up PostgreSQL (root, once)

`deploy.sh` copies `postgres-setup.sh` to `$DEPLOY_DIR` on every run. Before
the first deploy, copy it by hand:

```sh
scp deploy/postgres-setup.sh deploy@eqldb.example.com:
ssh -t deploy@eqldb.example.com 'sudo ./postgres-setup.sh'
```

It installs PostgreSQL if it is missing, creates the `eqldb` database, the
`game` and `site` schemas and three roles, and prints three lines for
`deploy.env`:

| role | URL key | may do |
|---|---|---|
| `eqldb_web` | `DEPLOY_DB` | read `game`, write a short list of named overlay tables in it, own `site` (accounts, sessions, the review queue, authored content) |
| `eqldb_ingest` | `DEPLOY_INGEST_DB` | own `game` and create beside it. No rights on `site`, so an import cannot touch what people wrote. |
| `eqldb_backup` | `DEPLOY_BACKUP_DB` | read `game` and `site`, write nothing |

The passwords are printed once, for roles that run creates. Running it again
re-applies grants and leaves existing passwords alone; `--rotate` changes all
three and takes the site down until you put the new ones in `deploy.env` and
deploy. Run the copy that the latest deploy shipped, since an older copy may be
missing grants.

Three things it arranges that are expensive to get wrong later:

- **The database is `C.UTF-8`.** The site was written against code-point
  order. Under a locale collation every list ordered by name comes out
  differently, and a collation cannot be changed in place. The script refuses
  if a database of that name exists with the wrong one.
- **The importer owns `game`.** Publishing renames `game_next` to `game`, and
  PostgreSQL only lets a schema's owner rename it.
- **`pg_trgm` lives in `public`.** The schema names `public.gin_trgm_ops`.

Nothing is opened to the network. The site, the ingest and the backup all
connect over localhost.

### 3. Have the icon sheets

`deploy.sh` sends `assets/items/` and `assets/spells/`, which are not in the
repository. Extract them from a game install first, or the deploy stops at the
copy:

```sh
tools/extract-item-icons.py  "/path/to/EverQuest Legends" -o assets/items
tools/extract-spell-icons.py "/path/to/EverQuest Legends" -o assets/spells
```

`tools/refresh.sh` runs the spell one for you when its config names a
`game_dir`.

### 4. Fill in `deploy.env`

Set `DEPLOY_HOST`, `DEPLOY_BASE_URL`, `DEPLOY_DB` and `DEPLOY_PG_SCHEMA` from
step 2, and `EQLDB_SECTIONS`. Keep the `DEPLOY_INGEST_DB` and
`DEPLOY_BACKUP_DB` lines, but leave `DEPLOY_INGEST_DB` commented out for now
(next step says why).

### 5. Deploy the code

```sh
deploy/deploy.sh --dry-run
deploy/deploy.sh
```

With `DEPLOY_INGEST_DB` set, `deploy.sh` runs the schema steps before
installing anything (see [Schema changes](#schema-changes)). On a new server
`game` is still empty, so there is nothing to migrate and the step would
refuse, leaving the new binaries uninstalled. Without `DEPLOY_INGEST_DB` the
deploy skips that step and says so.

### 6. Build the empty schema (once)

On the server, as the importer:

```sh
cd /srv/eqldb
read -rs EQLDB_DATABASE && export EQLDB_DATABASE    # paste DEPLOY_INGEST_DB's URL
bin/eqldb-ingest --pg-build game_next --grant-read eqldb_web
bin/eqldb-ingest --pg-promote game_next
unset EQLDB_DATABASE
```

`--pg-build` creates the full schema and records every schema step as applied.
`--pg-promote` swaps it in; the old empty `game` becomes `game_old`.

The URL is read from the terminal rather than typed as an argument because
`/proc/<pid>/cmdline` is world-readable. See [Credentials](#credentials).

### 7. Turn on the importer and deploy again

Uncomment `DEPLOY_INGEST_DB` (and set `DEPLOY_BACKUP_DB`), then
`deploy/deploy.sh`. From now on every deploy checks the schema.

### 8. Load data

See [Getting data in](#getting-data-in). Either ingest a refresh's output
directly:

```sh
deploy/worker.sh --client build --bundle eqldb-bundle.json
```

or, if you keep a build box, copy its database over:

```sh
deploy/rebuild.sh
```

Restart afterwards if you used `worker.sh`, so the site relearns item
addresses (`ssh deploy@eqldb.example.com systemctl --user restart eqldb`).
`rebuild.sh` restarts for you.

### 9. Install the Caddy block

The deploy fills `deploy/Caddyfile.snippet` from `DEPLOY_BASE_URL`,
`DEPLOY_PORT` and `DEPLOY_EMBED_ORIGINS` and leaves the result at
`$DEPLOY_DIR/Caddyfile.snippet`. The install commands are at its top:

```sh
sudo install -m 644 /srv/eqldb/Caddyfile.snippet /etc/caddy/sites/eqldb.example.com.caddy
sudo caddy validate --config /etc/caddy/Caddyfile
sudo systemctl reload caddy
```

`/etc/caddy/Caddyfile` needs an `import sites/*.caddy`, or paste the block in.
Caddy gets the certificate on the first request once the name resolves to the
server. The block also writes the access log fail2ban reads.

## Routine updates

```sh
deploy/deploy.sh                                     # code, and the schema brought up to it
deploy/worker.sh --client build --bundle FILE        # data, added to what is there
```

`deploy.sh` waits up to 30 seconds for the service to answer on localhost and
prints the last 30 log lines if it does not. A deploy that reports success has
been checked. At the end it says whether the fail2ban files installed on the
server match the ones it just shipped.

### Schema changes

A change to `schema.pg.sql` is also a step in `eqldb_core::pg::MIGRATIONS`:
the same statement, appended with a dated name, and never edited once it has
run anywhere.

`deploy.sh` runs `eqldb-ingest --pg-migrate` with the binary it has just
uploaded, as the importer, before installing anything. Tables go first: new
code reading a column that is not there yet answers 500. After the steps it
builds a throwaway schema from `schema.pg.sql` beside the live one and compares
tables, column types, nullability, defaults, indexes and `eqldb_web`'s grants.
Any difference rolls the steps back and stops the deploy, with the old binary
still serving.

To check a box without deploying:

```sh
deploy/worker.sh --migrate --dry-run   # what is pending, and any drift
deploy/worker.sh --migrate             # apply it (deploy first: the steps are in the binary)
```

## Getting data in

### The build

`tools/refresh.sh eqldb.json` reads your logs and the game client on your
workstation, exports a bundle, and ingests it with the client's tables into the
box its config's `build_env` names (default `deploy/deploy.dev.env`), through
`deploy/worker.sh --client DIR --bundle FILE`. See the README and
`eqldb.example.json` for the config.

### `worker.sh`: adding to a live box

`deploy/worker.sh` copies files to the server and runs `eqldb-ingest` there,
beside the database. The ingest is one round trip per row, so running it over a
network from your workstation is much slower.

| | |
|---|---|
| `--client [DIR]` | the client's own tables: the spell database, faction and achievement catalogues, `assets/patches.json`. `DIR` defaults to the config's `work_dir` (`build`). |
| `--bundle FILE` | one bundle you exported. Beside `--client` it goes first. |
| `--bundle FILE --rehearse` | run that ingest and roll it back, listing every table's losses |
| `--patches` | only `assets/patches.json` |
| `--aa` | only the AA catalogue (`assets/aa.json`) |
| `--bundles` | bundles posted to `/api/bundle` that an editor accepted |
| `--migrate [--dry-run]` | schema steps, as above |
| `--list` | what the server's uploads directory holds |
| `--dry-run` | for `--client`, `--bundles` and `--migrate` |
| `--env FILE` | which box (default `deploy/deploy.env`) |

`--client` refuses to send a spell file without `assets/wiki-spells.json` and
`assets/unobtainable-spells.json` beside it. `--spells` replaces the spell
table and those two put the expansion tags and the unobtainable flag back.
Shipping the first alone fails silently. The three go to one
`eqldb-ingest --spells` command and commit in one transaction. The other
catalogues (factions, achievements, patches, AAs) are separate tables and
still load one command each.

**An ingest's most important effect is what it deletes.** A bundle that names
a source and carries no rows for it is stating that the source is empty, and
the ingest clears that contributor's rows for it. A hand-made bundle with a
plausible `sources` list and no data is a deletion. Rehearse anything unusual
with `--rehearse` (for `--bundle`) or `--dry-run` (for `--bundles`): both run
the real ingest inside a transaction, print what was replaced and kept, and
roll back. The ingest also refuses to remove more than a tenth of what a
contributor holds in a table without `--allow-shrink`.

### The build box

A build box is a second eqldb deployment, with its own env file (by default
`deploy/deploy.dev.env`), set up like any other: steps 1 to 7 above, run with
`--env deploy/deploy.dev.env`. `refresh.sh` fills it, you check the result on
its own site, and `rebuild.sh` copies it over production.

It can be a VM or a second machine. It can be the same machine only if the two
deployments share neither a database nor a service account, since the unit is
`eqldb.service` in the deploying user's systemd. You do not need one at all if
you ingest straight into production with `worker.sh`.

### `rebuild.sh`: replacing a box's database

```sh
deploy/rebuild.sh --dry-run        # export from the build box, say what would travel
deploy/rebuild.sh --no-promote     # build, load and verify game_next beside the live schema; stop
deploy/rebuild.sh                  # and put it in front of the site
```

`--from FILE` names the build box (default `deploy/deploy.dev.env`), `--env
FILE` the box being rebuilt (default `deploy/deploy.env`). Both env files need
`DEPLOY_INGEST_DB`.

**This is not a routine command.** It replaces `game` with the build box's, so
anything ingested on the target and not also on the build box is deleted. Use
it for a schema change nobody wrote a step for, a disaster, or a first fill.
Before running it, make sure what production ingested on its own has been
ingested on the build box too.

**What goes into `game_next` is the whole database.** `--pg-build` makes an
empty schema. Loading one bundle into it and promoting it does not publish an
update: it replaces the site with that one contributor's slice, with no spells
and no client tables, and every step reports success. `rebuild.sh` copies the
whole build database instead.

It is `deploy/pg-copy.sh` from the build box to the target: the target's own
`eqldb-ingest --pg-build game_next`, then every table as text `COPY` from the
build box, through your workstation. Text `COPY` rather than `pg_dump` so the
two servers may run different PostgreSQL major versions. In order:

| step | what it stops |
|---|---|
| the target's installed `eqldb-ingest` is this build, with no `.new` pending | a schema built by the previous deploy's binary. Deploy first. |
| export in one `REPEATABLE READ` transaction | a copy of two moments |
| shape: every table and column the copy carries exists in `game_next` | two boxes on different builds |
| load, carrying the target's own tables from its live schema | losing log progress, the bundle ledger and character profiles, which never travel |
| read every table back and compare digests | a load that dropped or mangled a row |
| lay the target's `site` overlay into `game_next` (`--promote-content`) | authored content counted as a shrink |
| compare against the live schema, table by table | a refresh that lost a source |
| promote only on a real pass | a comparison over zero tables also exits 0 |
| recount the live schema against what `game_next` held | a rename that put the wrong schema in front |
| `--promote-content` again, and restart | content stated during the copy; stale startup state |

**A copy smaller than the live schema is refused.** This is the only check on
*what* is published rather than on whether the copy was faithful. The case to
fear is a plausible small copy, not an empty one. Some shrinks are right (a
deduplication, an item split); `--allow-shrink` promotes anyway. A first fill,
where the target holds no tables, passes. It compares row counts, so it cannot
protect server-side ingests: a table can come back the same size with
different rows.

**Restart after any promote.** A rename is picked up by queries without a
restart, but `eqldb-web` computes some things once at startup: the item
address index, the released set, the level cap, the live expansions. Without a
restart, new items render with percent-encoded links and their addresses
answer 404. `rebuild.sh` restarts; `deploy.sh` always restarts.

**Rolling back.** The previous schema is kept as `game_old`. Promoting it
swaps the two back, and promoting again rolls forward:

```sh
# on the server, with the importer's URL in EQLDB_DATABASE (see step 6)
bin/eqldb-ingest --schema game --pg-promote game_old
systemctl --user restart eqldb
```

## What is released

`EQLDB_SECTIONS` names the public sections, comma separated:

```sh
EQLDB_SECTIONS="items,zones,quests,spells,aa,achievements,factions,expansions,skills,patches,servers"
```

The names are `aa`, `achievements`, `characters`, `expansions`, `factions`,
`items`, `leaderboard`, `npcs`, `patches`, `quests`, `raids`, `servers`,
`skills`, `spells`, `tradeskills` and `zones`. A held-back section has no nav entry, no list page and no detail
pages: its URLs answer with a page saying it is not released.

The unit always sets the variable, so on a deployed site **empty releases
nothing**, and a misspelled name releases nothing in its place: `spels` leaves
the spells section shut. Only a local run with the variable unset shows everything. Name
each section deliberately, so a section added later ships when somebody decides
it is ready, not the day its code lands. Read the startup line after a deploy:

```
[eqldb-web] released: factions, quests, spells
```

### Quests one at a time

Inside an open `quests` section, each quest is hidden until it is published:
on its own page, in the list, on its zone's page and in the counts. An editor
publishes or holds back a quest from its page. The mark is kept in `site`, and
`--promote-content` lays it onto `game` after every rebuild, so re-sending the
quest's bundle does not undo it.

`EQLDB_SHOW_UNPUBLISHED=1` shows everything, for a local dev server
(`tools/serve.sh` sets it). The deployed unit never sets it.

## Accounts

Sign-in, editors and admins live in the `site` schema. Set `DEPLOY_ACCOUNTS=1`
in `deploy.env` and deploy; the unit turns it into `EQLDB_ACCOUNTS=1`. With it
on, `deploy.sh` first checks that `eqldb_web` can use and create in `site` and
stops if not, and the service refuses to start rather than serve a site whose
`/login` 404s. Without it, `/login` and the editor and admin pages
answer 404.

There is no signup. Make the first account on the server; it has to be an
admin, because nothing else can create the second:

```sh
cd /srv/eqldb && set -a && . ./eqldb.db.env && set +a
bin/eqldb-web --add-account yourname --role admin    # asks for the password twice
```

The roles are `contributor`, `editor` and `admin`. The same binary also has
`--accounts`, `--set-password NAME`, `--set-role NAME --role ROLE`,
`--disable-account NAME` and `--enable-account NAME`. A password is never taken
as an argument.

Editors get the review queue, the bundle queue, the builders and the publish
buttons. Only admins get `/admin/tokens`.

## Accepting uploads

Off unless `deploy.env` says:

```sh
DEPLOY_UPLOADS=1
EQLDB_UPLOADERS=yourname,alice      # token names that may send, matched exactly
```

Without `DEPLOY_UPLOADS=1` the upload paths answer 404 like any path the site
does not serve. With it but an empty `EQLDB_UPLOADERS`, every token is refused
with 403. The site accepts two kinds of upload: screenshots at
`POST /api/shots` and bundles at `POST /api/bundle`. Raw logs are not accepted.

The deploy creates `$DEPLOY_DIR/uploads`, points the service at it and adds it
to the unit's `ReadWritePaths=`. Files land one directory per contributor.
The records of who sent what are in `uploads/state.sqlite`, beside the files
and outside the database, so no rebuild touches them. Nothing in the
deploy rsyncs into `uploads/`, and nothing else under `$DEPLOY_DIR` is
irreplaceable: back this one up.

### Tokens

A token is a bearer key with a contributor name. Only its digest is kept; the
key prints once.

An admin issues, lists and revokes them at **/admin/tokens** (accounts must be
on). On a box without accounts, or for the very first one, use the server:

```sh
cd /srv/eqldb
EQLDB_UPLOADS=/srv/eqldb/uploads bin/eqldb-web --issue-token alice --expires-in 7d
EQLDB_UPLOADS=/srv/eqldb/uploads bin/eqldb-web --tokens
EQLDB_UPLOADS=/srv/eqldb/uploads bin/eqldb-web --revoke-token alice
```

Give any token that might end up somewhere public an `--expires-in` (`30m`,
`12h`, `7d`, `4w`); without it the token never expires. Issuing a second token
for the same name replaces the first. The name must also be in
`EQLDB_UPLOADERS`.

### Screenshots

`/upload` is a browser form for `POST /api/shots`: paste the key, pick the
pictures. It exists only where uploads are on. It is the one page on the site
that needs JavaScript, because the endpoint takes a bearer token and a raw
body.

`POST /api/shots` takes one picture per request: bearer token, raw body,
filename in `X-Shot-Name`. The format is read from the opening bytes, never
from the name. Pictures are stored as `<uploads>/<who>/shots/<sha256>.<ext>`.
The original filename is kept, because a transcribed reading cites its evidence
by it, and re-sending the same picture under another name keeps the first.

`X-Contributor` (a field on the page) is a free-text label for who sent it,
useful when one key is shared. It is never an identity: the token decides
whose upload it is.

| sent | answer |
|---|---|
| uploads off | 404 |
| no token, or one the site does not know or that expired | 401 |
| a token whose name is not in `EQLDB_UPLOADERS` | 403 |
| an empty body | 400 |
| not a JPEG, PNG, GIF, BMP or WebP | 415 |
| over 32 MB | 413 |
| more than 400 in an hour | 429 |
| the contributor's directory is over its quota | 507 |

### Bundles

A contributor who runs the parser has a bundle: their complete statement in
one JSON document. They post it:

```sh
curl -K ~/.eqldb-token https://eqldb.example.com/api/bundle \
     -X POST --data-binary @bundle.json.gz
```

```json
{"status":"stored","bundle_id":"da3da8a4d3c52e47","contributor":"alice",
 "ingested":false, ...}
```

**202 means stored, not applied.** The endpoint runs inside `eqldb-web` as
`eqldb_web`, which cannot write `game`; only the importer can, and a form on a
public page must not reach that credential. Applying a bundle takes two more
steps:

1. An editor accepts or rejects it at **/admin/bundles**.
2. Someone runs the worker with the importer's credential:

   ```sh
   deploy/worker.sh --bundles --dry-run   # ingest each accepted bundle and roll back; print the effect
   deploy/worker.sh --bundles             # apply
   ```

Every bundle goes through review, the operator's own included; a bundle with
no decision is left waiting. There is no timer: nothing ingests on its own.
Each ingest is recorded in `site.ingest_log` with `arrived_by = api` (posted)
or `worker` (built from logs).

| sent | answer |
|---|---|
| no or unknown token | 401 |
| a body that does not parse as a bundle | 415, with the parser's line and column |
| another game's bundle | 422 |
| **a bundle naming a contributor other than the token's** | **403** |
| over 64 MB expanded | 413 |
| more than six in an hour | 429 |

The 403 is the one that matters. An ingest replaces a contributor's rows, so a
bundle allowed to name somebody else could erase their facts. The id is the
digest of the expanded bytes, so gzipped and raw are the same bundle, and
re-sending one already ingested does not queue it again.

To take a stored bundle back out (the row and the file, not facts already
ingested; only another bundle from that contributor replaces those):

```sh
bin/eqldb-web --uploads-dir uploads --forget-bundle alice:da3da8a4d3c52e47
```

`--uploads` lists what each contributor sent, `--shots` lists every picture,
and `--forget-shot WHO:KEY` removes one.

### The item review queue

Workstation tooling can post item readings taken from screenshots. These need
`DEPLOY_ACCOUNTS=1`; without it the endpoints and pages answer 404.

```
POST /api/readings              one window read off a screenshot
POST /api/readings/icon         which sprite that window drew
GET  /api/readings/known        which crops this site already holds
GET  /api/readings/verdicts     what has been accepted or declined

/admin/reviews                  the queue, editor-only
/admin/reviews/prompt           a fix-list for what was declined
```

A reading cites its crop by the digest `POST /api/shots` returned. Accepting
one records a verdict; it does not change the item page. The workstation pulls
verdicts back and the next build carries them, so a rebuild never disagrees
with a second source for the same numbers.

| sent | answer |
|---|---|
| no or unknown token | 401 |
| a body that does not parse as a reading | 415 |
| no crop name, a crop name that is a path, or no item | 422 |
| **a crop the site already holds** | **409**, with its id and state |
| over 256 KB | 413 |
| more than 600 in an hour | 429 |

`?again=1` replaces a reading nobody has decided yet. Once decided, the window
is finished and the parameter is ignored.

### Bringing uploads home

```sh
deploy/fetch-uploads.sh                # copy down, then free the server
deploy/fetch-uploads.sh --keep-remote  # leave the server's copies
deploy/fetch-uploads.sh --dry-run
```

This copies screenshots, bundles and a snapshot of `state.sqlite` into
`./uploads` (or `$EQLDB_UPLOADS`). Each file is checked by hash before the
server's copy is removed; a mismatch is left in place and fetched again next
time. A bundle is freed from the server only after it has been ingested there.
The records stay on the server. `deploy/backup.sh` then backs up the local
copy.

## fail2ban

Two jails read Caddy's access log for the site:

- `eqldb-flood` counts every request and bans an address that sends more than
  600 a minute. The site and its database share a small server.
- `eqldb-auth` counts 401 and 403 answers on the upload and reading endpoints
  and `/login`, 20 in five minutes. The app's own rate limit is per
  contributor, which exists only after a token is recognised, so an address
  offering unknown tokens is never counted by it.

The deploy ships the files to `$DEPLOY_DIR/fail2ban/` with the log path and
`DEPLOY_IGNOREIP` filled in. Put the address you deploy from and run the link
checker from in `DEPLOY_IGNOREIP`, or its crawl gets you banned. Installing
needs root:

```sh
sudo /srv/eqldb/fail2ban/install.sh
```

It backs up what it replaces, checks both filters against the real log, and
reloads only if that passes. The flood filter must match something (it matches
every request); the auth filter may match nothing on a site nobody has
attacked. Re-run it after a deploy that reports the installed copies are stale.

## Backups

Two scripts, both run from your workstation, each with a systemd user timer.

| | `deploy/pg-backup.sh` | `deploy/backup.sh` |
|---|---|---|
| protects | what only the server has | what only your workstation has |
| covers | the `game` and `site` schemas | `./uploads` and its `state.sqlite`, after `fetch-uploads.sh` |
| needs | `DEPLOY_BACKUP_DB` in `deploy.env`; the server reachable | this machine and `sqlite3` |
| lands in | `PG_BACKUP_DIR` (`~/eqldb-pg-backups`) | `BACKUP_DIR` (`~/eqldb-backups`) |
| keeps | `PG_BACKUP_KEEP` (14) | `BACKUP_KEEP` (14) |
| timer | `eqldb-pg-backup.timer` | `eqldb-backup.timer` |

They are separate so a network outage does not turn the local backup red, and
their directories are separate because `backup.sh` treats every directory in
its tree as one of its own backups.

`site` is the half that matters most: accounts, the review queue, editorial
marks and authored content exist nowhere else. Most of `game` can be rebuilt,
but not what the server ingested on its own, nor the bundle ledger.

```sh
deploy/pg-backup.sh              # take one, verify it, rotate
deploy/pg-backup.sh --check      # verify the newest without taking one
deploy/pg-backup.sh --dry-run    # everything up to the dump
deploy/pg-backup.sh --restore D  # load D onto a test box and compare
```

The backup uses its own role because `pg_dump` of a schema the role cannot
read does not always fail:

| situation | what `pg_dump` does |
|---|---|
| schema has a table, no `USAGE` | exits 1, `permission denied for schema` |
| `USAGE` but no `SELECT` | exits 1, `permission denied for table` |
| **empty schema, no `USAGE`** | **exits 0, a small valid dump with no tables** |

So `pg-backup.sh` asks `has_schema_privilege` for each schema before it dumps.
After the dump it checks, on the server, that the archive parses and that every
schema holds at least as many tables as the live catalogue listed a moment
earlier, and refuses a comparison over no schemas. On your workstation it checks
the file that arrived against the manifest's size and sha256. `MANIFEST.txt`
records the server version, the digest and an exact row count per table.

### The timers

Install on your workstation, where the dumps land:

```sh
install -m 0644 deploy/eqldb-pg-backup.{service,timer} ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now eqldb-pg-backup.timer
systemctl --user list-timers 'eqldb-*'
```

The service files assume the checkout is at `~/Projects/eqldb`; edit
`WorkingDirectory=` and `ExecStart=` if yours is elsewhere. Do the same for
`eqldb-backup.{service,timer}` if you accept uploads. Both are daily with
`Persistent=true`, so a machine that was off catches up.

### A second copy

Set `BACKUP_HOST` (an ssh target) and `BACKUP_REMOTE_DIR` in `deploy.env`.
`pg-backup.sh` mirrors into `$BACKUP_REMOTE_DIR/postgres/` and `backup.sh` into
`$BACKUP_REMOTE_DIR/sqlite/`. Both mirror with `--delete`, which is why each has
its own subdirectory. The copy is read back: `pg-backup.sh` compares the far
end's sha256 with the manifest. Without `BACKUP_HOST`, both say on every run
that there is only one copy.

### Restoring

`deploy/pg-backup.sh --restore DIR` verifies the dump, loads it into a scratch
database on a test box, compares every table's row count against the manifest
in both directions (`MISSING` and `EXTRA`), and drops the scratch database,
even when the restore fails half way. It needs `deploy/deploy.pgtest.env`
(gitignored) with `RESTORE_HOST=user@testbox`, and `sudo -u postgres` on that
box: the scratch database is created as `postgres`, and `pg_trgm` has to be
created before the restore because a schema dump carries no extensions. It
refuses a `RESTORE_HOST` that is the production host.

`deploy/backup.sh --restore DIR` puts an uploads backup into
`./restored-<name>/` and verifies it. It touches nothing live.

## Credentials

**A database URL never goes on a command line.** `/proc/<pid>/cmdline` is
world-readable (0444) to every account on the server for the life of the
process; `/proc/<pid>/environ` is 0400. So:

- every binary refuses `--db` and reads `EQLDB_DATABASE` from the environment;
- the site's URL reaches it through `EnvironmentFile=$DEPLOY_DIR/eqldb.db.env`,
  written 0600, never `ExecStart=` (argv) or `Environment=` (shown by
  `systemctl show`);
- scripts that run `psql` pass `PGHOST`, `PGUSER`, `PGPASSWORD` and
  `PGDATABASE` in the environment;
- the importer's URL is not kept on the server. `deploy.sh`, `worker.sh` and
  `rebuild.sh` send it as a 0600 file for one run and a trap removes it, so the
  server can read its database at rest and write it only while somebody is
  running one of them.

## Checking on it

```sh
ssh deploy@eqldb.example.com systemctl --user status eqldb
ssh deploy@eqldb.example.com journalctl --user -u eqldb -f
```

A failing request answers with a short page and logs the full reason, which
can include SQL and schema details. `EQLDB_ERROR_DETAIL=1` puts the reason on
the page for a local run; the deployed unit never sets it.

## Tests

```sh
tools/test.sh
```

The suite runs on PostgreSQL. Each test creates its own scratch schema and
drops it. Export `EQLDB_PG_TEST` as a `postgresql://` URL to a database the
tests may write to, or put it in `deploy/deploy.pgtest.env`. Without it, a test
that needs the database fails and names the variable. Run it before a release
and before a `rebuild.sh` against production.
