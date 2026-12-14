#!/usr/bin/env bash
# Back up the PostgreSQL database the site serves, and prove it by reading it.
#
# `deploy/backup.sh` is the workstation's daily: uploads, upload records, and
# the SQLite the build produces. This is the other half — the database on the
# droplet, which since 3 September is what the site actually reads.
#
# # Why this is a second script and not a flag on the first
#
# Different failure domains. backup.sh needs nothing but this machine and
# refuses rather than half-succeeding; folding a droplet into it would turn a
# working local backup red every time the network is down. They also protect
# different things: backup.sh protects what only the workstation has, and this
# protects what only the server has.
#
# # What is actually at risk, and what only looks like it
#
# **`game` was derived, and is not any more.** It was 73 tables rebuilt from
# `eqldb.sqlite` by one `deploy.sh --publish` — and that SQLite is backed up
# and verified nightly by backup.sh, so a dump of `game` bought recovery
# *time*, not recovery, with `game_old` beside it as a one-deep undo.
#
# Two things changed that, both on 8 September 2026. `observed` records what
# each bundle was a bundle *of*, and the ingest writes it on the server — so a
# rebuild from the workstation does not have those rows and never will. Its
# first row is genesis, the frozen baseline a withdrawal replays forward from,
# and nothing before genesis is reconstructable at all. Losing `observed`
# therefore does not cost recovery time; it costs the ability to take anything
# back out.
#
# The bundles that replay reads are the other half, and they are not in this
# dump: they live in `uploads/<who>/bundles/` and come down with the rsync in
# backup.sh. A restore needs both, from two scripts, which is worth knowing
# before the morning somebody needs one.
#
# **`site` is not.** It is the schema `postgres-setup.sh` creates for what
# exists nowhere else — accounts, sessions, the review queue, comments. It
# holds zero tables today. The day it holds one, this script is the only thing
# standing between that row and a disk failure, and nothing about the day it
# stops being empty will announce itself.
#
# So this is written now, while it is guarding nothing, on purpose.
#
# # The failure this is shaped around
#
# `pg_dump` of a schema the connecting role cannot read does not always fail.
# Measured on eqldb-dev rather than assumed:
#
#     schema has a table, no USAGE   exits 1, "permission denied for schema"
#     USAGE but no SELECT            exits 1, "permission denied for table"
#     empty schema, no USAGE         exits 0, 2,474 bytes, zero tables
#
# The third is exactly what production would produce today. `site` is empty
# and both eqldb roles are revoked from it, so a dump of it succeeds and
# contains nothing — and a valid empty custom-format dump is 2.4 KB, the same
# size a correct dump of an empty schema is. Nothing about the file says which
# one you have.
#
# Hence `eqldb_backup`, and hence the privilege check below: this asks whether
# it *can* read each schema before it believes an empty answer from one.
#
# Usage:
#   deploy/pg-backup.sh                 take one, verify it, rotate
#   deploy/pg-backup.sh --check         verify the newest without taking one
#   deploy/pg-backup.sh --restore DIR   load it into a scratch database on the
#                                       test box, check every row count against
#                                       the manifest, and drop it
#   deploy/pg-backup.sh --env FILE      which deploy env (default deploy.env)
#   deploy/pg-backup.sh --dry-run       everything up to the dump
set -euo pipefail

cd "$(dirname "$0")/.."
here=$(pwd)

env_file=deploy/deploy.env
mode=take
restore_dir=
dry=

while [ $# -gt 0 ]; do
	case $1 in
	--check) mode=check ;;
	--restore) mode=restore; restore_dir=${2:-}; shift ;;
	--env) env_file=${2:-}; shift ;;
	--dry-run) dry=1 ;;
	-h | --help) sed -n '/^# Usage:/,/^set -euo/p' "$0" | sed 's/^# \?//;$d'; exit 0 ;;
	*) echo "pg-backup: unknown argument $1" >&2; exit 1 ;;
	esac
	shift
done

die() { echo "pg-backup: $*" >&2; exit 1; }
say() { echo "    $*"; }

# Its own tree, not a subdirectory of backup.sh's.
#
# backup.sh takes "the newest backup" as the newest *directory* under
# $BACKUP_DIR and only rotates the ones carrying a MANIFEST.txt. A `postgres/`
# directory in there would be picked as the newest by `--check` and never
# rotated, which is two bugs for the sake of one shared path.
PG_BACKUP_DIR="${PG_BACKUP_DIR:-$HOME/eqldb-pg-backups}"
PG_BACKUP_KEEP="${PG_BACKUP_KEEP:-14}"

list_backups() {
	find "$PG_BACKUP_DIR" -mindepth 1 -maxdepth 1 -type d -printf '%T@ %p\n' 2>/dev/null |
		sort -n | cut -d' ' -f2-
}
newest() { list_backups | tail -1; }

# ----------------------------------------------------------------- check ---
# What a dump can be checked for here, and what it cannot.
#
# The archive itself is read on the server, where `pg_restore` exists and the
# live database is there to compare against. This machine has no
# postgresql-client, so what it can do is confirm the file that arrived is the
# file that was checked -- by digest, not by size -- and that the check that
# ran over there actually covered something.
#
# Both halves are stated in the output. A check that quietly skips the part it
# cannot do is the shape this project keeps finding, so this says which of the
# two ran rather than printing "sound" either way.
manifest_says() { grep "^$2 " "$1/MANIFEST.txt" 2>/dev/null | cut -d' ' -f2-; }

check_local() {
	local dir=$1 dump="$1/eqldb.dump" man="$1/MANIFEST.txt"
	[ -f "$dump" ] || die "no eqldb.dump in $dir"
	[ -s "$dump" ] || die "$dump is zero bytes. That is the failure this checks for."
	[ -f "$man" ] || die "no MANIFEST.txt in $dir, so nothing says what this should hold"

	local want got
	want=$(manifest_says "$dir" sha256)
	[ -n "$want" ] || die "$man records no sha256, so this dump cannot be identified"
	got=$(sha256sum "$dump" | cut -d' ' -f1)
	[ "$want" = "$got" ] ||
		die "$dump is not the file the manifest describes
       manifest $want
       on disk  $got"
	say "digest matches the manifest"

	# What the server compared, restated here so a person reading a backup a
	# year from now sees the numbers rather than a verdict.
	local covered=0 schema live indump
	while read -r schema live indump; do
		[ -n "$schema" ] || continue
		covered=$((covered + 1))
		printf '    %-8s %5s table(s) live, %5s in the dump\n' "$schema" "$live" "$indump"
		[ "$indump" -ge "$live" ] ||
			die "$schema holds $live table(s) live and $indump in the dump"
	done < <(grep '^covered ' "$man" | cut -d' ' -f2-)

	# A comparison over no schemas is not a pass. Same rule the publish gate
	# applies: the summary has to have counted something.
	[ "$covered" -gt 0 ] ||
		die "MANIFEST.txt records no schema comparison, so nothing was checked.
       That is not a pass, it is a check that did not run."
	echo "    $covered schema(s) covered; 0 short"

	# The upload records that travelled beside the dump.
	#
	# Checked by reading the tables back rather than by the file existing.
	# The failure this is shaped around is the one `VACUUM INTO` prevents: a
	# copy taken past a 4 MB write-ahead log is a valid SQLite database, of
	# the right size, that opens cleanly and is missing three days of rows.
	# Nothing about such a file says which one you have -- the same shape as
	# the empty-schema dump this script's header describes -- so the counts
	# are compared, not the bytes.
	#
	# What the manifest expects is read first (EQLDB-288). A backup whose
	# manifest recorded the upload records and which arrived without them is
	# incomplete, not PostgreSQL-only; only a manifest that names no SQLite
	# state makes the file's absence a choice.
	local want_sha declared
	want_sha=$(manifest_says "$dir" state_sha256 || true)
	declared=$(grep -c '^sqlite ' "$dir/MANIFEST.txt" || true)
	if [ ! -f "$dir/state.sqlite" ] && { [ -n "$want_sha" ] || [ "$declared" -gt 0 ]; }; then
		die "the manifest records state.sqlite${want_sha:+ (sha256 $want_sha)} and
       $declared table count(s), and the file is not in $dir.
       This backup is incomplete."
	fi
	if [ -f "$dir/state.sqlite" ]; then
		local got_sha
		got_sha=$(sha256sum "$dir/state.sqlite" | cut -d' ' -f1)
		[ -z "$want_sha" ] || [ "$want_sha" = "$got_sha" ] ||
			die "state.sqlite is not the file the manifest describes"
		if command -v sqlite3 >/dev/null; then
			local counted=0 tbl want got
			while read -r _ tbl want; do
				[ -n "$tbl" ] || continue
				[ "$want" != skip ] || continue
				got=$(sqlite3 "$dir/state.sqlite" "SELECT COUNT(*) FROM $tbl" 2>/dev/null || echo x)
				[ "$want" = "$got" ] ||
					die "$tbl holds $want row(s) in the manifest and $got here"
				counted=$((counted + 1))
				printf '    %-20s %6s row(s)\n' "$tbl" "$got"
			done < <(grep '^sqlite ' "$dir/MANIFEST.txt")
			[ "$counted" -gt 0 ] ||
				die "state.sqlite arrived and no table in it was compared.
       That is not a pass, it is a check that did not run."
			say "upload records: $counted table(s) read back, all matching"
		else
			say "note: sqlite3 is not installed here, so the upload records"
			say "      arrived unread. The digest matched."
		fi
	else
		say "note: no upload records in this backup. If the server has an"
		say "      uploads/state.sqlite, that is a gap and not a choice."
	fi

	# And the archive itself, if this machine can read one.
	if command -v pg_restore >/dev/null; then
		pg_restore -l "$dump" >/dev/null 2>&1 ||
			die "$dump does not parse as an archive"
		say "the archive parses here too"
	else
		say "note: pg_restore is not installed here, so the archive itself was"
		say "      re-read on the server and not again on this machine."
	fi
}

if [ "$mode" = check ]; then
	dir=$(newest) || true
	[ -n "${dir:-}" ] || die "no backup in $PG_BACKUP_DIR"
	echo "==> checking $dir"
	sed -n '1,4p' "$dir/MANIFEST.txt"
	check_local "$dir"
	exit 0
fi

# ---------------------------------------------------------------- restore ---
# Load the dump into a scratch database on the test box, count what came back,
# and drop it.
#
# # Why this is the only check that means anything
#
# Everything above verifies the *file*: the digest matches, the archive parses,
# the table count is not short. All of that can be true of a dump that will not
# load. `--check` says the bytes are the bytes; this says the database comes
# back, and it is the only one of the two that is a backup.
#
# The comparison is against `MANIFEST.txt`, which carries a counted row total
# for every table -- taken from the live database at dump time, before the dump
# existed. So the restored copy is measured against what production held, not
# against the dump's own account of itself. A dump asked how many rows it
# should have contains its own answer.
#
# # Why a scratch database and not a scratch schema
#
# The card asked for a schema. It cannot be one: the archive carries
# `CREATE SCHEMA game` and `CREATE SCHEMA site` by those names, and
# `pg_restore` has no rename. Restoring into a schema would mean either
# clobbering whatever `game` the test box already has -- eqldb-dev's
# `eqldb_test` database has one, 73 tables of it -- or rewriting the archive
# text, which is a worse thing to trust than the archive.
#
# A database is free, has no name to collide with, and drops in one statement.
#
# # Why `sudo -u postgres` rather than the test credential
#
# `eqldb_test` has no CREATEDB, and `pg_trgm` has to exist in the target before
# the restore reaches `spells_name_trgm` -- `pg_dump --schema=` does not carry
# extensions, because an extension does not live in a schema. Both want a
# superuser, and the test box is where one is available without ceremony.
#
# `deploy/deploy.pgtest.env` is still what says a test box exists, and now also
# says how to reach it.
if [ "$mode" = restore ]; then
	[ -n "$restore_dir" ] && [ -d "$restore_dir" ] ||
		die "usage: deploy/pg-backup.sh --restore BACKUP_DIR"
	[ -f deploy/deploy.pgtest.env ] ||
		die "a restore needs somewhere to restore *to*, and that is the test box.
  deploy/deploy.pgtest.env is missing, and this will not restore onto
  production -- a recovery that overwrites what you still have is how a
  recovery becomes the incident."

	# The file that is about to be restored is verified first. Restoring a
	# dump nobody checked would make this a test of the restore path rather
	# than of the backup.
	echo "==> checking $restore_dir before restoring it"
	sed -n '1,4p' "$restore_dir/MANIFEST.txt"
	check_local "$restore_dir"

	# shellcheck disable=SC1091
	. deploy/deploy.pgtest.env
	[ -n "${RESTORE_HOST:-}" ] ||
		die "set RESTORE_HOST in deploy/deploy.pgtest.env -- the ssh target of the
  box to restore onto, e.g. deploy@test-box. It is asked for by name
  rather than derived from EQLDB_PG_TEST's hostname so that restoring
  somewhere is always a thing somebody wrote down."

	# And it must not be the box the backup came from. Production is where the
	# data still is; a restore is a rehearsal, and a rehearsal that writes to
	# the stage is the incident.
	if [ -f deploy/deploy.env ]; then
		prod=$(grep '^DEPLOY_HOST=' deploy/deploy.env | cut -d= -f2- | tr -d '"'"'"'')
		prod_h=${prod#*@}
		test_h=${RESTORE_HOST#*@}
		[ "$prod_h" != "$test_h" ] ||
			die "RESTORE_HOST and deploy.env's DEPLOY_HOST are both $prod_h.
  That is production. This restores onto a test box or not at all."
	fi

	# What the manifest says should come back. Read here rather than on the
	# far end, so the numbers being compared against never travel with the
	# thing they are judging.
	man="$restore_dir/MANIFEST.txt"
	grep -q '^rows ' "$man" ||
		die "$man carries no per-table row counts, so a restore has nothing to
  be compared against. That is a manifest from before those were written."
	schemas=$(grep '^rows ' "$man" | cut -d' ' -f2 | cut -d. -f1 | sort -u | tr '\n' ' ')
	want_tables=$(grep -c '^rows ' "$man")
	echo "==> restoring onto $RESTORE_HOST"
	say "manifest: $want_tables table(s) across ${schemas% }"

	if [ -n "$dry" ]; then
		say "dry run: would ship the dump, create a scratch database, restore"
		say "         into it, compare $want_tables row counts and drop it."
		say "         Nothing on $RESTORE_HOST was touched."
		exit 0
	fi

	scratch="eqldb_restore_$(date +%Y%m%d%H%M%S)_$$"
	ssh -n "$RESTORE_HOST" "mkdir -p /tmp/eqldb-restore"
	rsync -az --chmod=F600 "$restore_dir/eqldb.dump" \
		"$RESTORE_HOST:/tmp/eqldb-restore/eqldb.dump"

	# The scratch database is dropped by a trap on the far end, so it goes
	# even when the restore fails half way -- which is the run most likely to
	# leave one behind, and the one where a leftover copy of production's
	# accounts sitting on a test box matters most.
	ssh "$RESTORE_HOST" bash -euo pipefail <<EOF > "$restore_dir/.restored.txt"
scratch=$scratch

# The archive holds production's accounts, its one credential row and its
# sessions, so it is 0600 from the moment it lands and it is 0600 here. It
# cannot simply be made readable: \`pg_restore\` runs as \`postgres\` under sudo
# and the file arrives owned by the deploy account, which is why the first run
# of this failed with "could not open input file ... Permission denied" and
# reported every table missing.
#
# So it is *given* to postgres rather than opened up -- same mode, different
# owner, in a directory only postgres can enter. Not piped on stdin: a
# custom-format archive is read out of order and \`pg_restore\` wants to seek.
hold=/var/lib/postgresql/eqldb-restore
trap 'sudo -u postgres dropdb --if-exists "\$scratch" >/dev/null 2>&1; sudo rm -rf "\$hold"; rm -rf /tmp/eqldb-restore' EXIT
sudo install -d -o postgres -g postgres -m 700 "\$hold"
sudo install -o postgres -g postgres -m 600 \
	/tmp/eqldb-restore/eqldb.dump "\$hold/eqldb.dump"

sudo -u postgres createdb "\$scratch"
# pg_dump --schema= carries no extensions, and game.spells has a gin_trgm_ops
# index. Without this the restore reaches it and fails on a real table.
sudo -u postgres psql -q -d "\$scratch" -c 'CREATE EXTENSION IF NOT EXISTS pg_trgm' >/dev/null

# Run to the end rather than --exit-on-error, so every error is listed, but
# its exit status is carried back and is a gate of its own (EQLDB-286). The
# reason this once ignored it -- ownership and ACL lines failing on a box
# without production's roles -- is what --no-owner and --no-privileges
# already remove. A failed index, constraint or sequence leaves every row
# count right and the restore unusable, so the counts alone cannot pass it.
rc=0
sudo -u postgres pg_restore --no-owner --no-privileges \
	-d "\$scratch" "\$hold/eqldb.dump" > /tmp/eqldb-restore/err.txt 2>&1 || rc=\$?
echo "STATUS \$rc"
errs=\$(grep -c '^pg_restore: error' /tmp/eqldb-restore/err.txt || true)
echo "ERRORS \$errs"
# The first few, carried back rather than counted. A restore that failed
# because the file was not there and one that failed on a single ACL line are
# the same number and not the same event.
sed -n 's/^/ERR /p' /tmp/eqldb-restore/err.txt | head -10

# Counted exactly the way MANIFEST.txt counted, so the two numbers are the
# same question asked twice rather than two questions.
sudo -u postgres psql -tA -F' ' -d "\$scratch" -c "
	SELECT n.nspname || '.' || c.relname,
	       (xpath('/row/c/text()',
	              query_to_xml(format('select count(*) as c from %I.%I',
	                                  n.nspname, c.relname),
	                           false, true, '')))[1]::text::bigint
	  FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
	 WHERE c.relkind = 'r'
	   AND n.nspname NOT IN ('pg_catalog','information_schema','public')
	 ORDER BY 1" | sed 's/^/ROW /'
EOF

	got_back="$restore_dir/.restored.txt"
	errors=$(awk '$1 == "ERRORS" { print $2 }' "$got_back")
	status=$(awk '$1 == "STATUS" { print $2 }' "$got_back")
	if [ "${errors:-0}" != 0 ]; then
		say "pg_restore reported $errors error line(s):"
		sed -n 's/^ERR /        /p' "$got_back"
	fi

	# Compare. Every table the manifest names has to be back, with the same
	# number of rows in it.
	missing=0 differ=0 same=0 extra=0
	while read -r _ qname want; do
		# awk and not grep: a table name is a string, and `game.aa` as a
		# pattern also matches `game_aa`. And an assignment from a failing
		# pipeline ends the script under `set -euo pipefail`, which made a
		# missing table exit silently rather than report itself.
		got=$(awk -v k="$qname" '$1 == "ROW" && $2 == k { print $3 }' "$got_back")
		if [ -z "$got" ]; then
			printf '    MISSING  %-40s %8s rows in the manifest\n' "$qname" "$want"
			missing=$((missing + 1))
		elif [ "$got" != "$want" ]; then
			printf '    DIFFERS  %-40s %8s live, %8s restored\n' "$qname" "$want" "$got"
			differ=$((differ + 1))
		else
			same=$((same + 1))
		fi
	done < <(grep '^rows ' "$man")

	# A table in the restore the manifest does not name is as wrong as one
	# missing: it means the two are not describing the same database.
	while read -r _ qname _; do
		awk -v k="$qname" '$1 == "rows" && $2 == k { f = 1 } END { exit !f }' "$man" || {
			printf '    EXTRA    %-40s not in the manifest\n' "$qname"
			extra=$((extra + 1))
		}
	done < <(awk '$1 == "ROW"' "$got_back")

	rm -f "$got_back"

	# Both gates, the restore's own and the counts, and neither alone. A
	# missing STATUS line is a failure too: it means the far end never got as
	# far as saying.
	[ "${status:-missing}" = 0 ] ||
		die "pg_restore exited ${status:-without reporting a status}, with
       ${errors:-an unknown number of} error line(s) listed above. A restore
       that errored is not a recovery, whatever the row counts say."

	# The rule the publish gate and the coverage check both apply: a
	# comparison that compared nothing is not a pass.
	[ "$same" -gt 0 ] ||
		die "no table was compared. That is not a restore, it is a run that
       produced no evidence."
	echo "    $same table(s) restored with the row count the manifest recorded"
	[ "$missing" = 0 ] && [ "$differ" = 0 ] && [ "$extra" = 0 ] ||
		die "$missing missing, $differ with a different count, $extra not in the
       manifest. This backup does not restore to what was taken."
	say "scratch database dropped on $RESTORE_HOST"
	echo "==> restored, compared and dropped"
	exit 0
fi

# ------------------------------------------------------------------ env ---
[ -f "$env_file" ] || die "$env_file does not exist"
# shellcheck disable=SC1090
. "$env_file"

: "${DEPLOY_HOST:?set DEPLOY_HOST in $env_file}"
DEPLOY_DIR="${DEPLOY_DIR:-/srv/eqldb}"
SCHEMA="${DEPLOY_PG_SCHEMA:-game}"

[ -n "${DEPLOY_BACKUP_DB:-}" ] || die "set DEPLOY_BACKUP_DB in $env_file.

  It is the read-only credential deploy/postgres-setup.sh prints third, and
  it is the only one that can see 'site': eqldb_ingest is revoked from that
  schema by design and eqldb_web is revoked with it. A backup taken as either
  of them cannot copy the accounts."

case "$DEPLOY_BACKUP_DB" in
postgresql://* | postgres://*) ;;
*) die "DEPLOY_BACKUP_DB is not a postgresql:// URL. This backs up PostgreSQL;
        deploy/backup.sh is the one that takes the SQLite." ;;
esac

# ------------------------------------------------------------------ take ---
stamp=$(date +%Y-%m-%d-%H%M%S)
dest="$PG_BACKUP_DIR/$stamp"

# The URL becomes PG* variables here rather than on the server, so the remote
# side needs no python and the password never reaches a command line on
# either machine. Same reasoning as deploy.sh's publish env: argv is 0444.
bkenv=$(mktemp -t eqldb-backup-XXXXXX.env)
chmod 600 "$bkenv"
trap 'rm -f "$bkenv"' EXIT
EQLDB_URL="$DEPLOY_BACKUP_DB" python3 - >"$bkenv" <<'PY'
import os, shlex, urllib.parse as u
p = u.urlparse(os.environ["EQLDB_URL"])
print("PGHOST=" + shlex.quote(str(p.hostname or '127.0.0.1')))
print("PGPORT=" + shlex.quote(str(p.port or 5432)))
print("PGUSER=" + shlex.quote(str(u.unquote(p.username or ''))))
print("PGPASSWORD=" + shlex.quote(str(u.unquote(p.password or ''))))
print("PGDATABASE=" + shlex.quote(str(p.path.lstrip('/') or 'eqldb')))
PY
# Quoted now, so an empty one is \`PGPASSWORD=''\` and not a bare \`=\`.
{ grep -q '^PGPASSWORD=.' "$bkenv" && ! grep -qx "PGPASSWORD=''" "$bkenv"; } ||
	die "DEPLOY_BACKUP_DB carries no password"

echo "==> backup of $SCHEMA and site on $DEPLOY_HOST"

if [ -n "$dry" ]; then
	say "dry run: would ship the credential, dump $SCHEMA and site,"
	say "         check each against the live table count, and land it in"
	say "         $dest. Nothing on the server was touched."
	exit 0
fi

ssh -n "$DEPLOY_HOST" "mkdir -p $DEPLOY_DIR/backup"
rsync -az --chmod=F600 "$bkenv" "$DEPLOY_HOST:$DEPLOY_DIR/backup/backup.env"

# One remote script, on stdin, so none of it is in anybody's argv.
ssh "$DEPLOY_HOST" bash -euo pipefail <<EOF
cd $DEPLOY_DIR
trap 'rm -f backup/backup.env backup/eqldb.dump backup/state.sqlite backup/MANIFEST.txt' EXIT
set -a
. backup/backup.env
set +a

for t in pg_dump pg_restore psql; do
	command -v \$t >/dev/null || {
		echo "pg-backup: \$t is not on this server." >&2
		exit 1
	}
done

# Can this role actually see each schema?
#
# Asked before anything is dumped, because an empty answer from a schema you
# cannot read looks exactly like an empty answer from a schema that is empty
# -- and 'site' is empty today, so the quiet failure is the one that would
# happen. A dump of a schema this role cannot read is not a backup of it,
# whether or not there is anything in it this week.
for s in $SCHEMA site; do
	ok=\$(psql -tAc "select has_schema_privilege(current_user, '\$s', 'USAGE')")
	if [ "\$ok" != "t" ]; then
		echo "pg-backup: \$(psql -tAc 'select current_user') cannot read schema \$s." >&2
		echo "           pg_dump would exit 0 and produce a dump with nothing" >&2
		echo "           of \$s in it. Run deploy/postgres-setup.sh as root to" >&2
		echo "           grant the backup role, or fix DEPLOY_BACKUP_DB." >&2
		exit 1
	fi
done

# And each table, by name.
#
# The schema check above is not enough, and 9 September is how that was
# found: \`game.observed\` was created by an alter script running as
# \`postgres\`, which meant \`eqldb_backup\` held no grant on it and inherited
# none -- \`postgres-setup.sh\` grants SELECT on ALL TABLES once, and sets
# default privileges only for tables the *app* roles go on to create.
# USAGE on the schema was still true, so the check above passed and
# \`pg_dump\` failed four thousand characters into a LOCK TABLE statement:
#
#     pg_dump: error: query failed: ERROR: permission denied for table observed
#     pg_dump: detail: Query was: LOCK TABLE game.bundles, game.logs, ... (79 more)
#
# which names the table only if you read to the end of the list. This says
# it in the first line instead. It is a \`psql\` query and costs nothing, and
# the same gap on a table \`pg_dump\` happens not to lock would be silent.
unreadable=\$(psql -tAc "
	SELECT schemaname || '.' || tablename
	  FROM pg_tables
	 WHERE schemaname IN ('$SCHEMA','site')
	   AND NOT has_table_privilege(current_user, schemaname||'.'||tablename, 'SELECT')
	 UNION ALL
	-- Sequences too. pg_dump reads a sequence's last_value like any other
	-- object, and the first table check above passed on 9 September while
	-- character_snapshots_id_seq --- the identity added the day before ---
	-- stopped the dump at the next statement. Same cause, different catalogue.
	SELECT 'SEQUENCE ' || schemaname || '.' || sequencename
	  FROM pg_sequences
	 WHERE schemaname IN ('$SCHEMA','site')
	   AND NOT has_sequence_privilege(current_user, schemaname||'.'||sequencename, 'SELECT')
	 ORDER BY 1")
if [ -n "\$unreadable" ]; then
	echo "pg-backup: \$(psql -tAc 'select current_user') cannot read:" >&2
	echo "\$unreadable" | sed 's/^/               /' >&2
	echo "           A table created by the postgres role rather than by an" >&2
	echo "           app role inherits no default privilege. Grant it:" >&2
	who=\$(psql -tAc 'select current_user')
	echo "\$unreadable" | sed "s/^/               GRANT SELECT ON /;s/\$/ TO \$who;/" >&2
	exit 1
fi

# One snapshot for the dump and for everything the manifest says about it
# (EQLDB-289).
#
# The table and row counts were separate psql calls, before and after
# pg_dump, each in a snapshot of its own. A row committed between the dump
# and the count was in the manifest and not in the dump, and a restore that
# was exactly right then failed its exact-count check against that number.
# A session here holds a read-only repeatable-read transaction open and
# exports its snapshot; pg_dump is given it, and every count below runs
# inside it. They are still independent queries -- the dump is not asked how
# many rows it should have -- but they are asked about the same moment.
rm -f backup/snap.in backup/snap.out
mkfifo backup/snap.in
psql -X -q -tA -v ON_ERROR_STOP=1 < backup/snap.in > backup/snap.out &
snap_pid=\$!
exec 3> backup/snap.in
trap 'exec 3>&- 2>/dev/null; kill \$snap_pid 2>/dev/null; rm -f backup/backup.env backup/eqldb.dump backup/state.sqlite backup/MANIFEST.txt backup/snap.in backup/snap.out' EXIT
echo "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; SELECT pg_export_snapshot();" >&3
for _ in \$(seq 300); do
	[ -s backup/snap.out ] && break
	sleep 0.1
done
snap=\$(head -n1 backup/snap.out)
case "\$snap" in
'' | *[!0-9A-Fa-f-]*)
	echo "pg-backup: could not export a snapshot to dump from (got '\$snap')." >&2
	exit 1 ;;
esac

# psql inside that snapshot. The SQL is on stdin; -q keeps the BEGIN and SET
# tags out of what it prints.
in_snap() {
	{
		echo "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;"
		echo "SET TRANSACTION SNAPSHOT '\$snap';"
		cat
		echo ";COMMIT;"
	} | psql -X -q -tA -F' ' -v ON_ERROR_STOP=1
}

# What the live database holds, in the dump's snapshot, written into the
# manifest. This is the independent number the dump is checked against; a
# dump that is asked how many tables it should have contains its own answer.
in_snap <<'SQL' > backup/schemas.txt

	SELECT schemaname, COUNT(*)
	  FROM pg_tables WHERE schemaname IN ('$SCHEMA','site')
	 GROUP BY schemaname
	 UNION ALL
	SELECT v.s, 0 FROM (VALUES ('$SCHEMA'),('site')) v(s)
	 WHERE NOT EXISTS (SELECT 1 FROM pg_tables WHERE schemaname = v.s)
	 ORDER BY 1
SQL

pg_dump -Fc -Z6 --snapshot="\$snap" --schema=$SCHEMA --schema=site "\$PGDATABASE" > backup/eqldb.dump
echo "    dumped \$(stat -c%s backup/eqldb.dump) bytes"

# The other database on this box, which is not PostgreSQL and was in no
# backup at all until 5 September.
#
# \`uploads/state.sqlite\` holds what the server knows and nothing else does:
# which logs and screenshots arrived, from whom, at what length and digest --
# the rows that decide whether the next upload of a log is an append or a new
# file -- and every contributor token, as a digest. It is deliberately not in
# the \`site\` schema so that a deploy cannot destroy it, which also means the
# \`site\` dump above does not carry it.
#
# \`VACUUM INTO\`, never a copy. The database file was three days old when this
# was written and the write-ahead log beside it was 4.1 MB: \`cp\` would have
# taken a consistent database from Wednesday and silently left out every
# upload, every screenshot and the token issued that evening. \`VACUUM INTO\`
# reads through the WAL and writes one settled file, with no checkpoint of the
# live database and no lock a running server would notice.
rm -f backup/state.sqlite
if [ -f "$DEPLOY_DIR/uploads/state.sqlite" ]; then
	sqlite3 "$DEPLOY_DIR/uploads/state.sqlite" \
		"VACUUM INTO 'backup/state.sqlite'" ||
		{ echo "pg-backup: the upload records could not be copied" >&2; exit 1; }
	# Counted here, restated in the manifest, and read back on the far side.
	# A file that arrives is not a file that holds anything.
	#
	# \`uploaded_bundles\`, not \`bundles\` (EQLDB-313): production's file still
	# holds an empty \`bundles\` left by the old Store schema, so the count was
	# always 0 against 0 and no bundle record was ever compared. And a missing
	# table is a failure, not a \`skip\` the far side then ignores.
	for t in uploaded_logs uploaded_shots contributor_tokens uploaded_bundles; do
		n=\$(sqlite3 backup/state.sqlite "SELECT COUNT(*) FROM \$t" 2>/dev/null) || {
			echo "pg-backup: the upload records have no \$t table" >&2
			exit 1
		}
		echo "sqlite \$t \$n"
	done > backup/state.txt
	echo "    upload records: \$(stat -c%s backup/state.sqlite) bytes, \$(wc -l < backup/state.txt) table(s) counted"
else
	echo "    note: no uploads/state.sqlite on this server, so none was taken"
	: > backup/state.txt
fi

# Read the archive back, here, where pg_restore is.
#
# \`pg_restore -l\` parses the header and the whole table of contents, so a
# truncated or corrupt dump fails at this line rather than on the day it is
# needed. What it cannot say is whether the dump is *complete*, which is what
# the comparison below is for: the live table count was taken before the dump
# and this is the dump's own answer to the same question.
toc=\$(pg_restore -l backup/eqldb.dump) || {
	echo "pg-backup: the dump does not parse as an archive." >&2
	exit 1
}

covered=0
short=0
: > backup/covered.txt
while read -r s_name s_live; do
	[ -n "\$s_name" ] || continue
	s_in=\$(printf '%s\n' "\$toc" | grep -c "TABLE DATA \$s_name " || true)
	covered=\$((covered + 1))
	printf '%s %s %s\n' "\$s_name" "\$s_live" "\$s_in" >> backup/covered.txt
	if [ "\$s_in" -lt "\$s_live" ]; then
		echo "pg-backup: \$s_name holds \$s_live table(s) live and \$s_in in the dump." >&2
		short=\$((short + 1))
	fi
done < backup/schemas.txt

# A comparison over zero schemas exits 0 and means nothing. Same refusal the
# publish gate makes about "0 table(s) identical; 0 differ".
if [ "\$covered" = 0 ]; then
	echo "pg-backup: nothing was compared. That is not a pass, it is a check" >&2
	echo "           that did not run." >&2
	exit 1
fi
[ "\$short" = 0 ] || exit 1
echo "    \$covered schema(s) compared against the live table count; 0 short"

{
	echo "eqldb postgres backup $stamp"
	echo "taken from \$PGHOST/\$PGDATABASE as \$(psql -tAc 'select current_user')"
	echo "server \$(psql -tAc 'show server_version')"
	echo "size \$(stat -c%s backup/eqldb.dump) bytes"
	echo "sha256 \$(sha256sum backup/eqldb.dump | cut -d' ' -f1)"
	if [ -f backup/state.sqlite ]; then
		echo "state_size \$(stat -c%s backup/state.sqlite) bytes"
		echo "state_sha256 \$(sha256sum backup/state.sqlite | cut -d' ' -f1)"
	fi
	echo
	cat backup/state.txt
	echo
	echo "# schema, tables live when this was taken, tables in the dump"
	sed 's/^/covered /' backup/covered.txt
	echo
	# Counted, not estimated. \`reltuples\` is the planner's guess and it is
	# -1 for any table that has never been analysed -- which every table in
	# a freshly promoted schema is, and which every table in 'site' will be
	# on the day it holds its first account. A manifest exists to be read a
	# year later by somebody deciding whether to trust the file; "-1" is
	# worse there than a number that cost 200ms.
	in_snap <<'SQL' | sed 's/^/rows /'
		SELECT n.nspname || '.' || c.relname,
		       (xpath('/row/c/text()',
		              query_to_xml(format('select count(*) as c from %I.%I',
		                                  n.nspname, c.relname),
		                           false, true, '')))[1]::text::bigint
		  FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
		 WHERE c.relkind = 'r' AND n.nspname IN ('$SCHEMA','site')
		 ORDER BY 1
SQL
} > backup/MANIFEST.txt
rm -f backup/schemas.txt backup/covered.txt backup/state.txt

# Every count is in. Let the snapshot go.
echo "COMMIT;" >&3
exec 3>&-
wait \$snap_pid
rm -f backup/snap.in backup/snap.out

trap 'rm -f backup/backup.env backup/schemas.txt backup/covered.txt backup/state.txt' EXIT
EOF

mkdir -p "$dest"
rsync -az "$DEPLOY_HOST:$DEPLOY_DIR/backup/eqldb.dump" "$dest/eqldb.dump"
rsync -az "$DEPLOY_HOST:$DEPLOY_DIR/backup/MANIFEST.txt" "$dest/MANIFEST.txt"
if ssh -n "$DEPLOY_HOST" "test -f $DEPLOY_DIR/backup/state.sqlite"; then
	rsync -az "$DEPLOY_HOST:$DEPLOY_DIR/backup/state.sqlite" "$dest/state.sqlite"
fi

# Read back rather than trusted. rsync reports what it did, not what arrived.
remote_bytes=$(ssh -n "$DEPLOY_HOST" "stat -c%s $DEPLOY_DIR/backup/eqldb.dump")
local_bytes=$(stat -c%s "$dest/eqldb.dump")
[ "$remote_bytes" = "$local_bytes" ] ||
	die "the dump is $remote_bytes bytes there and $local_bytes here"
say "$local_bytes bytes, matching the server"

# The copy on the droplet is not a backup: it is on the same disk as the
# database it came from. Removed once this machine has it and has checked it.
ssh -n "$DEPLOY_HOST" "rm -f $DEPLOY_DIR/backup/eqldb.dump $DEPLOY_DIR/backup/state.sqlite $DEPLOY_DIR/backup/MANIFEST.txt"

check_local "$dest"

# ---------------------------------------------------------------- rotate ---
mapfile -t all < <(list_backups)
if [ "${#all[@]}" -gt "$PG_BACKUP_KEEP" ]; then
	drop=$(( ${#all[@]} - PG_BACKUP_KEEP ))
	for d in "${all[@]:0:$drop}"; do
		say "removing $d"
		rm -rf "$d"
	done
fi

# ------------------------------------------------------------ second copy ---
if [ -n "${BACKUP_HOST:-}" ] && [ -n "${BACKUP_REMOTE_DIR:-}" ]; then
	say "copying to $BACKUP_HOST:$BACKUP_REMOTE_DIR/postgres"
	rsync -a --delete "$PG_BACKUP_DIR/" "$BACKUP_HOST:$BACKUP_REMOTE_DIR/postgres/" ||
		die "the second copy did not go to $BACKUP_HOST"

	# rsync exiting 0 says the transfer ran, not that the far end holds the
	# dump -- and `--delete` means a wrong source removes the copy rather than
	# leaving a stale one. So the far end is read back, by the same digest
	# check_local just ran, against the same manifest. A count of files would
	# pass on a truncated dump; a digest is the thing rather than a proxy.
	local_sha=$(manifest_says "$dest" sha256)
	remote_sha=$(ssh -n "$BACKUP_HOST" \
		"sha256sum '$BACKUP_REMOTE_DIR/postgres/$stamp/eqldb.dump' 2>/dev/null | cut -d' ' -f1" \
		|| true)
	[ -n "$remote_sha" ] ||
		die "$BACKUP_HOST holds no eqldb.dump under postgres/$stamp.
       The copy did not arrive, whatever rsync reported."
	[ "$local_sha" = "$remote_sha" ] ||
		die "$BACKUP_HOST holds a different file than the one verified here
       here   $local_sha
       there  $remote_sha"
	say "$BACKUP_HOST: digest matches under postgres/$stamp"
else
	echo "    note: no BACKUP_HOST set, so this is one machine's copy. A disk"
	echo "          is not a second machine."
fi

echo "==> $dest"
echo "    verified by reading the dump's table of contents against what the"
echo "    live database held when it was taken, not by exit code."
