#!/bin/sh
# Load the archived data in data/ into a PostgreSQL database.
#
#   PGHOST=... PGUSER=... PGDATABASE=... tools/archive-load.sh [--schema NAME] [--replace]
#
# The connection comes from libpq's own environment (PGHOST, PGPORT, PGUSER,
# PGDATABASE, and PGPASSWORD or ~/.pgpass), never from argv, where any account
# on the machine can read it.
#
# Builds the schema from crates/eqldb-core/schema.pg.sql in a schema called
# `game` (or --schema NAME), then loads every data/game/*.csv named in
# data/MANIFEST.json and checks each table's row count against the manifest.
# All of it is one transaction: a failure leaves the database as it was.
#
# An existing schema of that name is refused unless --replace is given, which
# drops it first.
#
# NULL is written as \N in data/, so an empty string and a NULL stay apart.
#
# data/site/ is not loaded. Those tables record what the editors released and
# wrote; the site already carries the result of them in game.published and in
# the quests, recipes and raids. They are there to be read.
#
# Then run the site on it:
#
#   EQLDB_DATABASE=postgresql://user:pass@host/db cargo run --release -p eqldb-web
#
# See README.md.
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
schema=game
replace=0
while [ $# -gt 0 ]; do
	case "$1" in
	--schema) schema=$2; shift 2 ;;
	--replace) replace=1; shift ;;
	-h|--help) sed -n '2,27p' "$0"; exit 0 ;;
	*) echo "archive-load: unknown argument $1" >&2; exit 2 ;;
	esac
done
case "$schema" in
*[!a-z0-9_]*|"") echo "archive-load: a schema name is lower-case letters, digits and _" >&2; exit 2 ;;
esac
command -v psql >/dev/null || { echo "archive-load: needs psql" >&2; exit 2; }
command -v python3 >/dev/null || { echo "archive-load: needs python3" >&2; exit 2; }

exists=$(psql -tAc "SELECT count(*) FROM pg_namespace WHERE nspname = '$schema'")
if [ "$exists" != 0 ] && [ "$replace" != 1 ]; then
	echo "archive-load: there is already a schema called $schema; pass --replace to drop it" >&2
	exit 1
fi

sql=$(mktemp)
trap 'rm -f "$sql"' EXIT
python3 - "$here" "$schema" "$replace" >"$sql" <<'PY'
import csv, gzip, json, sys
from pathlib import Path

root, schema, replace = Path(sys.argv[1]), sys.argv[2], sys.argv[3] == "1"
data = root / "data"
manifest = json.loads((data / "MANIFEST.json").read_text())["tables"]

def q(s):
    return "'" + s.replace("'", "''") + "'"

print("\\set ON_ERROR_STOP on")
print("BEGIN;")
print("CREATE EXTENSION IF NOT EXISTS pg_trgm;")
if replace:
    print(f"DROP SCHEMA IF EXISTS {schema} CASCADE;")
print(f"CREATE SCHEMA {schema};")
print(f"SET LOCAL search_path TO {schema}, public;")
print(f"\\i {root / 'crates' / 'eqldb-core' / 'schema.pg.sql'}")
print("CREATE TABLE IF NOT EXISTS schema_migrations (id TEXT PRIMARY KEY, applied_at BIGINT NOT NULL);")
for name, m in sorted(manifest.items()):
    sch, table = name.split(".")
    if sch != "game":
        continue
    path = data / m["file"]
    opener = gzip.open if path.suffix == ".gz" else open
    with opener(path, "rt", newline="", encoding="utf-8") as f:
        cols = next(csv.reader(f))
    collist = ", ".join('"' + c + '"' for c in cols)
    src = f"PROGRAM {q('gzip -dc ' + str(path))}" if path.suffix == ".gz" else q(str(path))
    print(f'\\copy {schema}."{table}" ({collist}) FROM {src} CSV HEADER NULL ' + "'\\N'")
    print(
        f"DO $$ BEGIN IF (SELECT count(*) FROM {schema}.\"{table}\") <> {m['rows']} THEN "
        f"RAISE EXCEPTION '{table}: row count is not {m['rows']}'; END IF; END $$;"
    )
print("COMMIT;")
for name in sorted(manifest):
    sch, table = name.split(".")
    if sch == "game":
        print(f'ANALYZE {schema}."{table}";')
PY

echo "==> loading data/ into schema $schema"
psql -q -f "$sql"
echo "==> loaded; $(psql -tAc "SELECT count(*) FROM information_schema.tables WHERE table_schema = '$schema'") tables in $schema"
