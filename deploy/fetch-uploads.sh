#!/usr/bin/env bash
# Bring uploads down from the server: screenshots, bundles, and the upload
# records in state.sqlite.
#
# The server is a staging post, not an archive. Once a file is here and
# verified byte for byte, the server's copy is removed, except a bundle, which
# is freed only once it has been ingested there (see the free loop). The
# records stay on the server; a snapshot of them comes down with the files.
#
# Log uploads are no longer accepted. The loop over *.log files below only
# matters for an uploads directory that still holds logs from before that.
#
# Usage:
#   deploy/fetch-uploads.sh                bring down anything new, free the server
#   deploy/fetch-uploads.sh --keep-remote  leave the server's copies alone
#   deploy/fetch-uploads.sh --dry-run      say what would come
set -euo pipefail

cd "$(dirname "$0")/.."

[ -f deploy/deploy.env ] || {
	echo "deploy/deploy.env missing — copy deploy.env.example and edit it" >&2
	exit 1
}
# shellcheck disable=SC1091
. deploy/deploy.env

: "${DEPLOY_HOST:?set DEPLOY_HOST in deploy/deploy.env}"
: "${DEPLOY_DIR:=/srv/eqldb}"
: "${DEPLOY_UPLOADS:=0}"

if [ "$DEPLOY_UPLOADS" != 1 ]; then
	echo "deploy.env says this site takes no uploads (DEPLOY_UPLOADS is not 1)." >&2
	echo "There is nothing on the server to fetch." >&2
	exit 1
fi

# Where they land. The worker's default is <uploads>/../work for its own
# state, so this wants to be a directory that is yours rather than a temporary
# one: the local copy accumulates and is what gets re-read.
local_dir="${EQLDB_UPLOADS:-$PWD/uploads}"
dry=""
keep_remote=0
for a in "$@"; do
	case "$a" in
	--dry-run) dry="--dry-run" ;;
	--keep-remote) keep_remote=1 ;;
	*)
		echo "unknown argument: $a" >&2
		exit 1
		;;
	esac
done

mkdir -p "$local_dir"
echo "==> $DEPLOY_HOST:$DEPLOY_DIR/uploads -> $local_dir"

# The files, without the records.
#
# `state.sqlite` is excluded here and handled below, because copying it over
# the local one would reset `parsed_at` on everything -- that column is written
# *here*, by the worker, and the server has never heard of it. The next run
# would then re-read every log that had already been folded in.
#
# The -shm and -wal are excluded because they are not copied at all: a WAL
# taken with a database from a different instant is a corrupt pair, which is
# the class of mistake that took the site down on the 0.4.0 deploy.
#
# And this is not theoretical here. Copying `state.sqlite` on its own from a
# live server was measured returning **zero rows** -- every record was sitting
# in the un-checkpointed WAL. Not a reset; an empty database that opens
# cleanly and says nobody has ever uploaded anything. Hence the snapshot
# below.
rsync -avz --progress $dry \
	--exclude 'state.sqlite' \
	--exclude 'state.sqlite-shm' \
	--exclude 'state.sqlite-wal' \
	--exclude '.incoming-*' \
	"$DEPLOY_HOST:$DEPLOY_DIR/uploads/" "$local_dir/"

[ -n "$dry" ] && {
	echo "==> dry run; the records were not touched"
	exit 0
}

# The records, into a staging directory, then folded in.
#
# Fetched through a checkpointed snapshot rather than copied live. `VACUUM
# INTO` takes a read transaction, so what travels is one consistent instant
# even if an upload is arriving as it runs -- the same reason the database
# deploy uses it, and the same failure it avoids.
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
echo "==> the records"
ssh "$DEPLOY_HOST" \
	"rm -f /tmp/eqldb-state-snapshot.sqlite && \
	 sqlite3 $DEPLOY_DIR/uploads/state.sqlite \
	   \"VACUUM INTO '/tmp/eqldb-state-snapshot.sqlite';\""
rsync -avz "$DEPLOY_HOST:/tmp/eqldb-state-snapshot.sqlite" "$staging/state.sqlite"
ssh "$DEPLOY_HOST" "rm -f /tmp/eqldb-state-snapshot.sqlite"

# The deploy builds the static target, not the host one, so that is where a
# release binary usually is -- target/release/ was empty on 12 Nov 2026 and
# this step stopped with the files down and the records not.
bin=target/release/eqldb-web
[ -x "$bin" ] || bin=target/x86_64-unknown-linux-musl/release/eqldb-web
[ -x "$bin" ] || bin=$(command -v eqldb-web || echo "$bin")
"$bin" --uploads-dir "$local_dir" --take-records "$staging"

# A log that was attributed comes down again, into the bucket it was moved
# out of.
#
# The server files everything sent with the shared Discord key under
# `discord` and always will -- `--attribute` runs here and cannot reach it.
# rsync mirrors the server's layout, so the file lands at discord/<key> while
# the copy that matters sits at Rowan/<key>, and `--take-records` correctly
# declines to give it a row. What is left is a file with no record.
#
# Removed only where the key is held under another name and this copy has no
# record of its own. Both halves matter: a file with a record is somebody's
# upload, and a key held nowhere else is not a duplicate of anything. The
# server's copy is freed below, so this happens once per attributed log and
# not once per run.
orphans=0
appended=0
for dir in "$local_dir"/*/; do
	[ -d "$dir" ] || continue
	who=$(basename "$dir")
	for f in "$dir"*.log.gz "$dir"*.log; do
		[ -f "$f" ] || continue
		key=$(basename "$f"); key=${key%%.*}
		mine=$(sqlite3 "$local_dir/state.sqlite" \
			"SELECT COUNT(*) FROM uploaded_logs
			 WHERE log_key = '$key' AND contributor = '$who';" 2>/dev/null || echo 1)
		[ "$mine" != "0" ] && continue
		theirs=$(sqlite3 "$local_dir/state.sqlite" \
			"SELECT contributor FROM uploaded_logs WHERE log_key = '$key';" 2>/dev/null)
		[ -z "$theirs" ] && continue

		# Longer than the copy held here is an append, not a duplicate.
		#
		# This is the half the rule was missing. A contributor who keeps
		# playing sends the same log again with more in it, and it arrives
		# under the shared Discord key while the attributed copy sits under
		# their own name -- so "the key is held under another name" is true
		# of a re-download and of a month of new play alike. Deleting on
		# that alone threw away 132 MB across three logs, silently, and the
		# run said "took 0 new log(s)".
		#
		# So the lengths are compared. `gzip -l` reads the size out of the
		# footer, which is exact below 4 GiB and wrong above it, so anything
		# near that is decompressed and counted instead.
		held=$(sqlite3 "$local_dir/state.sqlite" \
			"SELECT bytes FROM uploaded_logs
			  WHERE log_key = '$key' AND contributor = '$theirs';" 2>/dev/null || echo 0)
		case "$f" in
		*.gz)
			raw=$(gzip -l "$f" 2>/dev/null | awk 'NR==2 {print $2}')
			if [ "${raw:-0}" -gt 4000000000 ] 2>/dev/null; then
				raw=$(zcat "$f" | wc -c)
			fi
			;;
		*) raw=$(stat -c%s "$f" 2>/dev/null || echo 0) ;;
		esac
		if [ "${raw:-0}" -gt "${held:-0}" ] 2>/dev/null; then
			mkdir -p "$local_dir/$theirs"
			mv -f "$f" "$local_dir/$theirs/$(basename "$f")"
			echo "  $who/$(basename "$f") is $((raw - held)) byte(s) longer than the copy"
			echo "      held as $theirs's — kept, as $theirs's, to be read as an append"
			appended=$((appended + 1))
			continue
		fi

		echo "  $who/$(basename "$f") has no record here and $theirs holds the log — removed"
		rm -f "$f"
		orphans=$((orphans + 1))
	done
	rmdir "$dir" 2>/dev/null || true
done
[ "$orphans" -gt 0 ] && echo "  cleared $orphans re-downloaded copy(ies) of a log held under another name"
[ "$appended" -gt 0 ] && {
	echo "  kept $appended log(s) that came back longer than the copy held here."
	echo "  They are appends and have not been read yet — run the worker."
}

# ---- free the server ------------------------------------------------------
#
# Every file is checked against its local copy before its remote one is
# removed, by hash rather than by size. rsync has its own integrity check and
# this does not distrust it; what it distrusts is the assumption that the file
# rsync just wrote is the file this script thinks it wrote. A deletion is not
# undoable and the check costs one pass over a file that is already in cache.
#
# Anything that does not match is left on the server and named. The next run
# fetches it again.
if [ "$keep_remote" = 1 ]; then
	echo
	echo "The files are in $local_dir. The server's copies were left alone."
else
	echo
	echo "==> freeing the server"
	remote_list=$(ssh "$DEPLOY_HOST" \
		"cd $DEPLOY_DIR/uploads && find . -type f \
		   ! -name 'state.sqlite*' ! -name '.incoming-*' \
		   -exec sha256sum {} + 2>/dev/null" || true)
	freed=0
	kept=0
	bytes=0
	while IFS= read -r line; do
		[ -z "$line" ] && continue
		sum=${line%% *}
		rel=${line#* }
		rel=${rel# }
		rel=${rel#./}
		local_file="$local_dir/$rel"

		# A bundle the server has not ingested yet is not free-able, even
		# though a byte-identical copy is now here.
		#
		# The two paths pull opposite ways. A log comes down to be parsed
		# here, so the server's copy is spare the moment it lands. A bundle
		# goes the other way: it is ingested *on the server*, because the
		# ingest is round-trip bound at 8.2 ms a row and doing it from here
		# takes minutes for 0.86 s of work. Freeing it before that leaves the
		# record saying "waiting" with no file behind it -- `worker.sh
		# --bundles` reports it missing, correctly, and there is then no way
		# to ingest it server-side at all.
		#
		# Asked of the server's own snapshot, not the local state: this runs
		# after --take-records, but the answer wanted is what the *server*
		# believes about its own file.
		case "$rel" in
		*/bundles/*.json)
			bwho=${rel%%/*}
			bid=$(basename "$rel" .json)
			ing=$(sqlite3 "$staging/state.sqlite" \
				"SELECT ingested_at FROM uploaded_bundles
				  WHERE contributor = '$bwho' AND bundle_id = '$bid';" 2>/dev/null || echo "")
			if [ -z "$ing" ] || [ "$ing" = "0" ]; then
				echo "    kept: $rel is not ingested yet"
				kept=$((kept + 1))
				continue
			fi
			;;
		esac

		if [ ! -f "$local_file" ]; then
			echo "    kept: $rel is not here"
			kept=$((kept + 1))
			continue
		fi
		mine=$(sha256sum "$local_file" | cut -d" " -f1)
		if [ "$mine" != "$sum" ]; then
			echo "    kept: $rel does not match the copy here"
			echo "          server $sum"
			echo "          here   $mine"
			kept=$((kept + 1))
			continue
		fi
		size=$(stat -c%s "$local_file" 2>/dev/null || echo 0)
		# -n, and it matters: without it ssh reads the loop's stdin --
		# which is the list of files still to check -- and swallows it. The
		# first deletion succeeded and every file after it silently never
		# came up, so a run that found four files to free reported freeing
		# one and said nothing about the other three. Not even a "kept:"
		# line, because the loop had already ended.
		ssh -n "$DEPLOY_HOST" "rm -f '$DEPLOY_DIR/uploads/$rel'"
		freed=$((freed + 1))
		bytes=$((bytes + size))
	done <<-EOF
	$remote_list
	EOF
	echo "    removed $freed file(s) from the server, $((bytes / 1024)) KB"
	[ "$kept" -gt 0 ] && echo "    left $kept there; the next run will fetch them again"
	# The rows stay. They are what makes an appended log recognisable as the
	# same log rather than a new one, and they are a few hundred bytes each.
	echo "    the upload records were left in place, which is what append detection reads"
fi

# Nothing reads them here any more: log uploads were removed on 12 Nov 2026,
# and what is left is the screenshots and the bundles, which are the backup's.
