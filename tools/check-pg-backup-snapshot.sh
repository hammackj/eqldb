#!/usr/bin/env bash
# Take a real backup with deploy/pg-backup.sh while rows are being inserted,
# and check that the manifest counts the rows the dump holds (EQLDB-289).
#
# Not part of tools/test.sh: it needs eqldb-dev. It runs against the test
# database deploy/deploy.pgtest.env names (EQLDB_PG_TEST), on RESTORE_HOST,
# in a schema of its own that it creates and drops. Production is not touched
# and the second backup copy (BACKUP_HOST) is switched off for the run.
#
#   tools/check-pg-backup-snapshot.sh [path/to/pg-backup.sh]
#
# Given the script from before the fix (`git show bfea63b:deploy/pg-backup.sh`)
# it fails: the manifest counted rows committed after the dump.
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
SCRIPT=${1:-$REPO/deploy/pg-backup.sh}
set -a
. "$REPO/deploy/deploy.pgtest.env"
set +a
: "${RESTORE_HOST:?}" "${EQLDB_PG_TEST:?}"

work=$(mktemp -d -t eqldb-pgbk-check-XXXXXX)
chmod 700 "$work"
inserter=
cleanup() {
	[ -n "$inserter" ] && kill "$inserter" 2>/dev/null
	{ cat "$work/pg.env"; echo 'PGOPTIONS="-c client_min_messages=warning" psql -X -q -c "DROP SCHEMA IF EXISTS pgbk_check CASCADE"'; } |
		ssh "$RESTORE_HOST" bash -s 2>/dev/null || true
	ssh -n "$RESTORE_HOST" "rm -rf /tmp/eqldb-pgbk-check /tmp/eqldb-pgbk-check.dump" || true
	rm -rf "$work"
}
trap cleanup EXIT

# PG* variables, sent on stdin: the password reaches no argv on either side.
python3 - >"$work/pg.env" <<'PY'
import os, shlex, urllib.parse as u
p = u.urlparse(os.environ["EQLDB_PG_TEST"])
for k, v in (("PGHOST", p.hostname), ("PGPORT", p.port or 5432),
             ("PGUSER", u.unquote(p.username or "")),
             ("PGPASSWORD", u.unquote(p.password or "")),
             ("PGDATABASE", p.path.lstrip("/"))):
    print(f"export {k}={shlex.quote(str(v))}")
PY
cat >"$work/bk.env" <<EOF
DEPLOY_HOST=$RESTORE_HOST
DEPLOY_DIR=/tmp/eqldb-pgbk-check
DEPLOY_PG_SCHEMA=pgbk_check
DEPLOY_BACKUP_DB='$EQLDB_PG_TEST'
EOF

{ cat "$work/pg.env"; cat <<'EOF'
PGOPTIONS='-c client_min_messages=warning' psql -X -q -v ON_ERROR_STOP=1 -c "DROP SCHEMA IF EXISTS pgbk_check CASCADE;
  CREATE SCHEMA pgbk_check;
  CREATE TABLE pgbk_check.ticks (id serial PRIMARY KEY);
  INSERT INTO pgbk_check.ticks DEFAULT VALUES;"
EOF
} | ssh "$RESTORE_HOST" bash -s

# A steady stream of commits for the whole backup, one every ~5 ms.
{ cat "$work/pg.env"; cat <<'EOF'
for i in $(seq 6000); do
	echo "INSERT INTO pgbk_check.ticks DEFAULT VALUES; SELECT pg_sleep(0.005);"
done | psql -X -q -o /dev/null
EOF
} | ssh "$RESTORE_HOST" bash -s &
inserter=$!
sleep 1

env -u BACKUP_HOST -u BACKUP_REMOTE_DIR PG_BACKUP_DIR="$work/backups" \
	bash "$SCRIPT" --env "$work/bk.env" >"$work/backup.log" 2>&1 || {
	cat "$work/backup.log" >&2
	echo "check-pg-backup-snapshot: the backup itself failed" >&2
	exit 1
}
kill "$inserter" 2>/dev/null || true
inserter=

dir=$(ls -d "$work"/backups/*/ | head -1)
want=$(awk '$1 == "rows" && $2 == "pgbk_check.ticks" {print $3}' "$dir/MANIFEST.txt")
scp -q "$dir/eqldb.dump" "$RESTORE_HOST:/tmp/eqldb-pgbk-check.dump"
have=$(ssh -n "$RESTORE_HOST" \
	"pg_restore -a -n pgbk_check -t ticks -f - /tmp/eqldb-pgbk-check.dump" |
	awk '/^COPY /{c=1; next} /^\\\./{c=0} c' | wc -l)

if [ -z "$want" ] || [ "$want" != "$have" ]; then
	echo "check-pg-backup-snapshot: the manifest says ${want:-nothing} rows in" >&2
	echo "    pgbk_check.ticks and the dump holds $have" >&2
	exit 1
fi
echo "    pg-backup snapshot: manifest and dump agree on $have rows taken under concurrent inserts"
