#!/bin/bash
# Where a page's milliseconds go, asked of PostgreSQL rather than of the code.
#
# Copy this to the server and run it there:
#
#     scp tools/profile-pages.sh deploy@test-box:/tmp/
#     ssh deploy@test-box /tmp/profile-pages.sh
#     scp deploy@test-box:/tmp/pgprofile.log .
#     tools/profile-report.py pgprofile.log
#
# Runs ON the box: the driver is round-trip bound, so a page timed through an
# SSH tunnel measures the tunnel. Logs every statement with its duration --
# real statements with real parameter values, which a hand-substituted
# EXPLAIN is only an approximation of -- then puts the setting back.
#
# `logging_collector` is off on this box, and on Debian that does not mean
# the journal: pg_ctlcluster redirects the postmaster's stderr into
# /var/log/postgresql/postgresql-17-main.log. Read that rather than turning
# the collector on, which would need a restart of the database to measure a
# web page.
set -euo pipefail

PAGES=("$@")
[ ${#PAGES[@]} -gt 0 ] || PAGES=(/ /items /achievements /quests /spells /about /patches)
PORT=${PORT:-8780}
OUT=${OUT:-/tmp/pgprofile}
LOGFILE=${LOGFILE:-/var/log/postgresql/postgresql-17-main.log}

restore() {
  sudo -u postgres psql -qc "ALTER SYSTEM RESET log_min_duration_statement" >/dev/null
  sudo -u postgres psql -qtAc "SELECT pg_reload_conf()" >/dev/null
  echo "==> logging put back"
}
trap restore EXIT

since=$(date '+%Y-%m-%d %H:%M:%S')
sudo -u postgres psql -qc "ALTER SYSTEM SET log_min_duration_statement = 0" >/dev/null
sudo -u postgres psql -qtAc "SELECT pg_reload_conf()" >/dev/null
sleep 1

: > "$OUT.pages"
for page in "${PAGES[@]}"; do
  # Warm first, unmeasured: the first request after a restart pays for
  # connection setup and plan caching, which is not what a reader waits for.
  curl -s -o /dev/null "http://127.0.0.1:$PORT$page"
  # Markers on BOTH sides of the measured request, not one before each.
  # A single marker per page looked right and was not: what falls between
  # two of them is the measured request AND the next page's warm-up, so
  # every count came out doubled and the database time exceeded the wall
  # time it was supposed to explain.
  sudo -u postgres psql -qtAc "SELECT 'PAGEMARK-start $page'" >/dev/null
  t0=$(date +%s%N)
  curl -s -o /dev/null "http://127.0.0.1:$PORT$page"
  t1=$(date +%s%N)
  sudo -u postgres psql -qtAc "SELECT 'PAGEMARK-end $page'" >/dev/null
  echo "$page $(( (t1 - t0) / 1000000 ))" >> "$OUT.pages"
done

sleep 1
# Debian's pg_ctlcluster points the postmaster's stderr at a file of its own
# whatever `log_destination` says, so with the collector off the statements
# land here and NOT in the journal -- which is where this looked for them
# first, and found nothing.
# Compared as a string rather than matched as one. `sed -n "/^$since/,$p"`
# needs a line that *starts with* that exact second, and a quiet database
# does not log one every second -- so the range matched nothing and the run
# came back with an empty log and a report that could not be built. Every
# line at or after `since`, with continuation lines of a multi-line statement
# carried along because they do not start with a timestamp of their own.
sudo awk -v since="$since" \
  '!go && substr($0, 1, 1) ~ /[0-9]/ && substr($0, 1, 19) >= since { go = 1 } go' \
  "$LOGFILE" > "$OUT.log"
echo "==> $(wc -l < "$OUT.log") log lines in $OUT.log, page times in $OUT.pages"
