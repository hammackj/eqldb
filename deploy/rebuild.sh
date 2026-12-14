#!/usr/bin/env bash
# Rebuild the database the site reads, from the build box's.
#
# This was `deploy.sh --publish` until 4 September, and until EQLDB-179 it
# carried this workstation's eqldb.sqlite up to the server. There is no
# eqldb.sqlite now: the build is PostgreSQL on eqldb-dev (tools/refresh.sh
# ingests there through deploy/worker.sh), so a rebuild is that box's `game`
# schema copied onto production's. deploy/pg-copy.sh does the copy and every
# gate; this names the direction, so the destructive one is the one you type.
#
# # When
#
# Rarely. A schema change, a disaster, or a first fill. The routine path is
# deploy/worker.sh --env deploy/deploy.env --client DIR --bundle FILE, which
# adds to what production holds instead of replacing it.
#
# A rebuild replaces it. A bundle ingested on production and never on the
# build box is a fact the copy does not have, and the rebuild deletes it --
# the failure EQLDB-190 fixed for editorial marks, across every table. The
# shrink comparison catches a table that got smaller; it cannot catch rows
# that were swapped for others of the same count. So before a rebuild, what
# production has ingested should have been ingested on the build box too.
#
# During the rebuild itself nothing can be ingested: the load holds the
# rebuild fence (eqldb_core::pg::REBUILD_FENCE) from before it reads the live
# schema until after the promote, and every eqldb-ingest that writes is
# refused while it does. A refused bundle stays waiting for the next worker
# run, which ingests it into the new schema (EQLDB-294).
#
# # What it keeps from the old script
#
#   * the installed eqldb-ingest must be this build, and no `.new` binary may
#     be pending: that binary carries schema.pg.sql and decides the shape of
#     the schema being filled. `--publish` once built game_next with the
#     previous deploy's binary, one deploy stale every time.
#   * a comparison over zero tables is a check that did not run, not a pass.
#   * smaller than what production serves is refused unless --allow-shrink.
#   * the counts again after the rename, against the name the site reads.
#   * the overlay laid back with --promote-content, then a restart.
#   * no credential on argv, on either machine.
#
# And what production's own box holds stays there: upload tokens and records,
# log progress and character profiles are carried from its live
# schema into the new one, never from the build box.
#
# Usage:
#   deploy/rebuild.sh                  copy eqldb-dev onto production
#   deploy/rebuild.sh --no-promote     build, load and verify game_next
#                                      beside production's live schema, and
#                                      stop; drop it afterwards
#   deploy/rebuild.sh --dry-run        export from the build box and say what
#                                      would travel; production untouched
#   --from FILE    the build box        [default deploy/deploy.dev.env]
#   --env FILE     the box rebuilt      [default deploy/deploy.env]
#   --allow-shrink promote a copy smaller than what the target serves
set -euo pipefail

cd "$(dirname "$0")/.."

from_env=deploy/deploy.dev.env
env_file=deploy/deploy.env
flags=()
while [ $# -gt 0 ]; do
	case "$1" in
	--from) shift; from_env=${1:?--from needs an env file} ;;
	--env) shift; env_file=${1:?--env needs an env file} ;;
	--dry-run | --no-promote | --allow-shrink) flags+=("$1") ;;
	*)
		echo "rebuild: unknown argument $1" >&2
		exit 2
		;;
	esac
	shift
done

exec deploy/pg-copy.sh --from "$from_env" --to "$env_file" "${flags[@]}"
