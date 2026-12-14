#!/usr/bin/env bash
# Back up what cannot be rebuilt, and prove the backup by reading it.
#
# The project's own note about this has been the same for weeks: "today's
# backup is `cp`, which produced a 0-byte file this session and reported
# success". That is the failure this script is shaped around. Every step here
# checks its own output by opening it, not by looking at an exit code — a
# copy that silently produced nothing is exactly what a green exit looks like.
#
# # What is actually irreplaceable, and what only looks like it
#
# **`uploads/` is the precious half**, which is not obvious. 98 MB of
# contributor logs and screenshots, and `deploy/fetch-uploads.sh` deletes the
# server's copy once a file is down and verified — deliberately, the server
# being "a staging post, not an archive". So this workstation *is* the
# archive, and nothing else holds them.
#
# **`uploads/state.sqlite`** carries the records that say whose upload a file
# is and whether a later one extends it. 5 logs and 52 shots today. Losing the
# files loses evidence; losing the records loses the ability to place it.
#
# **`uploads/<who>/bundles/`** is precious for a third reason, and it is the
# least obvious of them. Once an ingest merges rather than clears, the only
# way to correct a mistake is to withdraw the bundle that made it and replay
# what remains — so the retained bundles are not a cache of something the
# database already has, they are the only thing that can rebuild it. They are
# covered by the `uploads/` rsync below and need no rule of their own, which
# is exactly why this note exists: dropping them from that copy to save space
# would look harmless and would quietly retire the ability to be wrong and
# then not be wrong.
#
# The failure has a shape worth naming: after a restore the `observed` ledger
# still lists every block as withdrawable, and the bytes to replay are gone.
# It fails at the moment somebody is already recovering from something else.
#
# **The site database is not backed up here.** It was `eqldb.sqlite` on this
# machine until EQLDB-179 and is PostgreSQL on the servers now, where
# `deploy/pg-backup.sh` takes it -- editorial marks and all, since they live in
# `site` on the server and nowhere else.
#
# **The repository is not backed up here.** It has a remote and that is what
# git is for. This says so at the end if there are commits that have not been
# pushed, because an unpushed commit is in exactly the same position as an
# unbacked-up database and is much easier to forget.
#
# # What is deliberately not here
#
# No encryption, no off-site by default, no deduplication. Those are worth
# having and none of them is the thing standing between this project and a
# loss today; a scheduled, verified copy on a different disk is. `BACKUP_HOST`
# is there for the machine that should hold the second copy.
#
# Usage:
#   deploy/backup.sh                 take one, verify it, rotate
#   deploy/backup.sh --check         verify the newest without taking one
#   deploy/backup.sh --restore DIR   put a backup back, into a scratch copy
set -euo pipefail

cd "$(dirname "$0")/.."
here=$(pwd)

# Sourced if it exists, so a destination can live beside the deploy's.
[ -f deploy/deploy.env ] && . deploy/deploy.env

# A different disk from the project by default. the projects directory was
# its own device on the machine this was written for, so `$HOME` is genuinely a second spindle rather than a
# second directory — which is the least a backup can be and still be one.
BACKUP_DIR="${BACKUP_DIR:-$HOME/eqldb-backups}"
BACKUP_KEEP="${BACKUP_KEEP:-14}"
# Optional second copy, on a machine that is not this one.
BACKUP_HOST="${BACKUP_HOST:-}"
BACKUP_REMOTE_DIR="${BACKUP_REMOTE_DIR:-}"

UPLOAD_DB=uploads/state.sqlite

die() { echo "backup: $*" >&2; exit 1; }
say() { echo "    $*"; }

command -v sqlite3 >/dev/null || die "sqlite3 is not installed, and every check here needs it"

# ---------------------------------------------------------------- verify ---
# Open a database and satisfy yourself it is one.
#
# `PRAGMA integrity_check` is necessary and not sufficient: an empty file that
# SQLite created cleanly passes it. The row counts are what catch the failure
# this script exists for, because a backup of nothing is structurally perfect.
verify_db() {
	local f=$1 label=$2 tables=$3 got total=0
	[ -s "$f" ] || die "$label is zero bytes. That is the failure mode this checks for."
	[ "$(sqlite3 "$f" "PRAGMA integrity_check;" 2>/dev/null | head -1)" = "ok" ] ||
		die "$label does not pass integrity_check"
	for t in $tables; do
		got=$(sqlite3 "$f" "SELECT COUNT(*) FROM $t" 2>/dev/null || echo missing)
		[ "$got" = missing ] && die "$label has no $t table"
		total=$((total + got))
		printf '        %-22s %s\n' "$t" "$got"
	done
	[ "$total" -gt 0 ] || die "$label is a sound database with nothing in it"
}

# ----------------------------------------------------------------- check ---
# Ordered by when it was taken, not by what it is called.
#
# There is a hand-made backup in here from 21 Aug named `20260821-153018`,
# and a lexical sort puts it *after* `2026-08-26-...` because `-` sorts below
# a digit. That silently made "the previous backup" resolve to the one being
# written, so the first two runs hardlinked nothing and cost 98 MB each. mtime
# has no opinion about naming conventions.
#
# A backup still being written is `.STAMP.partial` and is never listed: it is
# not the newest backup to check, nor one to link against, until it is whole.
list_backups() {
	find "$BACKUP_DIR" -mindepth 1 -maxdepth 1 -type d ! -name '.*' -printf '%T@ %p\n' 2>/dev/null |
		sort -n | cut -d' ' -f2-
}
# Rotation only ever considers backups this script made. The one from August
# is somebody's `cp` and a tarball, and a script that does not understand a
# thing has no business deleting it.
list_mine() {
	local d
	while read -r d; do
		[ -f "$d/MANIFEST.txt" ] && echo "$d"
	done < <(list_backups)
}
newest() { list_backups | tail -1; }

if [ "${1:-}" = "--check" ]; then
	dir=$(newest) || true
	[ -n "${dir:-}" ] || die "no backup in $BACKUP_DIR"
	echo "==> checking $dir"
	verify_db "$dir/state.sqlite" "the upload records in $dir" "uploaded_logs uploaded_shots uploaded_bundles"
	files=$(find "$dir/uploads" -type f 2>/dev/null | wc -l)
	say "uploads: $files file(s)"
	echo "    sound"
	exit 0
fi

# --------------------------------------------------------------- restore ---
# Never over the live paths. A restore that overwrites what you still have is
# how a recovery becomes the incident, and the reason to restore at all is
# usually to find out whether the backup was any good.
if [ "${1:-}" = "--restore" ]; then
	src=${2:-}
	[ -n "$src" ] && [ -d "$src" ] || die "usage: deploy/backup.sh --restore BACKUP_DIR"
	out="$here/restored-$(basename "$src")"
	[ -e "$out" ] && die "$out exists already; move it aside"
	mkdir -p "$out"
	cp "$src/state.sqlite" "$out/state.sqlite"
	cp -a "$src/uploads" "$out/uploads"
	echo "==> restored into $out"
	verify_db "$out/state.sqlite" "the restored upload records" "uploaded_logs uploaded_shots uploaded_bundles"
	say "uploads: $(find "$out/uploads" -type f | wc -l) file(s)"
	echo "    it restores. Nothing live was touched."
	exit 0
fi

# ------------------------------------------------------------------ take ---
stamp=$(date +%Y-%m-%d-%H%M%S)
dest="$BACKUP_DIR/$stamp"
# Written under a hidden name and renamed into place only once its manifest
# is (EQLDB-312), so a run that dies halfway leaves no directory that looks
# like a backup. A `.partial` a day old was left by such a run and is swept
# here; a younger one may be a run still going, and nothing else is touched.
work="$BACKUP_DIR/.$stamp.partial"
find "$BACKUP_DIR" -mindepth 1 -maxdepth 1 -type d -name '.*.partial' -mmin +1440 -exec rm -rf {} + 2>/dev/null || true
[ ! -e "$dest" ] || die "$dest exists already"
mkdir -p "$work"
echo "==> backing up to $dest"

# `VACUUM INTO` rather than `cp`: it takes a read transaction, so the copy is
# one consistent instant even with a writer running, and it writes a fresh
# file rather than a byte copy of a live one. A `cp` of a database in WAL mode
# copies the main file and not the WAL, which is a torn read that looks
# complete.
if [ -f "$UPLOAD_DB" ]; then
	say "snapshotting $UPLOAD_DB"
	sqlite3 "$UPLOAD_DB" "VACUUM INTO '$work/state.sqlite';" >/dev/null ||
		die "could not snapshot $UPLOAD_DB"
	verify_db "$work/state.sqlite" "the upload records" "uploaded_logs uploaded_shots uploaded_bundles"
else
	say "no $UPLOAD_DB — nothing to snapshot"
fi

# Hardlinked against the previous backup, so an unchanged 98 MB of uploads
# costs an inode rather than 98 MB. The files never change once they land —
# `fetch-uploads.sh` verifies them byte for byte on the way down — so almost
# every run links almost everything.
# The first backup into a new directory has no predecessor, and grep finding
# nothing is a failing pipeline that `set -e` turned into an exit before any
# manifest was written (EQLDB-312). No previous backup is the normal case.
prev=$(list_backups | { grep -vFx "$dest" || true; } | tail -1)
link=()
[ -n "${prev:-}" ] && [ "$prev" != "$dest" ] && [ -d "$prev/uploads" ] &&
	link=(--link-dest="$prev/uploads")
if [ -d uploads ]; then
	say "copying uploads"
	rsync -a --exclude 'state.sqlite*' "${link[@]}" uploads/ "$work/uploads/"
	# Read back rather than trusted. rsync reports what it did, not what
	# arrived, and this is the one step that moves real bytes.
	src_n=$(find uploads -type f ! -name 'state.sqlite*' | wc -l)
	dst_n=$(find "$work/uploads" -type f | wc -l)
	[ "$src_n" -eq "$dst_n" ] ||
		die "uploads: $src_n file(s) here, $dst_n in the backup"
	say "uploads: $dst_n file(s)"
fi

# What was in it, in a form a person can read a year from now without this
# script. A backup nobody can identify is one nobody will trust enough to
# restore.
{
	echo "eqldb backup $stamp"
	echo "taken on $(hostname) from $here"
	echo
	[ -f "$work/state.sqlite" ] &&
		echo "uploaded_logs    $(sqlite3 "$work/state.sqlite" 'SELECT COUNT(*) FROM uploaded_logs')"
	[ -f "$work/state.sqlite" ] &&
		echo "uploaded_shots   $(sqlite3 "$work/state.sqlite" 'SELECT COUNT(*) FROM uploaded_shots')"
	echo "upload files     $(find "$work/uploads" -type f 2>/dev/null | wc -l)"
	echo "git HEAD         $(git -C "$here" rev-parse --short HEAD 2>/dev/null || echo '-')"
} > "$work/MANIFEST.txt"
say "wrote MANIFEST.txt"
mv "$work" "$dest"
say "published $dest"

# ---------------------------------------------------------------- rotate ---
# Oldest first, and only ever whole backups. Hardlinks mean deleting an old
# one does not delete the bytes a newer one still points at.
mapfile -t all < <(list_mine)
if [ "${#all[@]}" -gt "$BACKUP_KEEP" ]; then
	drop=$(( ${#all[@]} - BACKUP_KEEP ))
	for d in "${all[@]:0:$drop}"; do
		say "removing $d"
		rm -rf "$d"
	done
fi

# ------------------------------------------------------------ second copy ---
if [ -n "$BACKUP_HOST" ] && [ -n "$BACKUP_REMOTE_DIR" ]; then
	# Into `sqlite/`, not into the root -- named for the upload records'
	# engine, and kept so the copies already there stay one tree.
	# `pg-backup.sh` reads the same BACKUP_REMOTE_DIR out of the same
	# deploy.env and mirrors into `postgres/` beneath it; this rsync carries
	# `--delete`, so writing to the root would make the two timers take turns
	# removing each other's copies. One directory each, and --delete stays
	# inside it.
	say "copying to $BACKUP_HOST:$BACKUP_REMOTE_DIR/sqlite"
	rsync -a --delete --exclude '.*.partial' "$BACKUP_DIR/" "$BACKUP_HOST:$BACKUP_REMOTE_DIR/sqlite/" ||
		die "the second copy did not go to $BACKUP_HOST"
	remote=$(ssh -n "$BACKUP_HOST" "find '$BACKUP_REMOTE_DIR/sqlite/$stamp' -type f | wc -l" 2>/dev/null || echo 0)
	[ "$remote" -gt 0 ] || die "$BACKUP_HOST holds nothing under sqlite/$stamp"
	say "$BACKUP_HOST: $remote file(s) under sqlite/$stamp"
else
	echo "    note: no BACKUP_HOST set, so this is one machine's copy. A disk"
	echo "          is not a second machine."
fi

# An unpushed commit is unbacked-up work in the same way, and easier to
# forget because the working tree looks fine.
ahead=$({ git -C "$here" log --oneline @{u}..HEAD 2>/dev/null || true; } | wc -l)
[ "${ahead:-0}" -gt 0 ] &&
	echo "    note: $ahead commit(s) are not pushed. git push covers the code."

du_sh=$(du -sh "$dest" | cut -f1)
echo "==> $dest ($du_sh)"
echo "    verified by reading it back, not by exit code."
