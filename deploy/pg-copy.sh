#!/usr/bin/env bash
# Copy one box's `game` schema onto another box, table by table, as COPY text.
#
# # Why this exists
#
# EQLDB-179 took SQLite out of the site database. The build is PostgreSQL on
# eqldb-dev now, and production is PostgreSQL, so a rebuild is one PostgreSQL
# schema copied onto another -- and the two are not the same major version:
# eqldb-dev is 17, production 16. A 17 `pg_dump` is not promised to restore
# into 16, and a 16 `pg_dump` refuses to read a 17 server. COPY's text format
# is the same on both, so that is what travels.
#
# The target builds its own empty `<schema>_next` with its own installed
# `eqldb-ingest --pg-build`, so the shape is the target build's and not the
# source's. Then, in order, each a gate:
#
#   shape      every table and column the copy carries, the new schema has
#   load       one transaction; the target's own server state and private
#              tables are carried from its live schema, not from the copy
#   read-back  each table read back out and compared to the file it was
#              loaded from: the same rows, in the same text
#   overlay    --promote-content lays the target's own `site` into the new
#              schema: stated content, accepted readings, icon picks, marks
#   shrink     smaller than what the target serves now, table by table and
#              overlay and all, is refused unless --allow-shrink says it is
#              meant
#   promote    a rename; then the counts again against the live name, and
#              the overlay once more for anything stated meanwhile
#   restart    the site recomputes what it learned at startup
#
# The copy passes through this workstation: the two boxes need not reach each
# other, and neither holds the other's credential.
#
# Usage:
#   deploy/pg-copy.sh --from ENV --to ENV            copy, verify, promote
#   deploy/pg-copy.sh --from ENV --to ENV --no-promote
#                                  everything up to the promote; the target's
#                                  live schema is untouched
#   deploy/pg-copy.sh --from ENV --to ENV --dry-run
#                                  export and describe; the target untouched
#   --allow-shrink                 promote a copy smaller than the target's
#
# deploy/rebuild.sh is this, from the build box to production.
set -euo pipefail

# Single-quote a value for a file a shell will source (EQLDB-325). POSIX
# quoting, not bash's %q, because \`ssh host ". ./file"\` runs the account's
# login shell. In-process, so a credential never reaches an argv.
shq() { printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"; }

cd "$(dirname "$0")/.."
# shellcheck disable=SC1091
. deploy/lib.sh

from_env=""
to_env=""
dry=0
promote=1
allow_shrink=0
while [ $# -gt 0 ]; do
	case "$1" in
	--from) shift; from_env=${1:?--from needs an env file} ;;
	--to) shift; to_env=${1:?--to needs an env file} ;;
	--dry-run) dry=1 ;;
	--no-promote) promote=0 ;;
	--allow-shrink) allow_shrink=1 ;;
	*) echo "pg-copy: unknown argument $1" >&2; exit 2 ;;
	esac
	shift
done
[ -n "$from_env" ] && [ -n "$to_env" ] || {
	echo "usage: deploy/pg-copy.sh --from ENV --to ENV [--no-promote|--dry-run] [--allow-shrink]" >&2
	exit 2
}

# One env file's settings under a prefix, without the other's leaking into
# it: load_env fills defaults with `:=`, so loading two in one shell would
# give the second the first's DEPLOY_DIR wherever it names none.
read_env() { # prefix file
	local vars
	vars=$(
		unset DEPLOY_HOST DEPLOY_DIR DEPLOY_DB DEPLOY_INGEST_DB DEPLOY_PG_SCHEMA DEPLOY_STATIC
		load_env "$2" >/dev/null
		for v in DEPLOY_HOST DEPLOY_DIR DEPLOY_DB DEPLOY_INGEST_DB DEPLOY_PG_SCHEMA DEPLOY_STATIC; do
			printf '%s_%s=%q\n' "$1" "$v" "${!v:-}"
		done
	)
	eval "$vars"
}
read_env FROM "$from_env"
read_env TO "$to_env"

if [ "$FROM_DEPLOY_HOST" = "$TO_DEPLOY_HOST" ] && [ "$FROM_DEPLOY_DIR" = "$TO_DEPLOY_DIR" ]; then
	echo "pg-copy: --from and --to are the same deployment ($TO_DEPLOY_HOST:$TO_DEPLOY_DIR)." >&2
	exit 1
fi
: "${TO_DEPLOY_INGEST_DB:?the --to env sets no DEPLOY_INGEST_DB: building and promoting a schema
   is the importer's, and DEPLOY_DB is the site's read-only role}"

echo "==> $FROM_DEPLOY_HOST ($FROM_DEPLOY_PG_SCHEMA)  ->  $TO_DEPLOY_HOST ($TO_DEPLOY_PG_SCHEMA)"

# PG* variables from a URL, written by python reading the URL out of its
# environment -- never argv, on either machine.
pg_env() { # url
	EQLDB_URL="$1" python3 -c '
import os, shlex, urllib.parse as u
p = u.urlparse(os.environ["EQLDB_URL"])
print("PGHOST=" + shlex.quote(str((p.hostname or "127.0.0.1"))))
print("PGPORT=" + shlex.quote(str((p.port or 5432))))
print("PGUSER=" + shlex.quote(str(u.unquote(p.username or ""))))
print("PGPASSWORD=" + shlex.quote(str(u.unquote(p.password or ""))))
print("PGDATABASE=%s" % (p.path.lstrip("/") or "eqldb"))'
}

work=$(mktemp -d -t eqldb-pgcopy-XXXXXX)
# One remote directory per run, named after this run's own local one, so two
# copies at once cannot delete each other's manifest, credential or COPY
# files, and the cleanup removes only what this run made (EQLDB-326).
run=${work##*/}
from_dir="$FROM_DEPLOY_DIR/$run"
to_dir="$TO_DEPLOY_DIR/$run"
cleanup() {
	rm -rf "$work"
	ssh -n "$FROM_DEPLOY_HOST" "rm -rf $from_dir" 2>/dev/null || true
	[ "$dry" = 1 ] || ssh -n "$TO_DEPLOY_HOST" "rm -rf $to_dir" 2>/dev/null || true
}
trap cleanup EXIT

# ------------------------------------------------ what the target runs
#
# The target's installed eqldb-ingest builds the new schema, and
# schema.pg.sql is compiled into it. So it has to be this build, or the copy
# is checked against a shape nobody has reviewed. Same check rebuild.sh made.
if [ "$dry" = 0 ]; then
	DEPLOY_STATIC=${TO_DEPLOY_STATIC:-1}
	build_binaries >/dev/null
	here_sum=$(sha256sum "$ingest_bin" | cut -d' ' -f1)
	there_sum=$(ssh -n "$TO_DEPLOY_HOST" "sha256sum $TO_DEPLOY_DIR/bin/eqldb-ingest 2>/dev/null | cut -d' ' -f1" || true)
	if [ "$here_sum" != "$there_sum" ]; then
		echo "pg-copy: $TO_DEPLOY_HOST runs a different eqldb-ingest from this build," >&2
		echo "         and that binary decides the schema the copy goes into." >&2
		echo "         Run deploy/deploy.sh --env $to_env first." >&2
		exit 1
	fi
	pending=$(ssh -n "$TO_DEPLOY_HOST" "ls $TO_DEPLOY_DIR/bin/*.new 2>/dev/null" || true)
	[ -z "$pending" ] || {
		echo "pg-copy: $TO_DEPLOY_HOST has binaries a deploy never moved into place:" >&2
		printf '           %s\n' $pending >&2
		exit 1
	}
	echo "    $TO_DEPLOY_HOST runs this build"
fi

# ----------------------------------------------------------------- export
echo "==> exporting from $FROM_DEPLOY_HOST"
pg_env "$FROM_DEPLOY_DB" >"$work/from.env"
chmod 600 "$work/from.env"
ssh -n "$FROM_DEPLOY_HOST" "mkdir -m 700 $from_dir"
rsync -az --chmod=F600 "$work/from.env" "$FROM_DEPLOY_HOST:$from_dir/pgcopy.env"
rsync -az --chmod=F700 deploy/pg-copy-remote.sh "$FROM_DEPLOY_HOST:$from_dir/"
ssh -n "$FROM_DEPLOY_HOST" "cd $from_dir && set -a && . ./pgcopy.env && set +a && rm -f pgcopy.env && ./pg-copy-remote.sh export $FROM_DEPLOY_PG_SCHEMA"
rsync -a "$FROM_DEPLOY_HOST:$from_dir/copy.tgz" "$work/"
ssh -n "$FROM_DEPLOY_HOST" "rm -rf $from_dir"

if [ "$dry" = 1 ]; then
	tar -xzf "$work/copy.tgz" -C "$work"
	echo
	echo "--dry-run: $(wc -l <"$work/out/MANIFEST") table(s), $(awk -F'\t' '{n+=$3} END{print n}' "$work/out/MANIFEST") row(s):"
	awk -F'\t' '{printf "    %-28s %10d\n", $1, $3}' "$work/out/MANIFEST"
	echo "           $TO_DEPLOY_HOST was not touched."
	exit 0
fi

# ------------------------------------------------------------------- load
echo "==> loading into $TO_DEPLOY_HOST"
{
	pg_env "$TO_DEPLOY_INGEST_DB"
	printf 'EQLDB_DATABASE=%s\n' "$(shq "$TO_DEPLOY_INGEST_DB")"
	printf 'EQLDB_PG_SCHEMA=%s\n' "$(shq "$TO_DEPLOY_PG_SCHEMA")"
	printf 'EQLDB_WEB_DB=%s\n' "$(shq "$TO_DEPLOY_DB")"
} >"$work/to.env"
chmod 600 "$work/to.env"
flags=""
[ "$promote" = 0 ] && flags="$flags --no-promote"
[ "$allow_shrink" = 1 ] && flags="$flags --allow-shrink"
ssh -n "$TO_DEPLOY_HOST" "mkdir -m 700 $to_dir"
rsync -az --chmod=F600 "$work/to.env" "$TO_DEPLOY_HOST:$to_dir/pgcopy.env"
rsync -a --chmod=F700 deploy/pg-copy-remote.sh "$TO_DEPLOY_HOST:$to_dir/"
rsync -a --chmod=F600 "$work/copy.tgz" "$TO_DEPLOY_HOST:$to_dir/"
# Every load builds the one ${schema}_next, so only one may run on a target
# at a time. The lock is fd 9 of the remote shell, inherited by the load and
# released when it exits however it exits; a second load is refused, not
# queued, because it would only rebuild what the first is promoting.
rc=0
ssh -n "$TO_DEPLOY_HOST" "exec 9>$TO_DEPLOY_DIR/pgcopy.lock && { flock -n 9 || exit 75; } && cd $to_dir && set -a && . ./pgcopy.env && set +a && rm -f pgcopy.env && ./pg-copy-remote.sh load $TO_DEPLOY_PG_SCHEMA$flags" || rc=$?
if [ "$rc" = 75 ]; then
	echo "pg-copy: another copy is loading into $TO_DEPLOY_HOST ($TO_DEPLOY_DIR/pgcopy.lock);" >&2
	echo "         wait for it to finish rather than build ${TO_DEPLOY_PG_SCHEMA}_next under it." >&2
	exit 1
fi
[ "$rc" = 0 ] || exit "$rc"

if [ "$promote" = 1 ]; then
	# Not optional. Queries follow a rename, but what eqldb-web learned at
	# startup -- the slug index, the released set, the level cap -- does not.
	ssh -n "$TO_DEPLOY_HOST" "systemctl --user restart eqldb"
	echo "==> $TO_DEPLOY_HOST restarted; it serves the copy"
fi
