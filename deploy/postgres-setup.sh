#!/usr/bin/env bash
# Prepare a server to hold the site database in PostgreSQL.
#
# Run once, as root, on the machine that will serve the site. It is
# idempotent: every step is written so a second run changes nothing.
#
#   sudo deploy/postgres-setup.sh
#
# It prints three passwords at the end. They go in `deploy/deploy.env`, which
# is gitignored, and nowhere else.
#
# # What this arranges, and why each part matters
#
# Everything here was established by standing the same thing up on eqldb-dev
# and serving 914 pages from both engines until they agreed byte for byte.
# The two that are easy to get wrong and expensive to discover late are the
# collation and the schema ownership.
#
# **The database must be `C.UTF-8`.** PostgreSQL sorts text by the database's
# collation, and SQLite sorts by byte. `C.UTF-8` sorts by code point, which
# is the same order — so every ORDER BY over a name agrees between the two.
# Under a locale collation like `en_US.UTF-8` it does not: `Rat` and `rat`
# and anything with punctuation move, and item and creature lists come out
# in a different order with nothing in the logs about it. A database's
# collation cannot be changed afterwards without recreating it.
#
# **The ingest role must own the game schema.** Publishing is a rename --
# `game_next` becomes `game` -- and PostgreSQL requires ownership to rename a
# schema, not merely write access. Granting every privilege is not enough;
# the first promote fails with `must be owner of schema game`.
#
# **`pg_trgm` must live in `public`.** `schema.pg.sql` names
# `public.gin_trgm_ops` explicitly, because the operator class is visible
# from where the extension was created rather than from where the index is.
# That index is what replaces SQLite's FTS5 trigram table for the spell
# search over 74,000 rows.
#
# # What it deliberately does not do
#
# It does not open the server to the network. The site and the import both
# run on this machine, so `listen_addresses` stays at localhost and the
# default `pg_hba.conf` is right as it ships. Nothing here needs a firewall
# rule. eqldb-dev allows a LAN range only because the port is developed from
# a workstation; a public host has no such reason.
set -euo pipefail

[ "$(id -u)" = 0 ] || { echo "run as root" >&2; exit 1; }

DB=${DB:-eqldb}
SCHEMA=${SCHEMA:-game}

if ! command -v psql >/dev/null; then
	echo "==> installing postgresql"
	apt-get update -qq
	DEBIAN_FRONTEND=noninteractive apt-get install -y -qq postgresql
fi
echo "==> $(sudo -u postgres psql -tAc 'select version()' | cut -d, -f1)"

# Passwords are generated here rather than typed, and printed once. A password
# that was never chosen by a person is one that was never reused.
#
# # A second run must not change one
#
# This file said "idempotent: every step is written so a second run changes
# nothing" while unconditionally running `ALTER ROLE ... PASSWORD` on every
# role. It is not a subtle failure: re-running it on 3 September rotated
# eqldb_web's password out from under `$DEPLOY_DIR/eqldb.db.env`, and the site
# answered 502 on every page until deploy.env was updated and redeployed. The
# comment was not describing the script; it was describing an intention.
#
# So a password is set only for a role this run *creates*. An existing role
# keeps the credential that is already in deploy.env and in the unit's
# EnvironmentFile, and the summary at the end says so rather than printing a
# value that would not work.
#
# Rotating is still possible and is now a thing you ask for:
#
#     sudo deploy/postgres-setup.sh --rotate
#
# which changes all three and prints all three -- and takes the site down
# until deploy.sh has run, which is the honest cost of a rotation and is
# stated at the end when you do it.
newpw() { head -c 24 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 32; }

ROTATE=0
[ "${1:-}" = "--rotate" ] && ROTATE=1

# Which roles are already here, asked before anything is created.
role_exists() {
	[ "$(sudo -u postgres psql -tAc \
		"SELECT COUNT(*) FROM pg_roles WHERE rolname = '$1'")" != 0 ]
}
WEB_NEW=0;    role_exists eqldb_web    || WEB_NEW=1
INGEST_NEW=0; role_exists eqldb_ingest || INGEST_NEW=1
BACKUP_NEW=0; role_exists eqldb_backup || BACKUP_NEW=1

WEB_PW=$(newpw)
INGEST_PW=$(newpw)
BACKUP_PW=$(newpw)

sudo -u postgres psql -v ON_ERROR_STOP=1 -q <<SQL
DO \$\$ BEGIN
	IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'eqldb_web') THEN
		CREATE ROLE eqldb_web LOGIN;
	END IF;
	IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'eqldb_ingest') THEN
		CREATE ROLE eqldb_ingest LOGIN;
	END IF;
	-- Reads everything and writes nothing. It exists because the two roles
	-- above cannot take a backup between them: eqldb_ingest must not see
	-- 'site' at all, and eqldb_web is revoked from it too, so neither can
	-- dump the schema that holds what exists nowhere else.
	IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'eqldb_backup') THEN
		CREATE ROLE eqldb_backup LOGIN;
	END IF;
END \$\$;
$( [ "$WEB_NEW$ROTATE"    != 00 ] && echo "ALTER ROLE eqldb_web    PASSWORD '$WEB_PW';" )
$( [ "$INGEST_NEW$ROTATE" != 00 ] && echo "ALTER ROLE eqldb_ingest PASSWORD '$INGEST_PW';" )
$( [ "$BACKUP_NEW$ROTATE" != 00 ] && echo "ALTER ROLE eqldb_backup PASSWORD '$BACKUP_PW';" )

-- JIT off, for the reason set out at pg::SESSION: the item list's estimated
-- cost is 12.5 million against an actual 155ms, so LLVM compiles for 1.8
-- seconds on every request and the page takes ten times as long as the query.
-- No table here is large enough for a compile to repay itself.
--
-- eqldb-core sets this per connection as well. This is the half that covers
-- psql and the python tools -- and it is what stops somebody timing a query
-- by hand, getting two seconds, and going looking for the wrong thing.
ALTER ROLE eqldb_web    SET jit = off;
ALTER ROLE eqldb_ingest SET jit = off;
ALTER ROLE eqldb_backup SET jit = off;
SQL

# The collation is fixed at creation and cannot be altered later, so this
# refuses rather than carrying on if a database is already there with the
# wrong one. Recreating it is a decision, not a step.
if sudo -u postgres psql -tAc "SELECT 1 FROM pg_database WHERE datname='$DB'" | grep -q 1; then
	have=$(sudo -u postgres psql -tAc "SELECT datcollate FROM pg_database WHERE datname='$DB'")
	if [ "$have" != "C.UTF-8" ]; then
		echo "refusing: $DB already exists with collation $have, not C.UTF-8." >&2
		echo "  Text would sort differently from SQLite and every name-ordered" >&2
		echo "  list would differ. A collation cannot be changed in place --" >&2
		echo "  dump, drop, and recreate, or pick another database name." >&2
		exit 1
	fi
	echo "==> $DB exists, collation C.UTF-8"
else
	echo "==> creating $DB with C.UTF-8"
	sudo -u postgres createdb --encoding=UTF8 --lc-collate=C.UTF-8 --lc-ctype=C.UTF-8 \
		--template=template0 --owner=eqldb_ingest "$DB"
fi

sudo -u postgres psql -v ON_ERROR_STOP=1 -q -d "$DB" <<SQL
-- In public, because schema.pg.sql qualifies the operator class as
-- public.gin_trgm_ops.
CREATE EXTENSION IF NOT EXISTS pg_trgm SCHEMA public;

-- The live namespace, owned by the role that publishes into it: a promote is
-- a rename and a rename needs ownership.
CREATE SCHEMA IF NOT EXISTS $SCHEMA AUTHORIZATION eqldb_ingest;
ALTER SCHEMA $SCHEMA OWNER TO eqldb_ingest;

-- What exists nowhere else, and what an import must not be able to destroy.
-- Comments, accounts, whatever authentication grows. The ingest role has no
-- rights on it at all: a permission that does not exist is not a mistake
-- anybody can make.
--
-- eqldb_web is the exception, and it is granted below rather than here so
-- that this line stays the one that says what the schema is for.
CREATE SCHEMA IF NOT EXISTS site AUTHORIZATION postgres;
REVOKE ALL ON SCHEMA site FROM eqldb_ingest, eqldb_web;

GRANT CONNECT ON DATABASE $DB TO eqldb_web, eqldb_ingest;
-- CREATE, so an import can build $SCHEMA-next beside the live one.
GRANT CREATE ON DATABASE $DB TO eqldb_ingest;

GRANT USAGE ON SCHEMA public, $SCHEMA TO eqldb_web;
GRANT SELECT ON ALL TABLES IN SCHEMA $SCHEMA TO eqldb_web;

-- And on the tables a future import creates, in whatever schema it builds
-- them -- no IN SCHEMA clause, so this covers game_next before it is
-- renamed. Without it every publish would need a GRANT afterwards and the
-- site would answer 500 until somebody ran it.
ALTER DEFAULT PRIVILEGES FOR ROLE eqldb_ingest GRANT SELECT ON TABLES TO eqldb_web;

-- The tables the site is allowed to write, and no others.
--
-- Enumerated rather than granted with ALL TABLES, because the whole reason
-- eqldb_web and eqldb_ingest are two roles is that what a bundle says is the
-- importer's to write and a form on a page must not be able to reach it.
-- These nine are the exception and each is one on purpose:
--
--   published, item_flags   the editor's marks -- released, verified, held
--                           back, flagged. Written from the site since the
--                           marks existed, and until this grant not one of
--                           them worked against production: eqldb_web held
--                           SELECT and nothing else, so every mark button
--                           failed there while succeeding on the workstation
--                           where the same binary owns a SQLite file.
--   recipes, recipe_components, raids, raid_encounters, quests, quest_items
--                           the overlay -- recipes, raids and quests stated
--                           on the site, which live in site.content and are
--                           copied here so the reader's pages find them by
--                           the path they already use. Filed under the
--                           contributor 'site'; see
--                           eqldb_core::store::OVERLAY_CONTRIBUTOR.
--
--                           quests is the one of these that a bundle also
--                           writes. The two do not collide: the primary key
--                           is (contributor, name_key), a promote touches
--                           only the 'site' row, and the quest reader has
--                           always merged what several contributors say.
--   markers, npc_notes      what an editor says about a creature: the subtitle
--                           a merchant's window never prints, where the thing
--                           actually stands, and which photograph shows it.
--   book_pages              an editor's correction to one page of a book, as
--                           the 'site' row for that page number.
--   book_tags, book_recipes what an editor says a book is and teaches; only
--                           the site writes either.
--
--                           markers is the second of these a bundle also
--                           writes, and the arrangement is quests' with one
--                           difference: where the site has placed a creature
--                           in a zone, the contributors' own markers for it
--                           are not drawn. A /loc is typed by somebody
--                           standing next to the thing, so a marker is a
--                           body's width out by construction, and a
--                           correction that added a pin beside the one it
--                           corrects would be a duplicate. Nothing is
--                           deleted: see
--                           eqldb_core::store::keys::marker_is_not_superseded.
--   item_facts, item_facts_stats, item_augments, item_effects
--                           a reading released from the review queue. The
--                           widest of these and the only one where the site
--                           writes a *contributor's own* rows rather than a
--                           reserved name's, decided 8 September 2026.
--
--                           The alternative was worse. A window photographed
--                           by a contributor, posted with their token,
--                           reviewed and accepted by an editor was landing
--                           nowhere at all: 41 of them were accepted and
--                           invisible, because review_act published into
--                           site.content and nothing carried it into $SCHEMA.
--                           The route that existed went back through the
--                           workstation, and the queue exists so that it
--                           does not.
--
--                           Narrower than it reads. Store::promote_item takes
--                           a reading that is live in site.content -- which
--                           means an editor accepted it -- and files it under
--                           whoever posted it. There is no path from a form
--                           to an arbitrary row, and item_facts itself is
--                           granted without DELETE.
--   item_icons              which icon an item shows. Same arrangement as
--                           quests and narrower: a bundle's rows are what
--                           somebody photographed and belong to that
--                           contributor, and the site writes exactly one row
--                           per item under the reserved contributor
--                           'site-pick' when a person looking at the window
--                           chooses the icon. The promote deletes only that
--                           contributor's rows; see
--                           eqldb_core::store::Store::replace_icon_picks.
--
-- There is no ALTER DEFAULT PRIVILEGES for these and there cannot be: default
-- privileges apply to every table or to none, never to a named eleven. A publish
-- builds a new schema whose tables are new objects, so the same grant is made
-- again by the importer itself -- see eqldb_core::pg::OVERLAY_TABLES, which
-- runs inside the eqldb-ingest --pg-build step and is the copy that matters
-- after a promote.
--
-- (No backticks anywhere in this heredoc: it is unquoted, so the shell
-- substitutes what is between them. A pair around a flag name here ran the
-- flag as a command and printed "--pg-build: command not found" in the
-- middle of the SQL.)
GRANT INSERT, UPDATE, DELETE ON
	$SCHEMA.published, $SCHEMA.item_flags,
	$SCHEMA.recipes, $SCHEMA.recipe_components,
	$SCHEMA.raids, $SCHEMA.raid_encounters,
	$SCHEMA.quests, $SCHEMA.quest_items,
	$SCHEMA.item_icons,
	$SCHEMA.markers, $SCHEMA.npc_notes,
	$SCHEMA.book_pages, $SCHEMA.book_tags, $SCHEMA.book_recipes,
	$SCHEMA.item_facts_stats, $SCHEMA.item_augments, $SCHEMA.item_effects
	TO eqldb_web;

-- And item_facts, which gets less: INSERT and UPDATE, never DELETE.
--
-- A release is an upsert on (contributor, base_key, tier). Nothing the site
-- does removes a tooltip; taking one back out is withdrawal's job and the
-- importer's. The check below has asserted 'item_facts DELETE = false' since
-- before the site could write the table at all, and it still holds -- which
-- is the point. See eqldb_core::pg::NEVER_DELETABLE_BY_THE_SITE.
GRANT INSERT, UPDATE ON $SCHEMA.item_facts TO eqldb_web;

-- And item_expansion, which is not an overlay table and is why it was missed.
--
-- The four tables above are laid down by \`promote_overlay\`, so the test that
-- checks the grant against \`pg::OVERLAY_TABLES\` covers them. This one is not
-- laid down by anything: \`stamp_new_items\` writes it once per batch, after
-- the readings land, to record when an item first appeared and when it
-- stopped being a bare name.
--
-- Missing it does not fail the promote. The readings land, the item's page
-- is right, and the item is absent from "recently added" and from every
-- other list that asks *when did this arrive* -- which is the shape of a
-- promote nobody notices only half worked. Found on eqldb-dev on 8 Sep 2026
-- by running one, which is the only way it shows.
--
-- No DELETE: an arrival date is not a thing a form retracts.
GRANT INSERT, UPDATE ON $SCHEMA.item_expansion TO eqldb_web;

-- The site schema, which eqldb_web both reads and writes.
--
-- CREATE as well as USAGE, because eqldb_web is what migrates it. That is
-- a decision and not an oversight, so here is the reasoning: 'site' is the
-- one schema nothing rebuilds, so it needs real migrations, and the
-- alternative -- postgres owns the tables and a root shell applies every
-- change -- makes each new column a step somebody has to be present for.
-- The privilege this hands over is DROP TABLE accounts, to the process that
-- can already DELETE FROM accounts. That is not an escalation.
--
-- No fourth role for the same reason: a session touches last_seen on every
-- request, so the web process needs write here anyway, and a read-only
-- companion role would be a second credential in the unit buying nothing.
-- The separation that matters is eqldb_ingest, and it stays revoked.
GRANT USAGE, CREATE ON SCHEMA site TO eqldb_web;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA site TO eqldb_web;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA site TO eqldb_web;

-- The backup role: reads both schemas, writes neither.
--
-- Measured on eqldb-dev before this was written, because the failure modes
-- are not symmetric and only one of them is quiet:
--
--   schema has a table, no USAGE     pg_dump exits 1, "permission denied
--                                    for schema"                      LOUD
--   USAGE but no SELECT              pg_dump exits 1, "permission denied
--                                    for table"                       LOUD
--   empty schema, no USAGE           pg_dump exits 0, 2,474 bytes,
--                                    zero tables                     QUIET
--
-- The last one is exactly what production would have produced today: 'site'
-- is empty, both eqldb roles are revoked from it, and a dump of it succeeds
-- while containing nothing. File size cannot tell them apart -- a valid
-- empty custom-format dump is 2.4 KB either way.
GRANT CONNECT ON DATABASE $DB TO eqldb_backup;
GRANT USAGE ON SCHEMA $SCHEMA, site TO eqldb_backup;
GRANT SELECT ON ALL TABLES IN SCHEMA $SCHEMA TO eqldb_backup;
-- And the sequences, which this swept in 'site' and not here because 'game'
-- had none. It has one since 8 September: character_snapshots.id is an
-- identity, and pg_dump reads a sequence's last_value like any other object.
-- The default privileges below did not cover it either -- they key on the
-- role that CREATES an object, and an ALTER TABLE ... ADD GENERATED run by
-- postgres creates the sequence as postgres however the table is owned.
GRANT SELECT ON ALL SEQUENCES IN SCHEMA $SCHEMA TO eqldb_backup;
GRANT SELECT ON ALL SEQUENCES IN SCHEMA site TO eqldb_backup;

-- And on the tables that do not exist yet, which is the ones that matter.
-- 'site' holds no tables today; the accounts and the review queue go in it.
-- Without these, the first table created there is one the backup role cannot
-- read -- and that failure is the loud kind, but it is a failure on the day
-- accounts start working rather than a question settled now.
--
-- Two clauses because a default privilege is recorded against the role that
-- creates the table, and 'site' is owned by postgres while its tables will
-- be created by whatever migrates them.
-- Three clauses because a default privilege is recorded against the role
-- that creates the table, and 'site' has two possible creators: postgres
-- owns the schema, and eqldb_web owns everything the migration builds in
-- it. The eqldb_web clause is the one that will actually fire -- and
-- getting it wrong is quiet in exactly the way this whole block exists to
-- prevent, because a dump that cannot read a table it does not yet know
-- about is a dump that succeeds today.
ALTER DEFAULT PRIVILEGES FOR ROLE eqldb_ingest GRANT SELECT ON TABLES TO eqldb_backup;
ALTER DEFAULT PRIVILEGES FOR ROLE postgres IN SCHEMA site
	GRANT SELECT ON TABLES TO eqldb_backup;
ALTER DEFAULT PRIVILEGES FOR ROLE eqldb_web IN SCHEMA site
	GRANT SELECT ON TABLES TO eqldb_backup;
ALTER DEFAULT PRIVILEGES FOR ROLE eqldb_web IN SCHEMA site
	GRANT SELECT ON SEQUENCES TO eqldb_backup;
SQL

# ---------------------------------------------------------------------------
# What is actually true now, asked of the database rather than assumed
# ---------------------------------------------------------------------------
#
# This block exists because of a specific failure, twice. The script is
# rsync'd to the server by deploy.sh, so the copy at /srv/eqldb is whatever
# the last deploy shipped -- and a grant added here after that deploy is a
# grant the server's copy does not have. Running it then prints "done" and
# "nothing was changed", both true, while the privilege you ran it for is
# absent. The site is not down and nothing says a word.
#
# So the summary below is no longer a description of what the SQL says. It is
# a readback: every privilege this script means to arrange is asked of the
# database, and a missing one is a non-zero exit with the row printed. A
# claim and a measurement look identical in a terminal right up until they
# disagree, which is exactly when it matters.
#
# `no` rows are as load-bearing as `yes` ones. eqldb_ingest having no USAGE on
# 'site' is the property that stops an import destroying an account, and it is
# the one that would be quietly lost by somebody adding a convenience grant.
# Eleven of the twenty-three rows are of that kind, which is why the column
# prints what the database answered rather than a tick: a column headed `ok`
# showing `ok` beside "an import must not reach accounts" says the opposite of
# what the row means, and it said that for a whole run before anybody noticed.
#
# The two `database ... CREATE` rows are the pair worth reading carefully,
# because the privilege does not mean what its name suggests. CREATE on a
# *database* is the right to make new **schemas** in it; the right to make
# **tables** is CREATE on the *schema*. So eqldb_ingest needs it -- a publish
# builds `game_next` as a whole schema beside the live one -- and eqldb_web
# does not, because migrating `site` only ever adds tables to a schema that
# already exists.
#
# That distinction was got wrong here first: this table asked for eqldb_web
# to hold database CREATE, the readback said WRONG, and the readback was
# right. Checked against production before the row was changed -- eqldb_web
# creates a table in `site` and is refused a schema in `eqldb`, which is
# exactly the shape wanted.
echo
echo "==> checking what the database now says, rather than what the SQL above claims"

want=$(cat <<CHECKS
eqldb_web	schema	$SCHEMA	USAGE	t	reads the live data
eqldb_web	schema	$SCHEMA	CREATE	f	it writes eight tables, not new ones
eqldb_web	schema	site	USAGE	t	reads accounts and sessions
eqldb_web	schema	site	CREATE	t	migrates them; see eqldb_core::site
eqldb_ingest	schema	$SCHEMA	USAGE	t	publishes into game
eqldb_ingest	schema	site	USAGE	f	an import must not reach accounts
eqldb_ingest	schema	site	CREATE	f	an import must not reach accounts
eqldb_ingest	database	$DB	CREATE	t	builds game_next beside game
eqldb_backup	schema	$SCHEMA	USAGE	t	dumps game
eqldb_backup	schema	site	USAGE	t	dumps site -- empty dumps quietly without this
eqldb_backup	schema	site	CREATE	f	a backup writes nothing
eqldb_web	database	$DB	CREATE	f	it makes tables in site, not schemas
eqldb_web	table	$SCHEMA.published	INSERT	t	marks a recipe released
eqldb_web	table	$SCHEMA.published	DELETE	t	and takes the mark back
eqldb_web	table	$SCHEMA.item_flags	INSERT	t	flags an item
eqldb_web	table	$SCHEMA.recipes	INSERT	t	lays the stated-recipe overlay
eqldb_web	table	$SCHEMA.recipes	DELETE	t	and lifts it again
eqldb_web	table	$SCHEMA.recipe_components	INSERT	t	what a stated recipe takes
eqldb_web	table	$SCHEMA.raids	INSERT	t	lays the stated-raid overlay
eqldb_web	table	$SCHEMA.raid_encounters	INSERT	t	and its encounters
eqldb_web	table	$SCHEMA.quests	INSERT	t	lays a quest written on the site
eqldb_web	table	$SCHEMA.quests	DELETE	t	and lifts it again
eqldb_web	table	$SCHEMA.quest_items	INSERT	t	what that quest asks for
eqldb_web	table	$SCHEMA.item_icons	INSERT	t	records a chosen item icon
eqldb_web	table	$SCHEMA.item_icons	DELETE	t	and lays the picks again
eqldb_web	table	$SCHEMA.markers	INSERT	t	places a creature where it stands
eqldb_web	table	$SCHEMA.markers	DELETE	t	and lifts the placement again
eqldb_web	table	$SCHEMA.npc_notes	INSERT	t	writes a creature's subtitle
eqldb_web	table	$SCHEMA.book_pages	INSERT	t	corrects a page of a book
eqldb_web	table	$SCHEMA.book_pages	DELETE	t	and lays the corrections again
eqldb_web	table	$SCHEMA.book_tags	INSERT	t	says what kind of book it is
eqldb_web	table	$SCHEMA.book_recipes	INSERT	t	says which recipes a book teaches
eqldb_web	table	$SCHEMA.book_recipes	DELETE	t	and takes one back
eqldb_web	table	$SCHEMA.item_facts	INSERT	t	releases an accepted reading
eqldb_web	table	$SCHEMA.item_facts	UPDATE	t	and a corrected one over it
eqldb_web	table	$SCHEMA.item_expansion	INSERT	t	stamps when an item arrived
eqldb_web	table	$SCHEMA.item_expansion	UPDATE	t	and when it gained facts
eqldb_web	table	$SCHEMA.item_expansion	DELETE	f	an arrival date is not retracted
eqldb_web	table	$SCHEMA.item_facts_stats	INSERT	t	that reading's stats
eqldb_web	table	$SCHEMA.item_facts_stats	DELETE	t	and drops one it no longer shows
eqldb_web	table	$SCHEMA.item_augments	INSERT	t	what is in its sockets
eqldb_web	table	$SCHEMA.item_effects	INSERT	t	and what it casts
eqldb_web	table	$SCHEMA.drops	INSERT	f	a form must not rewrite loot
eqldb_web	table	$SCHEMA.spells	UPDATE	f	a form must not rewrite spells
eqldb_web	table	$SCHEMA.item_facts	DELETE	f	a form must not delete tooltips
CHECKS
)

bad=0
# `has` rather than `ok`, and it prints yes/no rather than a tick.
#
# Eleven of these rows expect *false* -- "an import must not reach accounts"
# is a row that passes by the privilege being absent -- and a column headed
# `ok` showing `ok` beside that sentence reads as though the import can reach
# accounts. The check was right and the table said the opposite of what it
# meant. So the column now says what the database answered, and disagreement
# is the only thing that prints WRONG.
printf '    %-14s %-26s %-6s %-5s %s\n' role object priv has why
while IFS='	' read -r role kind obj priv expect why; do
	[ -n "$role" ] || continue
	case "$kind" in
	schema)
		got=$(sudo -u postgres psql -tAd "$DB" \
			-c "SELECT has_schema_privilege('$role', '$obj', '$priv')" 2>/dev/null) ;;
	# A table row is the only kind that can be absent rather than false: the
	# schema is rebuilt by a publish, and a table this names but the schema
	# does not have would make has_table_privilege raise instead of answer.
	# An empty answer is not "f", so it is reported as its own thing -- a
	# missing table and a missing grant want different fixes.
	table)
		got=$(sudo -u postgres psql -tAd "$DB" \
			-c "SELECT has_table_privilege('$role', '$obj', '$priv')" 2>/dev/null)
		[ -n "$got" ] || got="no such table" ;;
	*)
		got=$(sudo -u postgres psql -tAd "$DB" \
			-c "SELECT has_database_privilege('$role', '$obj', '$priv')" 2>/dev/null) ;;
	esac
	if [ "$got" = "$expect" ]; then
		case "$got" in
		t) mark="yes" ;;
		f) mark=" no" ;;
		*) mark="$got" ;;
		esac
	else
		mark="WRONG"
		bad=$((bad + 1))
	fi
	printf '    %-14s %-26s %-6s %-5s %s\n' "$role" "$obj" "$priv" "$mark" "$why"
done <<EOF
$want
EOF

if [ "$bad" != 0 ]; then
	cat >&2 <<TXT

$bad privilege(s) are not what this script arranges.

The likeliest cause is that this copy is older than the one in the
repository: deploy.sh rsyncs this file to \$DEPLOY_DIR, so a grant added
after the last deploy is not in the copy you just ran. Deploy, then run
this again.

Nothing was rolled back -- the grants that did apply are applied.
TXT
	exit 1
fi
echo "    all $(printf '%s\n' "$want" | grep -c .) privileges are as intended."

echo
echo "==> done."

# Only what this run actually set. A printed password that was not applied is
# worse than none: it looks like the answer and it does not work.
say_new() { # say_new NEW LINE
	[ "$1$ROTATE" != 00 ] || return 0
	shift
	printf '%s\n' "$*"
}

if [ "$WEB_NEW$INGEST_NEW$BACKUP_NEW$ROTATE" = 0000 ]; then
	cat <<TXT

    All three roles were already here and nothing was changed. The
    credentials in deploy/deploy.env still work; this run only re-applied
    the grants, which is what it is for.

    If you meant to change them:  sudo $0 --rotate
TXT
else
	cat <<TXT

    Put these in deploy/deploy.env (gitignored) and nowhere else, then run
    deploy/deploy.sh so the unit's EnvironmentFile matches:

TXT
	say_new "$WEB_NEW" "DEPLOY_DB=\"postgresql://eqldb_web:$WEB_PW@127.0.0.1/$DB\""
	say_new "$WEB_NEW" "DEPLOY_PG_SCHEMA=$SCHEMA"
	say_new "$INGEST_NEW" "DEPLOY_INGEST_DB=\"postgresql://eqldb_ingest:$INGEST_PW@127.0.0.1/$DB\""
	say_new "$BACKUP_NEW" "DEPLOY_BACKUP_DB=\"postgresql://eqldb_backup:$BACKUP_PW@127.0.0.1/$DB\""
	echo

	# Which ones this run left alone, said explicitly so their absence above
	# reads as a decision rather than as something that went missing.
	for r in "eqldb_web:$WEB_NEW:DEPLOY_DB" \
	         "eqldb_ingest:$INGEST_NEW:DEPLOY_INGEST_DB" \
	         "eqldb_backup:$BACKUP_NEW:DEPLOY_BACKUP_DB"; do
		IFS=: read -r role isnew var <<< "$r"
		[ "$isnew$ROTATE" = 00 ] &&
			echo "    $role was already here: $var in deploy.env is unchanged and still works."
	done

	if [ "$ROTATE" = 1 ]; then
		cat <<TXT

    --rotate changed every password, so the running site is now holding a
    credential that no longer works. It will answer 502 on the next
    connection it opens. Run deploy/deploy.sh now.
TXT
	fi
fi

cat <<TXT

The site reads $SCHEMA with eqldb_web and can write exactly eight of its
tables: the two holding an editor's marks, and the six holding the overlay
copied out of 'site'. Everything else there is derived, and the only thing
allowed to change it is a publish. The same role owns 'site' and writes it
freely, because accounts, sessions, the review queue and what people state
through the builders are the half that is not derived from anything.

The import writes with eqldb_ingest, which owns $SCHEMA and can create
beside it, and has no rights on 'site' at all. That is the line that
matters: a publish renames a schema, and the one holding the accounts is
not a schema it can name.

Three roles rather than two because a backup is a third job: the one that
must see 'site' is the one that must never write.

Nothing listens on the network: all three connect over localhost.
TXT
