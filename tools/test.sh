#!/bin/sh
# Run the whole suite, on PostgreSQL.
#
# # Why this exists
#
# `cargo test --workspace` reports 420 passed. So does the same command with a
# database configured. The numbers are identical because a PostgreSQL test
# with no server *returns* rather than failing:
#
#     match Scratch::new($label) { Some(s) => s, None => { eprintln!(…); return } }
#
# which cargo counts as a pass. The `skipping:` line it prints goes to stderr,
# which cargo captures and discards for a test that passed. So twelve tests
# quietly did nothing and the summary said green.
#
# That is not hypothetical damage. `the_schema_builds_on_postgresql` asserted a
# five-table list against a seven-table schema, and
# `a_schema_at_step_one_upgrades_to_step_two` asserted a version number that
# had moved on. Both were red from the day the editorial marks landed until
# 4 September, through every "suite 405, green" in between.
#
# Since 23 Sep 2026 there is nothing left to skip. PostgreSQL is the only
# engine the tests stand on (EQLDB-179 phase 2): `Store::scratch` and
# `Site::scratch` open a throwaway schema on eqldb-dev, and without
# EQLDB_PG_TEST they fail rather than return. So this script's job is only to
# supply the credential without putting it on a command line.
#
# Usage:
#   tools/test.sh              everything, against deploy/deploy.pgtest.env
#   with EQLDB_PG_TEST exported   against your own database instead
set -eu

cd "$(dirname "$0")/.."

env_file=deploy/deploy.pgtest.env
# An EQLDB_PG_TEST already in the environment wins (EQLDB-267): anyone with
# their own throwaway PostgreSQL can run the suite without the maintainer's
# private file. Otherwise the file supplies it.
if [ -z "${EQLDB_PG_TEST:-}" ]; then
	[ -f "$env_file" ] || {
		echo "test: EQLDB_PG_TEST is unset and $env_file does not exist," >&2
		echo "      so the suite cannot run. Export EQLDB_PG_TEST as a" >&2
		echo "      postgresql:// URL to a database the tests may scribble on." >&2
		exit 1
	}
	# Sourced, never echoed: it holds a credential. Exported for cargo's
	# children rather than put on the command line -- /proc/<pid>/cmdline is
	# 0444 and this is the same rule the deploy scripts follow.
	set -a
	# shellcheck disable=SC1090
	. "$env_file"
	set +a
	: "${EQLDB_PG_TEST:?$env_file sets no EQLDB_PG_TEST}"
fi
export EQLDB_PG_TEST
echo "==> running everything on PostgreSQL"

out=$(mktemp)
trap 'rm -f "$out"' EXIT

status=0
# Eight at a time, not one per core. Every store test builds a whole scratch
# schema in one transaction, and eqldb-dev's Postgres keeps the default
# max_locks_per_transaction (64 per connection). At 32 threads a different
# 4-10 tests failed each run with `out of shared memory`, every one of them
# green alone; at 8 the suite passed whole (813, 10 Nov 2026).
cargo test --workspace -- --test-threads "${TEST_THREADS:-8}" >"$out" 2>&1 || status=$?

# `$7`, not `$6`. Splitting on [ ;] makes the `;` and the space after it two
# separators with an empty field between, so the failure count sits one field
# further along than it looks -- and `$6` is the empty string on every line,
# which sums to zero however many tests failed. That is not a hypothetical
# transcription slip: it reported "0 failed" over a failing doctest for a whole
# afternoon, because a wrong number looks exactly like a right one.
passed=$(grep -E '^test result' "$out" | awk -F'[ ;]' '{p+=$4} END {print p+0}')
failed=$(grep -E '^test result' "$out" | awk -F'[ ;]' '{f+=$7} END {print f+0}')

if [ "$status" != 0 ]; then
	grep -E '^(test .* FAILED|---- .* stdout)' "$out" | sed 's/^/    /'
	# Nothing ran: the build failed. Say why, rather than "0 passed, 0
	# failed", which is how a parser rename read on 17 Nov 2026.
	if [ "$passed" = 0 ] && [ "$failed" = 0 ]; then
		grep -E '^error' -A8 "$out" | head -40 | sed 's/^/    /'
	fi
	echo
	echo "==> $passed passed, $failed failed"
	exit "$status"
fi

echo "==> $passed passed, $failed failed"

# rustfmt, over this workspace's own crates and nothing else. Package by
# package rather than `cargo fmt --all`: with a local `[patch]` pointing the
# parser at ../eqlparser, `--all` formats -- and checks -- that repository
# too, which is not this one's to judge. The members are read from Cargo.toml so a
# new crate is checked the day it is added.
#
# Green since 12 Nov 2026. Until then nothing here had ever been through
# rustfmt; 62 of 69 files differed from it.
unformatted=""
for p in $(sed -n '/^members = \[/,/^\]/p' Cargo.toml | grep -o 'crates/[a-z-]*' | sed 's#crates/##'); do
	cargo fmt -p "$p" -- --check >/dev/null 2>&1 || unformatted="$unformatted $p"
done
if [ -n "$unformatted" ]; then
	echo "    rustfmt: not formatted:$unformatted -- run cargo fmt -p on each" >&2
	exit 1
fi
echo "    rustfmt: every workspace crate is formatted"

# The fail2ban filter, which cargo cannot check: the workspace has no regex
# crate, and asserting that an endpoint is *named* in the filter is a
# different question from whether the pattern matches what Caddy writes. A
# jail that matches nothing looks exactly like a jail with nothing to do.
python3 tools/check-jail-regex.py || exit 1

# And the deploy scripts, for a backtick the shell would run. Same shape as
# the jail: the SQL still reaches psql, so nothing reports a failure -- it is
# just no longer the SQL the file says. Found on production, in a comment, by
# reading the output rather than the exit code.
python3 tools/check-deploy-scripts.py || exit 1

# And the backup verifiers' verdicts, against fixtures with the transport
# stubbed: a restore pg_restore failed, or a backup missing the upload records
# its manifest names, must not pass (EQLDB-286, EQLDB-288).
python3 tools/check-pg-backup.py || exit 1

# And the SQLite backup's first run into a fresh root, with a state holding
# only bundles: it must write its manifest (EQLDB-312, EQLDB-313).
python3 tools/check-backup.py || exit 1

# And a client snapshot label taken twice: the reader restores only what the
# manifest kept (EQLDB-316).
python3 tools/check-snapshot-label.py || exit 1

# And a patch diff that could not compare spells is refused, not imported
# as a patch that changed none (EQLDB-318).
python3 tools/check-patch-import.py || exit 1

# And a credential with shell metacharacters survives every env file the
# deploy scripts write and source (EQLDB-325).
python3 tools/check-env-quoting.py || exit 1

# And a deploy that does not come up puts back the binaries, unit and env file
# it replaced, and the schema is checked before anything reaches the live
# tree (EQLDB-314).
python3 tools/check-deploy-rollback.py || exit 1

# And the refresh's per-log reports: two logs the client named alike must not
# share a report file, and a log taken out of the config must not leave one
# behind for the next run's merge (EQLDB-283).
python3 tools/check-refresh-reports.py || exit 1

# And the refresh config's paths, for a `~` the shell will not expand. Same
# shape again, one step further down: the file is there, `[ -f ]` says it is
# not, and the run reports a skip. That one cost `assets/item-ids.json` --- the
# committed copy of a record that cannot be rebuilt --- 149 ids over five days,
# saying so in its own output every run.
python3 tools/check-config-paths.py || exit 1

# And the size of every Rust file. main.rs was split once (EQLDB-84) and grew
# back to 16,098 lines before anyone measured it (EQLDB-204). The files still
# too big are listed in tools/file-size-limits.txt, each held to its size.
python3 tools/check-file-sizes.py --self-test > /dev/null || {
	python3 tools/check-file-sizes.py --self-test
	exit 1
}
python3 tools/check-file-sizes.py || exit 1

# And the check that reads a directory rather than a config. Its own selftest,
# because the thing it guards against is a log file nobody named, and a test
# that used this repository's config would only ever prove today's config is
# complete.
python3 tools/unlisted-logs.py --selftest > /dev/null || {
	python3 tools/unlisted-logs.py --selftest
	exit 1
}
echo "    unlisted logs: the directory check agrees with its own fixture"

# The announcement reader, against the shapes the game's own patch-notes pages
# have. Its own fixtures rather than the live site: a check that fetched seven
# URLs would fail on a network and pass on a page that had quietly changed its
# markup, which is the wrong way round for both.
#
# It earns the place. The first version matched the heading without `re.M` and
# then joined a bullet to the next non-blank line, and between them every one
# of the seven pages came back "nothing in it says which patch this is". The
# first bug got past a self-test that asked the single-line question --- the
# one that could not fail.
python3 tools/import-patch-notes.py --self-test > /dev/null 2>&1 || {
	python3 tools/import-patch-notes.py --self-test
	exit 1
}
echo "    patch notes: the announcement reader agrees with its own fixtures"

# And the item page's grade rules, which run in the browser and so nowhere in
# cargo. Checked against the client's +11 tooltip and the readings that
# fixed each rule; a slider off by one looks exactly like one that is right.
node tools/check-grade.js || exit 1

# And the AA collapse, whose whole correctness is which abilities it picks.
# The near miss it has to leave alone is `Intimidation` --- `[0, 5]`, a free
# first rank beside a bought second --- which every rule phrased in terms of
# the cost catches and the description rule does not.
python3 tools/drop-disabled-aa-ranks.py --self-test > /dev/null 2>&1 || {
	python3 tools/drop-disabled-aa-ranks.py --self-test
	exit 1
}
echo "    AA ranks: the toggle rule picks the toggles and leaves the grants"


# And the sentence this script cannot check, said out loud because the number
# above invites the opposite reading:
#
#   a test that ran is not a test that read a row.
#
# Same defect as the skip counting, one level in. There the test returned
# early and reported itself as passing; here it runs the whole way, compares
# SQLite's answer to PostgreSQL's, they agree, and both are empty. Eighteen
# comparisons in `both_engines_answer_the_same` were doing exactly that ---
# factions, quests, raids, servers, skills, the tradeskills and the expansion
# page among them --- green since the day the port landed, and none of them
# had put a row through the statement they exist to compare.
#
# There is no way to count that from out here: the emptiness lives in a
# fixture, and only the test knows what its fixture is meant to hold. It is
# checked where it can be, in the assertions themselves -- `same!` fails on an
# answer that reached no rows, and `misses!` is the way to say an empty answer
# is the point. This note exists so that "0 failed, 0 skipped" is not read as
# more than it is.
cat <<'TXT'

    A count of tests that ran is still not a count of reads that reached
    data. See `same!` and `misses!` in store/tests.rs for where that is
    actually enforced.
TXT
