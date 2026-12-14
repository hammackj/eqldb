#!/usr/bin/env bash
# The half of deploy/pg-copy.sh that runs beside a database.
#
# Shipped by pg-copy.sh into a per-run $DEPLOY_DIR/eqldb-pgcopy-XXXXXX/ with a 0600 env file, run,
# and removed. Nothing here is meant to be run by hand; it is a file rather
# than a heredoc so the script that runs on the server is the script in the
# repository, and so none of it needs escaping twice.
#
#   pg-copy-remote.sh export SCHEMA          write out/, MANIFEST and copy.tgz
#   pg-copy-remote.sh load SCHEMA [flags]    build SCHEMA_next, fill, verify,
#                                            compare, and promote
#
# load flags:
#   --no-promote     stop after the comparisons; SCHEMA_next is left built
#   --allow-shrink   promote a copy with fewer rows than the live schema
#
# Credentials arrive as PG* variables (the connection the COPY uses) and, for
# load, EQLDB_DATABASE (the importer, for --pg-build and --pg-promote) and
# EQLDB_WEB_DB (the site, for --promote-content). Never on a command line:
# /proc/<pid>/cmdline is 0444.
set -euo pipefail

cd "$(dirname "$0")"
here=$(pwd)
mode=${1:?export or load}
schema=${2:?a schema}
shift 2
case "$schema" in
*[!a-z0-9_]* | "") echo "pg-copy: $schema is not a schema name" >&2; exit 1 ;;
esac

promote=1
allow_shrink=0
for a in "$@"; do
	case "$a" in
	--no-promote) promote=0 ;;
	--allow-shrink) allow_shrink=1 ;;
	*) echo "pg-copy: unknown flag $a" >&2; exit 1 ;;
	esac
done

# stdin closed, so a psql inside a `while read` loop cannot eat the loop's input.
q() { psql -X -tA -q -v ON_ERROR_STOP=1 "$@" </dev/null; }

# The tables whose rows belong to the box they are on, and so never travel.
#
# The server's own state: how far each log has been read, and what each
# bundle it ingested asserted. The upload tokens and records were here too
# until the 2026-09-23 schema step dropped them; they live in state.sqlite
# (uploads::state), and a copy carried from another box was at best noise and
# at worst a token digest where it did not belong -- which is how `corwin`'s
# rode up to production until 4 Sep.
#
# And what never leaves a private box: the character profile tables. By rule
# rather than listed: six fight tables arrived on 11 Sep 2026 in one
# afternoon, and the list the old loader kept left them with no DELETE
# anywhere (the fights themselves were removed on 13 Nov, EQLDB-192).
# tools/check-deploy-scripts.py reads the schema for any table that mentions a
# character and fails if this pattern misses it.
#
# On load these are carried from the target's own live schema into the new
# one, so a copy neither empties them nor fills them from somewhere else.
local_to_this_box() {
	case "$1" in
	log_progress | observed) return 0 ;;
	character_*) return 0 ;;
	*) return 1 ;;
	esac
}

# And one table that is neither carried nor kept: which schema steps a schema
# has had. `--pg-build` fills it with every step this build knows, because
# schema.pg.sql already carries them all, so the new schema's own record is
# the true one and the source's would collide with it.
built_by_this_box() { [ "$1" = schema_migrations ]; }

tables_of() {
	q -c "SELECT table_name FROM information_schema.tables
	       WHERE table_schema = '$1' AND table_type = 'BASE TABLE' ORDER BY 1"
}

columns_of() { # schema table -> "a","b",... in table order
	q -c "SELECT string_agg(quote_ident(column_name), ',' ORDER BY ordinal_position)
	        FROM information_schema.columns
	       WHERE table_schema = '$1' AND table_name = '$2'"
}

sorted_cols() { tr ',' '\n' | sort | tr '\n' ','; }

# The digest of a table's rows as a set with repeats, not as a sequence.
#
# Sorted first, bytewise. The first version hashed the file as written and
# expected the table to read back in the order it was loaded, on the argument
# that a fresh heap filled by one COPY is scanned in that order. It is not:
# PostgreSQL extends a relation several pages at a time (16 and later), and a
# row that does not fit the current page can land on one past a later row's.
# Fifteen of 68 tables came back with every row present and the digest
# different. The rows are the claim; their order was never part of it.
rows_digest() { LC_ALL=C sort "$1" | sha256sum | cut -d' ' -f1; }

# ------------------------------------------------------------------ export
if [ "$mode" = export ]; then
	rm -rf out copy.tgz
	mkdir out
	: >out/MANIFEST
	script=$(mktemp)
	trap 'rm -f "$script"' EXIT
	# One session, one snapshot. Every table is read inside a single
	# REPEATABLE READ transaction, so the copy is of one moment even if an
	# ingest lands half way through -- the thing VACUUM INTO was for.
	echo "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;" >"$script"
	n=0
	for t in $(tables_of "$schema"); do
		if local_to_this_box "$t"; then
			echo "    stays here: $t"
			continue
		fi
		built_by_this_box "$t" && continue
		cols=$(columns_of "$schema" "$t")
		printf '%s\t%s\n' "$t" "$cols" >>out/MANIFEST
		echo "\\copy $schema.\"$t\" ($cols) TO 'out/$t.copy'" >>"$script"
		n=$((n + 1))
	done
	echo "COMMIT;" >>"$script"
	q -f "$script" >/dev/null
	# Rows and digest after the fact, from the files themselves. Text COPY
	# escapes a newline inside a value as \n, so one line is one row.
	: >out/MANIFEST.full
	while IFS=$'\t' read -r t cols; do
		rows=$(wc -l <"out/$t.copy")
		sum=$(rows_digest "out/$t.copy")
		printf '%s\t%s\t%s\t%s\n' "$t" "$cols" "$rows" "$sum" >>out/MANIFEST.full
	done <out/MANIFEST
	mv out/MANIFEST.full out/MANIFEST
	server=$(q -c "SHOW server_version")
	printf 'schema\t%s\nserver\t%s\ntaken\t%s\n' "$schema" "$server" "$(date -u +%FT%TZ)" >out/SOURCE
	tar -czf copy.tgz out
	rm -rf out
	echo "    $n table(s) written from $schema on PostgreSQL $server, $(du -h copy.tgz | cut -f1) compressed"
	exit 0
fi

[ "$mode" = load ] || { echo "pg-copy: $mode is neither export nor load" >&2; exit 1; }

# -------------------------------------------------------------------- load
next="${schema}_next"
cd "$here/.."
[ -x bin/eqldb-ingest ] || { echo "pg-copy: no bin/eqldb-ingest here" >&2; exit 1; }
[ -x bin/eqldb-web ] || { echo "pg-copy: no bin/eqldb-web here" >&2; exit 1; }
cd "$here"
rm -rf out back counts.next
tar -xzf copy.tgz
[ -s out/MANIFEST ] || { echo "pg-copy: the copy has no manifest" >&2; exit 1; }
echo "    from $(awk -F'\t' '$1=="schema"{s=$2} $1=="server"{v=$2} $1=="taken"{t=$2} END{print s " on PostgreSQL " v ", taken " t}' out/SOURCE)"
echo "    into $next on PostgreSQL $(q -c 'SHOW server_version')"

# Read a comparison's verdict and refuse anything that is not an unambiguous
# pass -- the rule rebuild.sh's gate() has kept since 3 Sep: a comparison over
# zero tables is a check that did not run, not a check that passed.
verdict() { # compared bad what
	if [ "$1" -lt 1 ]; then
		echo "pg-copy: the $3 compared nothing. That is not a pass." >&2
		return 1
	fi
	echo "    $3: $(($1 - $2)) of $1 table(s) agree; $2 do not"
	[ "$2" = 0 ]
}

# The fence (EQLDB-294). Everything from here to the promote reads the live
# schema's own rows and then replaces that schema, so a bundle the worker
# ingested in between would land in the schema being replaced and still be
# marked ingested. Every `eqldb-ingest` that writes takes this advisory lock
# shared (eqldb_core::pg::REBUILD_FENCE, the same number); this session takes
# it exclusively, waiting for any ingest already running, and holds it until
# the script exits. An ingest that tries meanwhile is refused and stays
# waiting for the next worker run.
REBUILD_FENCE=4542514044434294
coproc FENCE { psql -X -tA -q -v ON_ERROR_STOP=1; }
echo "SELECT 'fenced:' || pg_advisory_lock($REBUILD_FENCE)::text;" >&"${FENCE[1]}"
echo "    waiting for any ingest that is running to finish"
fenced=""
read -r -t 900 fenced <&"${FENCE[0]}" || true
case "$fenced" in
fenced:*) echo "    fenced: no ingest can write $schema until this finishes" ;;
*)
	echo "pg-copy: could not take the rebuild fence in 15 minutes; an ingest is" >&2
	echo "         still running. Nothing was changed." >&2
	exit 1
	;;
esac

echo "    building $next"
(cd .. && ./bin/eqldb-ingest --pg-build "$next" --grant-read eqldb_web) >/dev/null

# The new schema gets the readers the live one has. `--pg-build` grants USAGE
# to the site's role and to nobody else, so until 23 Sep a promote would have
# left `eqldb_backup` locked out of the whole schema: the nightly dump refuses
# a table it cannot read, and it would then have refused all of them, every
# night, from a box that looked healthy.
#
# And SELECT on every table and sequence, granted here rather than left to
# the importer's default privileges, which cover tables and not sequences:
# the rehearsal on 23 Sep promoted a schema whose `character_snapshots_id_seq`
# the backup could not read, and the next dump refused. Every role that reads
# the live schema reads all of it, so the new one is granted all of it.
readers=$(q -c "SELECT DISTINCT a.grantee::regrole
                  FROM pg_namespace n, aclexplode(n.nspacl) a
                 WHERE n.nspname = '$schema' AND a.privilege_type = 'USAGE'
                   AND a.grantee <> n.nspowner AND a.grantee <> 0")
for r in $readers; do
	q -c "GRANT USAGE ON SCHEMA $next TO $r;
	      GRANT SELECT ON ALL TABLES IN SCHEMA $next TO $r;
	      GRANT SELECT ON ALL SEQUENCES IN SCHEMA $next TO $r" >/dev/null
done
# And each can read every table in it, asked now rather than learned from the
# first dump after the promote.
unreadable=0
for r in $readers; do
	n=$(q -c "SELECT count(*) FROM pg_class c JOIN pg_namespace s ON s.oid = c.relnamespace
	           WHERE s.nspname = '$next' AND c.relkind IN ('r', 'S')
	             AND NOT CASE c.relkind WHEN 'S' THEN has_sequence_privilege('$r', c.oid, 'SELECT')
	                                    ELSE has_table_privilege('$r', c.oid, 'SELECT') END")
	if [ "$n" != 0 ]; then
		echo "  UNREADABLE $n table(s) or sequence(s) in $next by $r, which reads $schema" >&2
		unreadable=$((unreadable + 1))
	fi
done
if [ "$unreadable" != 0 ]; then
	echo "pg-copy: $next would lock out a role that reads $schema today, after" >&2
	echo "         granting it every table and sequence. Nothing was loaded." >&2
	exit 1
fi
echo "    readers carried from $schema:$(printf ' %s' $readers)"

# The two schemas have to be the same shape before anything is loaded. The
# column *set* is compared rather than the order: the COPY names its columns
# on both sides, so a box whose table grew a column by `ALTER TABLE ... ADD`
# (last) loads into one built with it in the middle.
bad=0
declare -A manifest_cols
while IFS=$'\t' read -r t cols rows sum; do
	manifest_cols[$t]=$cols
done <out/MANIFEST
for t in $(tables_of "$next"); do
	if local_to_this_box "$t" || built_by_this_box "$t"; then continue; fi
	if [ -z "${manifest_cols[$t]:-}" ]; then
		echo "  MISSING $t: $next has it and the copy does not" >&2
		bad=$((bad + 1))
	fi
done
while IFS=$'\t' read -r t cols rows sum; do
	have=$(columns_of "$next" "$t")
	if [ -z "$have" ]; then
		echo "  EXTRA   $t: the copy has it and $next does not" >&2
		bad=$((bad + 1))
	elif [ "$(printf '%s' "$have" | sorted_cols)" != "$(printf '%s' "$cols" | sorted_cols)" ]; then
		echo "  COLUMNS $t: copy ($cols) vs $next ($have)" >&2
		bad=$((bad + 1))
	fi
done <out/MANIFEST
if [ "$bad" != 0 ]; then
	echo "pg-copy: the copy and the schema this box builds do not match, so" >&2
	echo "         nothing was loaded. Either the two boxes run different builds" >&2
	echo "         or one has had a schema step the other has not: run" >&2
	echo "         deploy/worker.sh --migrate --dry-run against each." >&2
	exit 1
fi

# The load, and this box's own rows for the tables that stay put, in one
# transaction.
script=$(mktemp)
trap 'rm -f "$script"' EXIT
{
	echo "BEGIN;"
	while IFS=$'\t' read -r t cols rows sum; do
		echo "\\copy $next.\"$t\" ($cols) FROM 'out/$t.copy'"
	done <out/MANIFEST
	live_tables=" $(tables_of "$schema" | tr '\n' ' ') "
	for t in $(tables_of "$next"); do
		local_to_this_box "$t" || continue
		case "$live_tables" in *" $t "*) ;; *) continue ;; esac
		# The columns both have: a table this build added a column to keeps
		# its rows, with the new column at its default.
		cols=$(q -c "SELECT string_agg(quote_ident(n.column_name), ',' ORDER BY n.ordinal_position)
		               FROM information_schema.columns n
		               JOIN information_schema.columns l
		                 ON l.table_schema = '$schema' AND l.table_name = n.table_name
		                AND l.column_name = n.column_name
		              WHERE n.table_schema = '$next' AND n.table_name = '$t'")
		[ -n "$cols" ] || continue
		echo "INSERT INTO $next.\"$t\" ($cols) SELECT $cols FROM $schema.\"$t\";"
	done
	echo "COMMIT;"
} >"$script"
echo "    loading"
q -f "$script" >/dev/null
kept=""
for t in $(tables_of "$next"); do
	local_to_this_box "$t" || continue
	kept="$kept $t=$(q -c "SELECT count(*) FROM $next.\"$t\"")"
done
echo "    kept this box's own:${kept:- nothing}"

# Faithful? Each table read back out and compared with the file it was loaded
# from: the same rows in the same text, as a sorted digest (see rows_digest).
# That catches a NULL arriving as '' as surely as a lost row, and needs no
# per-type rules.
mkdir -p back
{
	echo "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;"
	while IFS=$'\t' read -r t cols rows sum; do
		echo "\\copy $next.\"$t\" ($cols) TO 'back/$t.copy'"
	done <out/MANIFEST
	echo "COMMIT;"
} >"$script"
q -f "$script" >/dev/null
compared=0
differ=0
while IFS=$'\t' read -r t cols rows sum; do
	compared=$((compared + 1))
	got=$(rows_digest "back/$t.copy")
	n=$(wc -l <"back/$t.copy")
	if [ "$got" != "$sum" ] || [ "$n" != "$rows" ]; then
		echo "  DIFFERS $t: $rows row(s) sent, $n read back" >&2
		differ=$((differ + 1))
	fi
done <out/MANIFEST
verdict "$compared" "$differ" "read-back" || {
	echo "pg-copy: $next is not what was sent. Not promoting; $schema is untouched." >&2
	exit 1
}

# What the site stated, laid into the new schema before it is compared.
#
# Recipes, raids, quests and NPC notes stated through the builders, accepted
# item readings, icon picks, marks and flags all have their source in `site`
# on this box, and `--promote-content` writes the copy into whichever schema
# it is pointed at. So they go into $next now, as the site's role, which
# --pg-build granted the overlay tables to.
#
# Before the shrink comparison because that is the only way it can be exact.
# The first version compared without the overlay and left out the site's rows
# by a list of tables and one contributor name, and the list was short: the
# rehearsal on production read 180 icon picks and an accepted reading's stat
# as rows the copy had lost. The overlay laid on both sides is nothing to
# leave out.
echo "    laying this box's overlay and marks into $next"
if ! (cd .. && EQLDB_DATABASE="$EQLDB_WEB_DB" EQLDB_PG_SCHEMA="$next" ./bin/eqldb-web --promote-content) | sed 's/^/    /'; then
	echo "pg-copy: the overlay could not be laid into $next, so it cannot be" >&2
	echo "         compared with $schema. Not promoting; $schema is untouched." >&2
	exit 1
fi

# Smaller than what this box serves now? The one comparison about content
# rather than the copy, and the one that would have stopped 3 Sep. Both sides
# carry the same overlay and the same local tables, so every table is
# compared whole.
compared=0
smaller=0
live_tables=" $(tables_of "$schema" | tr '\n' ' ') "
if [ "$live_tables" = "  " ]; then
	echo "    $schema holds no tables here: a first fill, nothing to compare"
else
	for t in $(tables_of "$next"); do
		case "$live_tables" in *" $t "*) ;; *) echo "    new here: $t"; continue ;; esac
		was=$(q -c "SELECT count(*) FROM $schema.\"$t\"")
		now=$(q -c "SELECT count(*) FROM $next.\"$t\"")
		compared=$((compared + 1))
		if [ "$now" -lt "$was" ]; then
			echo "  SMALLER $t: $was live, $now incoming" >&2
			smaller=$((smaller + 1))
		fi
	done
	# A table this build no longer has is a shrink by however many rows it
	# held. An empty one loses nothing -- the four upload tables EQLDB-179
	# took out of the schema were empty everywhere -- and is said, not
	# refused.
	for t in $live_tables; do
		case " $(tables_of "$next" | tr '\n' ' ') " in *" $t "*) ;; *)
			was=$(q -c "SELECT count(*) FROM $schema.\"$t\"")
			if [ "$was" = 0 ]; then
				echo "    gone here, and empty: $t"
				continue
			fi
			echo "  SMALLER $t: $was live, and the copy does not have it at all" >&2
			smaller=$((smaller + 1))
			compared=$((compared + 1))
		;; esac
	done
	if ! verdict "$compared" "$smaller" "shrink comparison against $schema"; then
		if [ "$allow_shrink" = 1 ]; then
			echo "    --allow-shrink: going on anyway"
		else
			echo "pg-copy: the copy is smaller than what this box serves, table by" >&2
			echo "         table as above -- what a build that lost a source looks" >&2
			echo "         like. $next is left built and $schema is untouched." >&2
			echo "         If the shrink is meant, run again with --allow-shrink." >&2
			exit 1
		fi
	fi
fi

# What the rename has to put in front of the site, counted now.
: >counts.next
for t in $(tables_of "$next"); do
	printf '%s\t%s\n' "$t" "$(q -c "SELECT count(*) FROM $next.\"$t\"")" >>counts.next
done

if [ "$promote" = 0 ]; then
	echo "    --no-promote: $next is built, loaded and verified beside $schema,"
	echo "    which is untouched. Drop it with: DROP SCHEMA $next CASCADE"
	exit 0
fi

echo "    promoting $next to $schema"
(cd .. && ./bin/eqldb-ingest --schema "$schema" --pg-promote "$next")

# Again, against the name the site reads: the one thing a rename can get
# wrong is which schema ends up in front.
compared=0
differ=0
while IFS=$'\t' read -r t rows; do
	compared=$((compared + 1))
	n=$(q -c "SELECT count(*) FROM $schema.\"$t\"")
	if [ "$n" != "$rows" ]; then
		echo "  DIFFERS $t: $rows in $next, $n in $schema" >&2
		differ=$((differ + 1))
	fi
done <counts.next
verdict "$compared" "$differ" "after the promote, $schema" || {
	echo "pg-copy: $schema is not what was just verified. Roll back now:" >&2
	echo "           ./bin/eqldb-ingest --schema $schema --pg-promote ${schema}_old" >&2
	exit 1
}

# Once more, for anything stated on the site in the minute since the first:
# a pick made while the copy loaded went into the schema this one replaced.
echo "    laying the overlay and the marks into $schema again"
if ! (cd .. && EQLDB_DATABASE="$EQLDB_WEB_DB" ./bin/eqldb-web --promote-content) >/dev/null; then
	echo "pg-copy: the second overlay pass failed. Nothing is lost -- it is all" >&2
	echo "         in the site schema -- but anything stated during the copy is" >&2
	echo "         missing from $schema until this succeeds:" >&2
	echo "           cd .. && ./bin/eqldb-web --promote-content" >&2
fi
rm -rf out back copy.tgz counts.next
echo "    done; the schema it replaced is ${schema}_old"
