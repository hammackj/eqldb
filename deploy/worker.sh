#!/bin/sh
# Ingest data on the server, beside the database, without a publish.
#
# Bundles, the client's tables, schema steps: each is shipped here and
# ingested where the database is, because the ingest is one round trip per
# row, and 8.2 ms of LAN each makes a bundle take minutes for work that takes
# 0.86 s beside the database.
#
# Until 12 Nov 2026 the bare form also parsed uploaded logs. `POST /api/logs`
# was removed (EQLDB-259 to 265), so the bare form now refuses: pass
# --bundles, --bundle FILE, --client or --migrate.
#
# # Why this is a script and not a timer
#
# It ingests contributor data into the live database. That is a decision, and
# hammackj's is that third-party uploads do not insert themselves yet, so
# there is no unit and no timer on the server -- only this, run by a person.
#
# A posted bundle also passes the review gate in `site` before it is
# ingested; see eqldb-worker. Nothing on the server runs the worker.
#
# # Why the credential travels per run
#
# The worker writes to `game`, and the only credential standing on the server
# is `eqldb.db.env` -- the site's, which is read-only and gets `permission
# denied for table logs` about four minutes into a run. The importer's role is
# `DEPLOY_INGEST_DB`, and it lives on this workstation.
#
# It is sent as a 0600 file for the length of one run and removed by a trap,
# which is what `deploy.sh --publish` does with the same URL and for the same
# reason: leaving a standing write credential on the server would mean anything
# that reaches that account can write the database, where today it can only
# read it. Never on a command line -- /proc/<pid>/cmdline is 0444, on both
# machines.
#
# The ingest is recorded in `site.ingest_log`, not in `game.bundles` alone --
# `game` is what a rebuild replaces with the workstation's copy, and a
# server-side ingest is exactly what that copy is missing.
#
# # --bundles: the other half of POST /api/bundle
#
# The endpoint files a bundle and stops. It runs inside `eqldb-web`, which
# connects as `eqldb_web` and cannot write `game` -- and that is the boundary
# worth keeping, not an obstacle: postgres-setup.sh puts it plainly, *what a
# bundle says is the importer's to write and a form on a page must not be able
# to reach it*. So the arrival is authenticated and cheap, and the ingest is
# this, with the importer's credential, run by a person.
#
# `--bundles` needs the same credential and the same env file as a log run,
# which is why it is a flag here and not a script of its own.
#
# # --client: the tables the client ships, ingested where the database is
#
# The four families that do not come from anybody's log -- the spell database,
# the client's own faction and achievement tables, and what each patch changed
# -- are extracted from an installed game client on this workstation by
# tools/import-spells.py and friends, and land as JSON in the refresh work
# directory. Until now the only way they reached the server was inside a
# publish: built into SQLite here, copied up whole, and swapped in.
#
# That is the last thing keeping the publish alive, so `--client` ships the
# JSON instead of the database and runs `eqldb-ingest` against localhost, the
# same shape as `--bundles` with a different vocabulary. 88 MB of JSON over
# the wire beats 47 s of publish and, more to the point, replaces a whole-
# database swap with six imports that touch nine tables.
#
# ## The ordering is the whole reason this is a script
#
# `--spells` replaces `spells` and `spell_classes` wholesale. `--wiki-spells`
# and `--unobtainable` write columns *on* those rows -- which expansion a
# spell belongs to, and whether anybody can get it. Run the first without the
# other two and nothing errors, no page 404s; the site just quietly forgets
# which 1,969 spells are base game and un-hides 14 that nobody can obtain.
#
# So this refuses to ship a spell file without both tag files beside it, and
# hands all three to one `eqldb-ingest --spells` that commits them together. tools/refresh.sh
# has the same three steps in the same order and says the same thing.
#
# Usage:
#   deploy/worker.sh --bundles           ingest bundles posted to /api/bundle
#   deploy/worker.sh --bundles --allow-shrink
#                                        let one remove more than a tenth of
#                                        what its contributor holds. Rehearse
#                                        with --bundles --dry-run first
#   deploy/worker.sh --client [DIR]      ingest the tables the client ships
#                                        [default build/, per eqldb.json]
#   deploy/worker.sh --patches           only assets/patches.json -- 20 KB
#                                        rather than the 88 MB --client ships
#   deploy/worker.sh --aa                only assets/aa.json -- 60 KB, and the
#                                        only road a corrected AA catalogue
#                                        has that is not a full refresh
#   deploy/worker.sh --bundle FILE --rehearse
#                                        the ingest run and rolled back, every
#                                        table's shrink laid out; then again
#                                        with --allow-shrink if it is right
#   deploy/worker.sh --bundle FILE       ingest a bundle built here, before
#                                        anything --client ships beside it.
#                                        tools/refresh.sh runs --client
#                                        --bundle against its build box
#   deploy/worker.sh --migrate           apply the schema steps this box has
#                                        not had, and prove it matches
#                                        schema.pg.sql. Deploy first: the steps
#                                        are in the installed eqldb-ingest
#   deploy/worker.sh --migrate --dry-run the same, rolled back: what is
#                                        pending, and any drift
#   deploy/worker.sh --bundles --dry-run say what each would do, change nothing
#   deploy/worker.sh --contributor WHO   only theirs
#   deploy/worker.sh --list              what is on the server and its state
#   deploy/worker.sh --env FILE          [default deploy/deploy.env]
#
# Anything else is passed through to eqldb-worker.
set -eu

# Single-quote a value for a file a shell will source (EQLDB-325). POSIX
# quoting, not bash's %q, because \`ssh host ". ./file"\` runs the account's
# login shell. In-process, so a credential never reaches an argv.
shq() { printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"; }

# Every local temporary is removed by this one trap. Each block used to set its
# own, which replaced the one before, so the migrate credential outlived a
# --client run (EQLDB-295). Add to the list; never call `trap ... EXIT` again
# outside a heredoc that runs on the server.
tmpfiles=""
trap 'rm -f $tmpfiles' EXIT

cd "$(dirname "$0")/.."

env_file=deploy/deploy.env
list=0
client=0
client_dir=""
patches_only=0
aa_only=0
bundle_file=""
bundle_only=0
bundle_flags=""
rehearse=0
dry=0
migrate=0
args=""
while [ $# -gt 0 ]; do
	case "$1" in
	--env)
		shift
		[ $# -gt 0 ] || { echo "worker: --env needs a file" >&2; exit 2; }
		env_file=$1
		;;
	--list) list=1 ;;
	# The old one-off alter scripts, as a step list compiled into
	# eqldb-ingest and run as the importer, which owns every table in game.
	# See eqldb_core::pg::MIGRATIONS for the rule a step keeps.
	--migrate) migrate=1 ;;
	# The same road as --client and a much shorter one. A patch is a few
	# hundred bytes of what changed between two client snapshots, and adding
	# one through --client means shipping the 88 MB spell table beside it to
	# say nothing new -- so in practice it did not get done, and the 1 Sep
	# patch sat in assets/patches.json looking finished while the site still
	# showed three and the newest was a week old.
	#
	# `eqldb-ingest --patches` is additive: the file replaces only the
	# patches it names, so re-running it is free and adding one does not drop
	# the others.
	--patches) client=1; patches_only=1 ;;
	# The same road again, one step further along and for the same reason.
	# The AA catalogue is what the wiki and the client say the game holds,
	# and it reached the site only inside a bundle -- which only
	# `tools/refresh.sh` builds, and which rebuilds the history from three
	# logs while eqlparserd holds more. So a corrected catalogue had
	# nowhere to go: `assets/aa.json` had Symphonic Aura at 8 ranks, right,
	# while the site showed 10.
	#
	# Additive by ability: ranks and costs take what arrives, and text the
	# file is silent about is kept.
	--aa) client=1; aa_only=1 ;;
	# A bundle this workstation exported, shipped and ingested where the
	# database is -- the road tools/refresh.sh takes now that the build is
	# PostgreSQL on another box (EQLDB-179) rather than eqldb.sqlite here.
	# Alone it ships only the bundle; beside --client it goes first, which is
	# the order refresh.sh always ingested in.
	--bundle)
		shift
		[ $# -gt 0 ] || { echo "worker: --bundle needs a file" >&2; exit 2; }
		bundle_file=$1
		[ "$client" = 1 ] || bundle_only=1
		client=1
		;;
	--client)
		client=1
		bundle_only=0
		# The directory is optional and only taken if it looks like one,
		# so `--client --dry-run` is not read as a directory named
		# --dry-run.
		case "${2:-}" in
		"" | -*) ;;
		*) client_dir=$2; shift ;;
		esac
		;;
	--dry-run)
		dry=1
		args="$args '--dry-run'"
		;;
	# For --bundle. The ingest's own shrink guard stops at the first table
	# it would shrink by more than a tenth, which says that something is
	# wrong and not what; --rehearse runs the real ingest with --dry-run
	# --allow-shrink on the server, which lays out every table's loss and
	# rolls back. --allow-shrink then lets a reviewed run through. For
	# --bundles it is passed to the worker, as it always was.
	--rehearse) rehearse=1; bundle_flags=" --dry-run --allow-shrink" ;;
	--allow-shrink)
		[ "$rehearse" = 1 ] || bundle_flags="$bundle_flags --allow-shrink"
		args="$args '--allow-shrink'"
		;;
	# For --bundle only: let an older complete bundle replace a newer one,
	# which the ingest otherwise refuses (EQLDB-274). Not passed to the
	# queued worker; a rollback is one reviewed file, never a queue.
	--allow-rollback) bundle_flags="$bundle_flags --allow-rollback" ;;
	# Quoted individually rather than accumulated raw: a contributor name is
	# somebody else's string and reaches a remote shell below.
	*) args="$args '$(printf '%s' "$1" | sed "s/'/'\\\\''/g")'" ;;
	esac
	shift
done

die() { echo "worker: $*" >&2; exit 1; }

# --rehearse is the bundle ingest run and rolled back. It reaches nothing
# else: beside --client, --patches or --aa the client imports ran for real
# under a "rehearsal" heading, and with --bundles or --migrate the flag was
# dropped and the run applied (EQLDB-278). So it is refused anywhere but a
# lone --bundle FILE, before the env file is read or the server contacted.
# --dry-run is the flag the other modes honour.
if [ "$rehearse" = 1 ]; then
	if [ "$bundle_only" != 1 ] || [ -z "$bundle_file" ] || [ "$patches_only" = 1 ] ||
		[ "$aa_only" = 1 ] || [ "$migrate" = 1 ] || [ -n "$client_dir" ]; then
		echo "worker: --rehearse rehearses a lone --bundle FILE and nothing else." >&2
		echo "        For --client, --patches, --aa, --bundles or --migrate use --dry-run." >&2
		echo "        Nothing was sent." >&2
		exit 2
	fi
fi
case "$bundle_flags" in
*--allow-rollback*)
	if [ "$bundle_only" != 1 ] || [ -z "$bundle_file" ]; then
		echo "worker: --allow-rollback applies to a lone --bundle FILE and nothing else." >&2
		echo "        Nothing was sent." >&2
		exit 2
	fi
	;;
esac

[ -f "$env_file" ] || die "$env_file does not exist"
# shellcheck disable=SC1090
. "$env_file"

: "${DEPLOY_HOST:?set DEPLOY_HOST in $env_file}"
DEPLOY_DIR="${DEPLOY_DIR:-/srv/eqldb}"

# What the client ships is not anybody's upload, so it does not want the
# uploads gate. A deployment that accepts no contributions still has a spell
# database.
if [ "$client" = 0 ] && [ "$migrate" = 0 ]; then
	[ "${DEPLOY_UPLOADS:-0}" = 1 ] ||
		die "$env_file has DEPLOY_UPLOADS=${DEPLOY_UPLOADS:-0}, so this deployment
       accepts no uploads and there is nothing for the worker to read."
fi

# Listing needs no credential at all: the upload records are in state.sqlite
# beside the logs, not in the site database. Kept before the check below so
# `--list` works on a deployment whose ingest role is not configured.
#
# `--list` rather than `--uploads`: the worker's own `--uploads` takes the
# directory, and one spelling meaning two things across two layers of the same
# invocation is a trap worth not setting.
if [ "$list" = 1 ]; then
	exec ssh "$DEPLOY_HOST" \
		"cd $DEPLOY_DIR && ./bin/eqldb-web --uploads-dir uploads --uploads"
fi

: "${DEPLOY_INGEST_DB:?set DEPLOY_INGEST_DB in $env_file — the worker writes
       into game, and the site credential of its own can only read it. It is
       same role deploy.sh --publish uses; deploy/postgres-setup.sh makes it}"

case "$DEPLOY_INGEST_DB" in
postgres://* | postgresql://*) ;;
*) die "DEPLOY_INGEST_DB in $env_file is not a postgresql:// URL" ;;
esac

# --------------------------------------------------------------- migrate ---
if [ "$migrate" = 1 ]; then
	flag=""
	[ "$dry" = 1 ] && flag=" --dry-run"
	[ -z "$(ssh -n "$DEPLOY_HOST" "[ -x $DEPLOY_DIR/bin/eqldb-ingest ] || echo no")" ] ||
		die "$DEPLOY_HOST has no $DEPLOY_DIR/bin/eqldb-ingest. Run deploy/deploy.sh first."
	echo "==> $DEPLOY_HOST:$DEPLOY_DIR  (from $env_file)"
	menv=$(mktemp -t eqldb-migrate-XXXXXX.env)
	chmod 600 "$menv"
	tmpfiles="$tmpfiles $menv"
	{
		printf 'EQLDB_DATABASE=%s\n' "$(shq "$DEPLOY_INGEST_DB")"
		printf 'EQLDB_PG_SCHEMA=%s\n' "$(shq "${DEPLOY_PG_SCHEMA:-game}")"
	} >"$menv"
	rsync -az --chmod=F600 "$menv" "$DEPLOY_HOST:$DEPLOY_DIR/migrate.env"
	# On stdin, so the credential is in no argv; eqldb_web is the role
	# --pg-build grants, so it is the one whose grants are compared.
	ssh "$DEPLOY_HOST" bash -euo pipefail <<EOF
cd $DEPLOY_DIR
trap 'rm -f migrate.env' EXIT
set -a
. ./migrate.env
set +a
./bin/eqldb-ingest --pg-migrate --grant-read eqldb_web$flag
EOF
	exit 0
fi

# ---------------------------------------------------------------- client ---
if [ "$client" = 1 ]; then
	# A patches-only run reads nothing out of the build directory, so it does
	# not ask for one. `tools/refresh.sh` writes `build/`; a patch is written
	# by hand into `assets/`, and requiring a refresh to have run first would
	# be asking for 88 MB of spell tables to be rebuilt to publish 20 KB.
	if [ "$patches_only" = 1 ] || [ "$aa_only" = 1 ] || [ "$bundle_only" = 1 ]; then
		client_dir=.
	fi
	# The refresh work directory, from the same config refresh.sh reads, so
	# the two agree about where the extractors put things without either
	# being told twice.
	if [ -z "$client_dir" ]; then
		client_dir=$(python3 - <<'PY'
import json, pathlib
try:
    d = json.loads(pathlib.Path("eqldb.json").read_text())
    print(d.get("work_dir") or "build")
except Exception:
    print("build")
PY
)
	fi
	[ -d "$client_dir" ] || die "$client_dir is not a directory.
       tools/refresh.sh writes the client's tables there; pass the directory
       if this deployment's files live somewhere else."

	# The three the client ships, per game, and the three that live in the
	# repository beside them. Named by glob because the game slug is in the
	# filename and a workstation may have both games installed.
	spells=""
	catalogues=""
	if [ "$patches_only" = 0 ] && [ "$aa_only" = 0 ] && [ "$bundle_only" = 0 ]; then
		for f in "$client_dir"/spells.*.json; do
			[ -f "$f" ] || continue
			spells="$spells $f"
		done
		for f in "$client_dir"/achievements-client.*.json "$client_dir"/faction-client.*.json; do
			[ -f "$f" ] || continue
			catalogues="$catalogues $f"
		done
	fi

	# The two that have to follow a spell load, and refuse to be forgotten.
	tags=""
	if [ -n "$spells" ]; then
		for a in assets/wiki-spells.json assets/unobtainable-spells.json; do
			[ -f "$a" ] || die "$(basename "$a") is missing, and $client_dir holds a
       spell file. --spells replaces the whole spells table; these two put the
       expansion tags and the unobtainable flag back on top of it. Shipping the
       first without them is silent -- no error, no 404, just a site that has
       forgotten which spells are base game. Refusing rather than doing half."
			tags="$tags $a"
		done
	fi
	patches=""
	if [ "$aa_only" = 0 ] && [ "$bundle_only" = 0 ] && [ -f assets/patches.json ]; then
		patches=" assets/patches.json"
	fi

	# The contributor and the asset path out of the same config refresh.sh
	# reads, because an AA row is keyed on the contributor: named wrongly
	# this writes a second catalogue beside the site's rather than
	# correcting it, and nothing on the page would look wrong.
	aa=""
	aa_who=""
	aa_path=""
	if [ "$aa_only" = 1 ]; then
		aa_who=$(python3 - <<'PY'
import json, pathlib
try:
    d = json.loads(pathlib.Path("eqldb.json").read_text())
    print(d.get("contributor") or "")
except Exception:
    print("")
PY
)
		aa_path=$(python3 - <<'PY'
import json, pathlib
try:
    d = json.loads(pathlib.Path("eqldb.json").read_text())
    print(d.get("aa") or "assets/aa.json")
except Exception:
    print("assets/aa.json")
PY
)
		[ -n "$aa_who" ] ||
			die "--aa, and eqldb.json names no contributor. An AA row is keyed
       on it; without the name this writes a second catalogue beside the one
       the site reads rather than correcting it, and the page looks fine."
		[ -f "$aa_path" ] ||
			die "--aa, and there is no $aa_path to ship.
       tools/import-aa.py writes it and tools/aa-from-client.py corrects it;
       this flag ships that one file and nothing else."
		aa=" $aa_path"
	fi

	bundle=""
	if [ -n "$bundle_file" ]; then
		[ -f "$bundle_file" ] || die "--bundle $bundle_file: no such file"
		case "$bundle_file" in
		*.json) ;;
		*) die "--bundle $bundle_file: a bundle is the export's JSON" ;;
		esac
		bundle=" $bundle_file"
	fi

	files="$bundle$spells$catalogues$tags$patches$aa"
	files=${files# }
	if [ "$aa_only" = 1 ] || [ "$bundle_only" = 1 ]; then
		:
	elif [ "$patches_only" = 1 ]; then
		[ -n "$patches" ] ||
			die "--patches, and there is no assets/patches.json to ship.
       A patch is written there by hand or by tools/import-patches.py; this
       flag ships that one file and nothing else."
	else
		[ -n "$files" ] ||
			die "nothing to ingest: $client_dir holds none of spells.*.json,
       achievements-client.*.json or faction-client.*.json, and there is no
       assets/patches.json. Run tools/refresh.sh, or its extractor half."
	fi

	echo "==> $DEPLOY_HOST:$DEPLOY_DIR  (from $env_file)"
	total=0
	for f in $files; do
		sz=$(wc -c <"$f")
		total=$((total + sz))
		printf '    %10s  %s\n' "$(( (sz + 1023) / 1024 ))K" "$f"
	done
	echo "    ${total} bytes in all, compressed on the wire"

	# What names this import in `site.ingest_log`. Content, so re-shipping an
	# unchanged extraction is visibly the same import rather than a new one --
	# the same rule bundle_id follows, for the same reason.
	id=$(cat $files | sha256sum | cut -c1-16)
	made=$(date -r "$(ls -t $files | head -1)" +%s)

	# Who the row in site.ingest_log is about. The client tables are nobody's,
	# so they are 'client'; a bundle is its contributor's, read out of it --
	# a name only reaches a remote shell after the check below.
	log_who=client
	log_scope="client tables"
	log_gen="tools/import-spells.py and friends"
	if [ -n "$bundle" ]; then
		bundle_who=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("contributor", ""))' "$bundle_file")
		case "$bundle_who" in
		"" | *[!A-Za-z0-9_-]*) die "--bundle $bundle_file names contributor '$bundle_who', which is not a plain name" ;;
		esac
		if [ "$bundle_only" = 1 ]; then
			log_who=$bundle_who
			log_scope="bundle"
			log_gen="eqldb-export, shipped by worker.sh --bundle"
		else
			log_scope="client tables, and a bundle from $bundle_who"
		fi
	fi

	# The ingest commands, in the order the tables depend on. Built here and
	# passed as one string, rather than written into the heredoc below with
	# `$(...)` -- a bare command substitution in an unquoted heredoc runs on
	# *this* machine while the script is being written rather than on the
	# server, which is a mistake deploy.sh has made and deploy_unit.rs now
	# refuses on everybody's behalf.
	#
	# And built above the dry run, so what a rehearsal prints is this list
	# rather than a second one written from the same facts. Two lists agree
	# right up until they do not.
	cmds=""
	[ -n "$bundle" ] && cmds="./bin/eqldb-ingest client/$(basename "$bundle_file")$bundle_flags
"
	# One command, so the spell table and both tag files land in one
	# transaction: run as three, a failure after the first left the new
	# spells live with every tag and mark gone (EQLDB-297). Tags are always
	# set when spells are; the refusal above sees to that.
	for f in $spells; do
		cmds="$cmds./bin/eqldb-ingest --spells client/$(basename "$f") --wiki-spells client/wiki-spells.json --unobtainable client/unobtainable-spells.json
"
	done
	for f in $catalogues; do
		case "$f" in
		*achievements-client.*) flag=--achievements ;;
		*) flag=--factions ;;
		esac
		cmds="$cmds./bin/eqldb-ingest $flag client/$(basename "$f")
"
	done
	[ -n "$patches" ] && cmds="$cmds./bin/eqldb-ingest --patches client/patches.json
"
	[ -n "$aa" ] && cmds="$cmds./bin/eqldb-ingest --aa client/$(basename "$aa_path") --contributor $aa_who
"

	if [ "$dry" = 1 ]; then
		echo
		echo "--dry-run: would ship the $(echo "$files" | wc -w) file(s) above to"
		echo "           $DEPLOY_DIR/client and run, in this order:"
		printf '%s' "$cmds" | sed 's|^\./bin/|             |'
		echo "           import $id, then a row in site.ingest_log."
		echo
		echo "           Note that eqldb-ingest has no dry run for these seven"
		echo "           flags -- only the bundle path does. This rehearses the"
		echo "           shipping and the order; it has not opened the database."
		exit 0
	fi

	missing=$(ssh -n "$DEPLOY_HOST" "cd $DEPLOY_DIR && \
		{ [ -x bin/eqldb-ingest ] || echo eqldb-ingest; command -v psql >/dev/null || echo psql; }")
	[ -z "$missing" ] ||
		die "$DEPLOY_HOST is missing $(echo "$missing" | tr '\n' ' ')under $DEPLOY_DIR.
       Run deploy/deploy.sh first; psql comes with the postgresql-client package."

	# Two credentials, two files, because they are two roles and only one of
	# them may write `site`. The URL becomes PG* variables here rather than on
	# the server, so the password never reaches a command line on either
	# machine -- same split pg-backup.sh makes, and for the same reason.
	# One splitter, read by both, and the URL reaches it through the
	# environment rather than through sys.argv. /proc/<pid>/cmdline is 0444
	# on this machine exactly as it is on the server, and environ is 0400 --
	# the rule this script's own header states, which the first version of
	# this block broke by passing the URL as an argument.
	split_url='
import os, shlex, urllib.parse as u
p = u.urlparse(os.environ["EQLDB_URL"])
print("PGHOST=" + shlex.quote(str((p.hostname or "127.0.0.1"))))
print("PGPORT=" + shlex.quote(str((p.port or 5432))))
print("PGUSER=" + shlex.quote(str(u.unquote(p.username or ""))))
print("PGPASSWORD=" + shlex.quote(str(u.unquote(p.password or ""))))
print("PGDATABASE=" + shlex.quote(str((p.path.lstrip("/") or "eqldb"))))
'
	cenv=$(mktemp -t eqldb-client-XXXXXX.env)
	senv=$(mktemp -t eqldb-client-site-XXXXXX.env)
	chmod 600 "$cenv" "$senv"
	tmpfiles="$tmpfiles $cenv $senv"
	{
		printf 'EQLDB_DATABASE=%s\n' "$(shq "$DEPLOY_INGEST_DB")"
		printf 'EQLDB_PG_SCHEMA=%s\n' "$(shq "${DEPLOY_PG_SCHEMA:-game}")"
		EQLDB_URL="$DEPLOY_INGEST_DB" python3 -c "$split_url"
	} >"$cenv"
	if [ -n "${DEPLOY_DB:-}" ]; then
		EQLDB_URL="$DEPLOY_DB" python3 -c "$split_url" >"$senv"
	fi

	ssh -n "$DEPLOY_HOST" "mkdir -p $DEPLOY_DIR/client"
	rsync -az --chmod=F600 "$cenv" "$DEPLOY_HOST:$DEPLOY_DIR/client/client.env"
	rsync -az --chmod=F600 "$senv" "$DEPLOY_HOST:$DEPLOY_DIR/client/site.env"
	rsync -az --chmod=F644 $files "$DEPLOY_HOST:$DEPLOY_DIR/client/"

	# The remote half, on stdin, so none of it is in anybody's argv. `\$` is
	# the remote shell's; everything unescaped expands here.
	#
	# The trap takes the credentials and the shipped JSON however this ends.
	# The JSON is not secret, but 88 MB of it standing in a deployment
	# directory is 88 MB somebody has to remember is stale.
	ssh -t "$DEPLOY_HOST" bash -euo pipefail <<EOF
cd $DEPLOY_DIR
trap 'rm -rf client' EXIT
set -a
. ./client/client.env
set +a

# The numbers this run is allowed to change, before and after. The
# derived ones are guards made visible: if the tag steps did not follow the
# spell load they read 0, and aa.described is how you see that a corrected
# catalogue actually landed -- ranks alone can move without the per-rank text
# arriving, which is exactly the half that used to go missing.
counts() {
	psql -tA -F' ' -c "
	  SELECT 'spells',              count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.spells
	  UNION ALL SELECT 'spell_classes',       count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.spell_classes
	  UNION ALL SELECT 'spells.expansion',    count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.spells WHERE expansion <> ''
	  UNION ALL SELECT 'spells.unobtainable', count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.spells WHERE obtainable = 0
	  UNION ALL SELECT 'factions',            count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.factions
	  UNION ALL SELECT 'faction_base',        count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.faction_base
	  UNION ALL SELECT 'achievement_catalogue', count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.achievement_catalogue
	  UNION ALL SELECT 'achievement_steps',   count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.achievement_steps
	  UNION ALL SELECT 'patches',             count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.patches
	  UNION ALL SELECT 'aa',                  count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.aa
	  UNION ALL SELECT 'aa.described',        count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.aa WHERE rank_descriptions <> '[]'
	  UNION ALL SELECT 'bundles',             count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.bundles
	  UNION ALL SELECT 'drops',               count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.drops
	  UNION ALL SELECT 'item_facts',          count(*) FROM ${DEPLOY_PG_SCHEMA:-game}.item_facts" |
		sort
}
counts > client/before.txt
echo "==> before"
sed 's/^/    /' client/before.txt

$cmds

counts > client/after.txt
echo "==> after"
join client/before.txt client/after.txt |
	awk '{ d = \$3 - \$2; printf "    %-24s %8d -> %8d  %+d\n", \$1, \$2, \$3, d }'

# Refuse to call a run that emptied the spell table a success. --spells
# already refuses an empty file; this catches the other way round, where the
# file parsed and the tag steps did not follow it.
bad=\$(join client/before.txt client/after.txt |
	awk '\$2 > 0 && \$3 == 0 { print \$1 }')
if [ -n "\$bad" ]; then
	echo "worker: these went to zero: \$bad" >&2
	echo "        the data is already written. Look before re-running." >&2
	exit 1
fi

# Where a rebuild cannot reach it. Through the site's own credential in a
# subshell, because eqldb_ingest is revoked from \`site\` on purpose -- an
# import must not be able to destroy what a person wrote.
if [ "$rehearse" = 1 ]; then
	echo "==> a rehearsal: rolled back, and not recorded in site.ingest_log"
elif [ -s client/site.env ]; then
	summary=\$(awk '{ printf "%s%s %s", (NR>1 ? ", " : ""), \$1, \$2 }' client/after.txt)
	(
		set -a; . ./client/site.env; set +a
		psql -q -c "INSERT INTO site.ingest_log
			(bundle_id, contributor, scope, generator, generated_at,
			 ingested_at, arrived_by, summary)
			VALUES ('$id', '$log_who', '$log_scope', '$log_gen',
				$made, extract(epoch from now())::bigint, 'client', '\$summary')"
	) && echo "==> recorded in site.ingest_log as import $id" ||
		echo "==> the import succeeded and was NOT recorded in site.ingest_log" >&2
else
	echo "==> no DEPLOY_DB in the env file, so this import is not in site.ingest_log"
fi
EOF

	# Belt and braces. The trap above runs on the remote shell; if ssh itself
	# died before that shell existed, nothing has removed the credentials.
	ssh -n "$DEPLOY_HOST" "rm -rf $DEPLOY_DIR/client"
	echo "==> done; the credentials are off the server"
	exit 0
fi

# The only thing left for eqldb-worker to do. Refused here, before a
# credential travels, rather than by the worker once it has.
case "$args" in
*"'--bundles'"*) ;;
*) die "log uploads were removed on 12 Nov 2026, so there is nothing to parse.
       Pass --bundles (posted bundles), --bundle FILE, --client or --migrate." ;;
esac

# The binaries the worker drives. Asked for here rather than once the
# credential is on the server.
missing=$(ssh -n "$DEPLOY_HOST" "cd $DEPLOY_DIR && for b in eqldb-worker \
	eqldb-ingest; do [ -x bin/\$b ] || echo \$b; done")
[ -z "$missing" ] ||
	die "$DEPLOY_HOST is missing $(echo "$missing" | tr '\n' ' ')under $DEPLOY_DIR/bin.
       Run deploy/deploy.sh first; it ships both from one build."

wenv=$(mktemp -t eqldb-worker-XXXXXX.env)
chmod 600 "$wenv"
tmpfiles="$tmpfiles $wenv"
{
	printf 'EQLDB_DATABASE=%s\n' "$(shq "$DEPLOY_INGEST_DB")"
	printf 'EQLDB_PG_SCHEMA=%s\n' "$(shq "${DEPLOY_PG_SCHEMA:-game}")"
	# And the site's own credential, for the one step that is not the
	# importer's: recording the ingest in `site.ingest_log`. It has to be this
	# role and not eqldb_ingest, which is revoked from `site` on purpose so
	# that an import cannot destroy what a person wrote. Same arrangement
	# rebuild.sh uses to lay the overlay back after a promote, and under its
	# own name so nothing else can pick it up by accident.
	#
	# Absent is allowed: the worker says the ingest is unrecorded rather than
	# refusing, because the facts are already in by then.
	[ -n "${DEPLOY_DB:-}" ] && printf 'EQLDB_WEB_DB=%s\n' "$(shq "$DEPLOY_DB")"
} >"$wenv"

echo "==> $DEPLOY_HOST:$DEPLOY_DIR  (from $env_file)"
rsync -az --chmod=F600 "$wenv" "$DEPLOY_HOST:$DEPLOY_DIR/worker.env"

# On stdin, so none of it is in anybody's argv. `\$` is the remote shell's;
# `$args` and `$DEPLOY_DIR` are ours and expand here.
#
# The trap removes the credential however this ends -- a failed ingest, a
# refused bundle, or somebody's Ctrl-C.
ssh -t "$DEPLOY_HOST" bash -euo pipefail <<EOF
cd $DEPLOY_DIR
trap 'rm -f worker.env' EXIT
set -a
. ./worker.env
set +a
./bin/eqldb-worker --uploads uploads $args
EOF

# Belt and braces. The trap above runs on the remote shell; if ssh itself died
# before that shell existed, nothing has removed the file.
ssh -n "$DEPLOY_HOST" "rm -f $DEPLOY_DIR/worker.env"
echo "==> done; the credential is off the server"
