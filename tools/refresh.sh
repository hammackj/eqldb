#!/bin/sh
# Rebuild the site from every source, in the order they depend on each other.
#
# The pipeline had grown to eight steps with an order you had to remember and
# a fifteen-flag export at the end, retyped by hand each run. That is a
# transcription error waiting to happen in a project whose whole argument is
# that transcription errors matter. Everything now lives in one config file
# and one command.
#
#   tools/refresh.sh eqldb.json
#
# What it does, and why in this order:
#
#   1. Read the log with eqldb-logscan. One pass writes drops, kills and the
#      bestiary into a history database built fresh each run, and the three
#      reports that once existed only inside a running parser: tradeskill
#      combines, the Sky chain, tasks.
#   2. Read the log again for the things the reader does not model — faction
#      by creature and zone, levels and rare marks from consider lines, and
#      the alternate advancement catalogue the client prints on request.
#      (These belong in eqlparser eventually; see the tools' own headers.)
#   3. Read the client's other dumps: item ids from an inventory, categories
#      and requirements from the achievement window.
#   4. Read the game's own spell database and icon sheets, if a game
#      directory is configured. These are the client's files rather than
#      anybody's observations, so they bypass the bundle entirely.
#   6. Export one bundle, and ingest it with the client's tables on the build
#      box -- eqldb-dev's PostgreSQL, through deploy/worker.sh. There is no
#      local database any more (EQLDB-179): what used to be eqldb.sqlite here
#      is the `game` schema there, and its site on :8780 is what serve.sh was.
#
# The wiki AA catalogue is not refreshed here. It is somebody else's page,
# changes rarely, and its output is committed — run tools/import-aa.py by hand
# when it needs updating.
set -eu

CONFIG="${1:-eqldb.json}"
[ -f "$CONFIG" ] || { echo "refresh: no config at $CONFIG" >&2; exit 1; }

# A top-level key, with `~` expanded, for the same reason `intake` does it.
#
# The tilde was fixed in `intake` and not here, because the five paths that
# had gone missing were all in that block. `item_ids` is top level and had the
# same literal `~`, so `[ -f "~/.config/eqlparser/item-ids.json" ]` was false
# on a machine where the file was plainly there, and the mirror step reported
# itself skipped every run since.
#
# It was `skip_asset` rather than `skip`, so the bundle was correct throughout
# -- `eqldb-export` expands the tilde itself and read the record fine, 2,189
# ids under 2,263 names. What went stale is `assets/item-ids.json`, the
# committed copy that exists precisely because 523 of those ids came out of
# dumps the client has since overwritten and cannot be read again.
field() {
    python3 -c "import json,os,sys;v=json.load(open(sys.argv[1])).get(sys.argv[2],'') or '';print(os.path.expanduser(v) if isinstance(v,str) and v else '')" \
        "$CONFIG" "$1"
}

# A key inside the `intake` block: where a screenshot pass leaves its batch.
# A path out of the config's `intake` block, with `~` expanded.
#
# The shell expands a tilde it sees written down and never one that arrives in
# a variable, so `"item_facts": "~/Pictures/..."` came back as a literal `~`,
# every `[ -f ]` below failed, and the step was skipped. The example config
# this repository ships writes exactly that for all five of its intake paths,
# so anybody starting from it silently got no tooltips, no icon picks and no
# item ids -- reported as a skip rather than as an error, which is the honest
# half of it and not much comfort.
#
# Expanded here, in the python that already reads the file, because that is the
# one place every caller goes through.
intake() {
    python3 -c "import json,os,sys;v=(json.load(open(sys.argv[1])).get('intake') or {}).get(sys.argv[2],'') or '';print(os.path.expanduser(v) if v else '')" \
        "$CONFIG" "$1"
}

# Everything this run decided not to do, said once at the end.
#
# The pipeline used to skip a missing source in silence -- every optional
# step is an `if [ -f ]` -- so a rebuild that quietly left out half the
# sources looked exactly like a rebuild that had everything. That is how the
# database ended up with 271 item readings while 602 sat on disk, and how a
# source-less export deleted 396 achievements without a word. A skip is now a
# line of output.
# Two kinds of skipped source, and the difference decides whether anybody has
# to do something about it.
#
# `skip` is for a source the bundle carries from this run's own work. A bundle
# replaces everything its contributor previously asserted, so one that did not
# arrive has been *removed* from the database rather than left alone. That is
# the loud case, and it is the default: a skip added later without thinking
# about which kind it is lands here, which is the safe way round.
#
# `skip_asset` is for a source that reaches the bundle from a committed asset.
# The batch is what is missing, not the data: the export still reads
# `assets/item-facts.json` and the tooltips in it are still published. The
# 2 September refresh refused a short zone-roster dump and said all 98 zones
# were "absent from the database now"; they were not, and the roster stood at
# 98 either side of the run. Saying so is the whole point of the split.
SKIPPED=""
SKIPPED_KEPT=""
skip() {
    echo "    skipping: $1" >&2
    SKIPPED="$SKIPPED
  $1"
}
skip_asset() {
    echo "    skipping: $1" >&2
    SKIPPED_KEPT="$SKIPPED_KEPT
  $1"
}

LOG=$(field log)
DUMP=$(field inventory_dump)
WORK=$(field work_dir);    WORK=${WORK:-build}
# The deploy env of the box the build lands in. eqldb-dev by default; any
# deploy env works, since the ingest is the one worker.sh runs everywhere.
BUILD_ENV=$(field build_env); BUILD_ENV=${BUILD_ENV:-deploy/deploy.dev.env}
[ -f "$BUILD_ENV" ] || { echo "refresh: no build env at $BUILD_ENV" >&2; exit 1; }
if [ -n "$(field database)" ]; then
    echo "refresh: $CONFIG names a \"database\"; the build is PostgreSQL on the" >&2
    echo "         box build_env names (default deploy/deploy.dev.env) and" >&2
    echo "         nothing reads a local file any more. Remove the key." >&2
    exit 1
fi
GAME=$(field game);        GAME=${GAME:-unknown}
BUNDLE=$(field out);       BUNDLE=${BUNDLE:-eqldb-bundle.json}
GAMEDIR=$(field game_dir)
RECIPES=$(field recipes)

mkdir -p "$WORK"
here=$(cd "$(dirname "$0")/.." && pwd)
# Every configured log is read on every run, so the history is built from
# scratch rather than added to. Removing it is what makes that true: an
# accumulating one keeps rows for a log the config no longer lists, which is
# exactly the staleness this replaced. Both files accumulate across the
# per-log reads, so both have to start empty or a rebuild inherits the last
# run's answers.
rm -f "$WORK/history.db" "$WORK/skills.json"
# And every per-log report a previous run left (EQLDB-283). They are named for
# the log that wrote them, so a log taken out of the config left its files
# behind -- and the globbed merges below picked them up: a source removed from
# the config kept its forage in the bundle. Only this run's logs write here.
for kind in players faction consider aa-dump sky tasks tradeskills quests carto spots forage; do
    rm -f "$WORK/$kind".*.json
done
export_bin="$here/target/release/eqldb-export"
[ -x "$export_bin" ] || export_bin="$here/target/debug/eqldb-export"
SCANNER="$here/target/release/eqldb-logscan"
[ -x "$SCANNER" ] || SCANNER="$here/target/debug/eqldb-logscan"
if [ ! -x "$SCANNER" ]; then
    echo "refresh: no eqldb-logscan at $SCANNER -- run cargo build --release" >&2
    exit 1
fi

# One log, start to finish: read it, then read what the reader does not model.
# Called once per configured log, because a contributor may play more than one
# game and the two do not share a loot table.
#
# There used to be a second way to do this: start eqlparserd on the log, poll a
# port until it answered, interview its API, stop it, then poll again waiting
# for the port to come back. That is gone. `eqldb-logscan` reads the log in
# this process, and EQLDB-71 established that it reproduces the daemon's own
# saved reports for the same log -- every tradeskill section equal, 95 Sky
# quests agreeing on names, completions, transcribed lines and items, and 6
# tasks with 114 achievements.
#
# Gone with it: a port guard, two poll loops, a SIGINT-then-SIGTERM escalation
# and a `trap`. Every one of them existed because a second process had to. The
# comments explaining their hazards are gone too -- a comment describing a
# failure that can no longer happen is a trap for the next reader.
parse_one_log() {
    log=$1; game=$2; tag=$3; gamedir=$4
    echo "==> reading $(basename "$log") as $game"
    # Straight into $WORK under the per-log names the merge below expects.
    # The book is what names the tradeskill of a combine that never skilled
    # you up; the parser no longer ships one (eqlparser 8993725).
    if [ -n "$RECIPES" ]; then
        "$SCANNER" --recipes "$RECIPES" --emit "$WORK" --tag "$tag" --game "$game" "$log" || exit 1
    else
        "$SCANNER" --emit "$WORK" --tag "$tag" --game "$game" "$log" || exit 1
    fi

    # The roster, faction and considers are already written: eqldb-logscan
    # produces all three from the same pass, one read of a 161 MB log rather
    # than four. `import-players.py`, `import-faction.py` and
    # `import-consider.py` stay in tools/ for a contributor running them by
    # hand -- each was checked against its collector on the real log before
    # the switch, and considers and faction match row for row while the
    # roster finds three people the script missed.

    echo "==> reading the AA listing from the log"
    # --class is not passed: the class comes from the /say AA: marker
    # beside each listing in the log, so one log can carry sixteen of
    # them. A log recorded before that convention needs the flag by hand.
    python3 "$here/tools/import-aa-dump.py"  "$log" --game "$game" -o "$WORK/aa-dump.$tag.json"
}

# Each configured log in turn, into one shared history database. The parser
# keys its rows per source log and per game, so a second log adds to the
# history rather than replacing it.
LOGS=$(python3 - "$CONFIG" <<'EOF'
import hashlib, json, os, sys
c = json.load(open(sys.argv[1]))
rows = c.get("logs") or ([{"path": c["log"], "game": c.get("game", "unknown")}]
                         if c.get("log") else [])
for i, r in enumerate(rows):
    path = r["path"] if isinstance(r, dict) else r
    game = (r.get("game") if isinstance(r, dict) else None) or c.get("game", "unknown")
    # The stem and a digest of the whole path (EQLDB-283): the client names
    # every log eqlog_<Character>_<server>.txt, so two archived copies from two
    # folders share a stem, and with it every per-log report file.
    stem = os.path.basename(path)[:-4] if path.endswith(".txt") else f"log{i}"
    tag = stem + "-" + hashlib.sha256(os.path.abspath(path).encode()).hexdigest()[:8]
    gdir = (r.get("game_dir") if isinstance(r, dict) else None) or c.get("game_dir", "")
    print(f"{path}\t{game}\t{tag}\t{gdir}")
EOF
)
# What the config does not name.
#
# `logs` above is a claim about the disk and nothing checked it. On 9 Sep the
# config named three logs and the directory held five, so 6.2 MB of the
# previous day's play under a second character had never reached the history
# database, the bundle or the site -- and every report this script prints is
# about the logs it read, so none of them could say so.
#
# A warning and not a refusal: a log left out on purpose is legitimate, and a
# refresh that stopped because somebody has an old character would be worse
# than the silence. `exclude_servers` keeps the deliberate ones quiet.
#
# Before the parse, so it is on screen while there is still time to stop and
# add one, rather than after twenty minutes of reading the wrong three.
python3 "$here/tools/unlisted-logs.py" "$CONFIG" || true

TAGS=""
REPORT_TAGS=""
# One log path per line. A file rather than a variable because the paths have
# spaces in them -- the client installs under "EverQuest Legends" -- and this
# is /bin/sh, which has no arrays to keep them separate with.
LOG_PATHS="$WORK/logpaths"
: > "$LOG_PATHS"
if [ -n "$LOGS" ]; then
    OLDIFS=$IFS
    IFS='
'
    for row in $LOGS; do
        IFS=$(printf '\t') read -r lpath lgame ltag lgamedir <<ROW
$row
ROW
        IFS='
'
        [ -f "$lpath" ] || { echo "refresh: no log at $lpath" >&2; continue; }
        parse_one_log "$lpath" "$lgame" "$ltag" "$lgamedir"
        TAGS="$TAGS $ltag"
        # The sky, task and tradeskill reports carry no game, so the export
        # cannot leave another game's out; only this game's logs are merged
        # into them (EQLDB-279). Every other kind is tagged per row.
        if [ "$(python3 -c "import sys;a={'eq':'everquest','everquest':'everquest','classic':'everquest','eql':'everquest-legends','legends':'everquest-legends','everquest-legends':'everquest-legends'};print(a.get(sys.argv[1].strip().lower(),''))" "$lgame")" = everquest-legends ]; then
            REPORT_TAGS="$REPORT_TAGS $ltag"
        fi
        printf '%s\n' "$lpath" >> "$LOG_PATHS"
    done
    IFS=$OLDIFS

    # One file per kind again. Each importer aggregates within a log; this
    # concatenates across them, which is safe because every row already
    # carries the game it belongs to — stamped per log, so a Firiona Vie
    # faction hit cannot be filed as a Legends one.
    echo "==> merging what the logs gave up"
    for kind in players faction consider aa-dump; do
        python3 "$here/tools/merge-imports.py" --out "$WORK/$kind.json" \
            $(for t in $TAGS; do printf '%s ' "$WORK/$kind.$t.json"; done)
    done

    # And the three reports that used to exist only inside a running daemon.
    # These are per log too, and were once written to one filename each with
    # the last log read winning -- so a refresh ended by replacing freeport's
    # Sky record, 58 completions and 95 giver transcripts, with halas's empty
    # one. Merging is per kind and not a concatenation; see the tool's header.
    echo "==> merging the per-log reports"
    for kind in sky tasks tradeskills; do
        [ -n "$REPORT_TAGS" ] || { skip "$kind: no EverQuest Legends log in the config"; continue; }
        python3 "$here/tools/merge-reports.py" --kind "$kind" --out "$WORK/$kind.json" \
            $(for t in $REPORT_TAGS; do printf '%s ' "$WORK/$kind.$t.json"; done)
    done

    # Skill ceilings, from every log at once rather than one file per log.
    #
    # Deliberately not merged like the four above. A skill row is the highest
    # value anybody has been seen to reach, so combining two logs means taking
    # the larger — and merge-imports.py concatenates without deduplicating, by
    # design, leaving identity to the export and the ingest. The ingest keys
    # skills_seen on (contributor, skill) and does INSERT OR REPLACE, so a
    # concatenated list resolves to *the last one written*, not the highest.
    # A short alt session would then quietly lower Meditate from 275 to
    # whatever that character had.
    #
    # import-skills.py already takes the maximum across every log handed to
    # it, which is the whole reason it accepts more than one.
    # `import-skills.py` stays in tools/ for a contributor running it by hand;
    # it takes the maximum across every log handed to it, which is the whole
    # reason it accepts more than one.
    echo "==> skill ceilings came from the log read"
fi

ACHIEVEMENTS=$(field achievement_dump)
if [ -n "$ACHIEVEMENTS" ] && [ -f "$ACHIEVEMENTS" ]; then
    echo "==> reading the achievement window"
    python3 "$here/tools/import-achievements.py" "$ACHIEVEMENTS" --game "$GAME" \
        -o "$WORK/achievements.json"
fi

# Item ids and the icons the client states, from eqlparserd's record.
#
# Three folds used to live here: one inventory dump at a time from a list of
# paths in the config, an accumulating asset built from those, and a reader
# for the loot filter. All three are gone. `eqlparserd` watches the game
# folder itself and keeps one accumulated record of every id it has ever read
# out of an inventory dump or a loot filter, and `eqldb-export --item-ids`
# carries it into the bundle along with the icons the filter states.
#
# Watching beats being told: the config named two inventory dumps while three
# had been folded, and a fourth character's dump and filter had been sitting
# unread on disk. A list of paths maintained by hand drifts from the folder it
# describes, and nothing says when it has.
#
# The record is not derived. An id read out of a dump the client has since
# overwritten cannot be recovered by rescanning anything -- 523 of the 1,995
# on file are in exactly that state -- so `assets/item-ids.json` keeps a
# committed copy of it. That is a mirror, not a source: the record itself
# lives beside eqlparser's other unrebuildable files, and this is the copy
# that survives the machine.
ITEM_IDS=$(field item_ids)
if [ -n "$ITEM_IDS" ] && [ -f "$ITEM_IDS" ]; then
    echo "==> mirroring the item id record into assets"
    cp "$ITEM_IDS" "$here/assets/item-ids.json"
else
    skip_asset "item ids: no item_ids record at ${ITEM_IDS:-<unset in the config>}"
fi

# Icons a person picked by eye, from `icon-picker.html`.
#
# This ran by hand until now, which meant a pick file sitting on disk did
# nothing until somebody remembered it -- and a source quietly not read looks
# exactly like a source with nothing in it. That is the shape of every problem
# this pipeline has had, so it is a step rather than a habit.
#
# The ranking is unchanged -- filter > pick > matcher. A pick beats a match
# because a person comparing two pictures answers the question a score
# estimates, and it loses to the filter because that is the client stating the
# number in its own file. What changed is where the top of that order is
# enforced: `eqldb-export` applies the record's stated icons over whatever
# this asset holds, rather than a loot-filter reader rewriting the asset
# first. `import-icon-picks.py` still refuses to overwrite a row whose
# evidence names an `LF_*.ini`, which is the same rule from the other side.
INTAKE_PICKS=$(intake icon_picks)
if [ -n "$INTAKE_PICKS" ] && [ -f "$INTAKE_PICKS" ]; then
    echo "==> folding hand-picked icons into assets"
    python3 "$here/tools/import-icon-picks.py" "$INTAKE_PICKS" \
        -o "$here/assets/item-icons.json"
elif [ -n "$INTAKE_PICKS" ]; then
    skip_asset "icon picks: no file at $INTAKE_PICKS"
else
    skip_asset "icon picks: no intake.icon_picks in the config"
fi


# Map markers, from the eqmaps label store. That project owns the walking and
# the map geometry; this reads the observations it wrote down and carries them
# in the bundle like any other. The SVGs come across as assets in the same
# step, since a marker with no picture under it is not much use.
#
# Two sources, one list. The label store is a file somebody edits; the
# cartographer blocks are the same fact written down in game, at the spot,
# with a tag, a hail, a /loc and a /who. Neither replaces the other -- the
# store holds markers walked before the convention existed -- so both are
# read and merged.
MARKER_PARTS=""
LABEL_STORE=$(field label_store)
if [ -n "$LABEL_STORE" ] && [ -d "$LABEL_STORE" ]; then
    echo "==> reading map markers from the label store"
    python3 "$here/tools/import-labels.py" "$LABEL_STORE" --game "$GAME" \
        -o "$WORK/labels.store.json"
    MARKER_PARTS="$MARKER_PARTS $WORK/labels.store.json"
fi

# The markers the player walked to and wrote down. Written already in self
# mode, by the same pass; the tag is the log's stem on both sides, so the
# merge below reads the same filenames either way.
echo "==> map markers came from the log read"
for t in $TAGS; do
    [ -f "$WORK/carto.$t.json" ] && MARKER_PARTS="$MARKER_PARTS $WORK/carto.$t.json"
done

if [ -n "$MARKER_PARTS" ]; then
    # shellcheck disable=SC2086
    python3 "$here/tools/merge-imports.py" -o "$WORK/labels.json" $MARKER_PARTS
else
    skip "map markers: no label store and no logs"
fi

# Where creatures were standing when they died. Written by the log scan in
# both modes, one file per log, merged here the way the markers above are.
#
# Not markers, and not merged with them: a marker is one curated pin somebody
# decided was worth drawing, a spot is every kill that happened to have a
# `/loc` beside it. See bundle::CreatureSpotRow.
SPOT_PARTS=""
for t in $TAGS; do
    [ -f "$WORK/spots.$t.json" ] && SPOT_PARTS="$SPOT_PARTS $WORK/spots.$t.json"
done
if [ -n "$SPOT_PARTS" ]; then
    # shellcheck disable=SC2086
    python3 "$here/tools/merge-imports.py" -o "$WORK/spots.json" $SPOT_PARTS
    echo "==> $(python3 -c 'import json,sys; print(len(json.load(open(sys.argv[1]))["spots"]))' "$WORK/spots.json" 2>/dev/null || echo 0) creature spot(s)"
else
    skip "creature spots: no log has a /loc beside a kill yet"
fi

# What forage yielded, per zone. Written by the log scan for every log, with
# or without any forage in it, so the export can say it looked -- see
# EQLDB-250. The config names build/forage.json, so a run that merged nothing
# must still leave that file behind or the export fails on a missing path.
FORAGE_PARTS=""
for t in $TAGS; do
    [ -f "$WORK/forage.$t.json" ] && FORAGE_PARTS="$FORAGE_PARTS $WORK/forage.$t.json"
done
# shellcheck disable=SC2086
python3 "$here/tools/merge-imports.py" -o "$WORK/forage.json" $FORAGE_PARTS
echo "==> $(python3 -c 'import json,sys; print(len(json.load(open(sys.argv[1])).get("zones", [])))' "$WORK/forage.json" 2>/dev/null || echo 0) foraged zone(s)"

SITE_MAPS=$(field site_maps)
if [ -n "$SITE_MAPS" ] && [ -d "$SITE_MAPS" ]; then
    echo "==> copying zone maps into assets"
    mkdir -p "$here/assets/maps"
    cp "$SITE_MAPS"/*.svg "$here/assets/maps/" 2>/dev/null || true
    echo "  $(ls "$here/assets/maps" | wc -l) zone map(s) in assets/maps"
fi

# The game's own spell database, and the icons that go with it. Not part of
# the bundle: the files ship with the client and are identical on every
# machine, so there is nobody to attribute them to. Skipped unless a game
# directory is configured, since that is where they live.
# One spell database per game, not one per log: the two clients ship
# different files, and a contributor with characters on both needs both
# loaded. Deduplicated by game so four EverQuest logs read the same 70,963
# rows once.
SPELL_GAMES=""
if [ -n "$LOGS" ]; then
    OLDIFS=$IFS
    IFS='
'
    for row in $LOGS; do
        IFS=$(printf '\t') read -r lpath lgame ltag lgamedir <<ROW
$row
ROW
        IFS='
'
        [ -n "$lgamedir" ] || lgamedir=$GAMEDIR
        [ -n "$lgamedir" ] && [ -f "$lgamedir/spells_us.txt" ] || continue

        # Directories are named for the game SLUG, not the config's token.
        # The config may say "eql" where the database and every URL say
        # "everquest-legends"; naming the icon directory after the token
        # served a 404 for every Legends spell icon while EverQuest's worked.
        gslug=$(python3 -c "import sys;a={'eq':'everquest','everquest':'everquest','classic':'everquest','eql':'everquest-legends','legends':'everquest-legends'};print(a.get(sys.argv[1].strip().lower(),sys.argv[1]))" "$lgame")
        case " $SPELL_GAMES " in *" $gslug "*) continue ;; esac
        SPELL_GAMES="$SPELL_GAMES $gslug"

        echo "==> reading the spell database for $gslug"
        python3 "$here/tools/import-spells.py" "$lgamedir" --game "$lgame" \
            -o "$WORK/spells.$gslug.json"
        # Icons are keyed on the spell id and the two games number them
        # differently, so each client's sheets go to their own directory.
        if [ -d "$lgamedir/uifiles" ]; then
            python3 "$here/tools/extract-spell-icons.py" "$lgamedir" \
                -o "$here/assets/spells/$gslug"
        fi

        # The client's own achievement and faction tables. Not the same thing
        # as the two importers further up: those read what one character has
        # done and which factions one log saw move, which is progress. These
        # read what the game defines, which is a fact about the game and does
        # not depend on anybody having played.
        #
        # Both games ship them and both were being loaded by hand, so a
        # database rebuilt from scratch came up with EverQuest's 6,574
        # achievements and none of Legends' 865.
        if [ -d "$lgamedir/Resources/Achievements" ]; then
            python3 "$here/tools/import-achievements-client.py" \
                --resources "$lgamedir/Resources" --game "$lgame" \
                -o "$WORK/achievements-client.$gslug.json"
        fi
        if [ -d "$lgamedir/Resources/Faction" ] && [ -f "$lgamedir/dbstr_us.txt" ]; then
            python3 "$here/tools/import-faction-client.py" \
                --resources "$lgamedir/Resources" --dbstr "$lgamedir/dbstr_us.txt" \
                --game "$lgame" -o "$WORK/faction-client.$gslug.json"
        fi
    done
    IFS=$OLDIFS
fi

# Which zones the game has, from its own achievement window.
#
# The window, NOT the client's resource files. The client ships both games'
# achievement tables, so its list carries 140 zones including 14 Kunark and
# 12 Velious — zones EverQuest has and Legends does not. The window shows
# what this game actually gives: 92 zones, no Kunark, no Velious.
#
# It lists unearned achievements too, so nothing is lost by preferring it.
if [ -f "$WORK/achievements.json" ]; then
    echo "==> reading the zone roster from the achievement window"
    # Allowed to refuse, and the rebuild goes on with the roster already on
    # disk. The importer turns back a dump that names fewer zones than the
    # file it would replace -- a window dumped with categories still
    # collapsed is short rather than wrong-looking -- and that is a reason to
    # keep the good file, not a reason to abandon the whole run. `set -e`
    # would have made it one.
    if ! python3 "$here/tools/import-zone-roster.py" "$WORK/achievements.json" \
        -o "$here/assets/zone-roster.json"; then
        skip_asset "zone roster: the dump was refused; assets/zone-roster.json is unchanged"
    fi
else
    skip_asset "zone roster: no achievement window dump was read this run"
fi

# ---------------------------------------------------------------- intake
#
# What a screenshot pass produced, folded into the assets the export reads.
#
# This step did not exist, and its absence was the largest hole in the
# pipeline. Everything derived from a log has been wired in from the start,
# but everything derived from a *screenshot* arrived as a file in somebody's
# home directory and got into `assets/` only when a person remembered to copy
# it. Nothing reported the gap, so the way to discover it was to notice the
# site was wrong.
#
# The batch files are the authority for their own contents; `assets/` is the
# accumulated copy this repository commits, and the database follows from
# that. Both hops now happen here.
INTAKE_FACTS=$(intake item_facts)
if [ -n "$INTAKE_FACTS" ] && [ -f "$INTAKE_FACTS" ]; then
    echo "==> folding transcribed item tooltips into assets"
    python3 "$here/tools/import-item-facts.py" "$INTAKE_FACTS" \
        -o "$here/assets/item-facts.json"
elif [ -n "$INTAKE_FACTS" ]; then
    skip_asset "item tooltips: no batch at $INTAKE_FACTS"
else
    skip_asset "item tooltips: no intake.item_facts in the config"
fi

# The Actions window's abilities. Already in the shape the export wants, so
# this is a copy rather than a fold -- there is one capturing pass and no
# second batch to merge with. If that ever stops being true this needs the
# same treatment as the item facts.
INTAKE_ABIL=$(intake abilities)
if [ -n "$INTAKE_ABIL" ] && [ -f "$INTAKE_ABIL" ]; then
    echo "==> taking in the Actions window abilities"
    cp "$INTAKE_ABIL" "$here/assets/abilities.json"
    python3 -c "import json,sys;d=json.load(open(sys.argv[1]));print('    %d ability(s)' % len(d['abilities']))" \
        "$here/assets/abilities.json"
elif [ -n "$INTAKE_ABIL" ]; then
    skip_asset "abilities: no batch at $INTAKE_ABIL"
fi

# The AA window's categories are deliberately NOT folded here.
#
# That pass writes a finished bundle rather than an asset, and a bundle cannot
# be ingested beside another from the same contributor: ingest deletes all
# thirty of a contributor's tables first, so loading an AA-only bundle as
# `hammackj` would take the drops, kills and achievements with it. So its
# readings are merged into the wiki catalogue the export already reads.
#
# The merge is conservative in one direction only — it can fill a gap and can
# never replace something with less. The window shows one character's view at
# the rank they own, so its costs are mostly null and its descriptions cover
# one rank; preferring it wholesale would blank 129 known prices. See the
# tool's own header.
INTAKE_AAWIN=$(intake aa_window)
if [ -n "$INTAKE_AAWIN" ] && [ -f "$INTAKE_AAWIN" ]; then
    echo "==> AA window readings"
    python3 "$here/tools/merge-aa-window.py" "$INTAKE_AAWIN" \
        -o "$here/assets/aa.json"
fi

# The Disabled ranks, which the 9 September 2026 patch removed from the game.
#
# Unconditional and after the merge, because both sources describe the game
# as it was when they were written: the wiki catalogue was transcribed while
# the toggles still spent a rank to switch themselves off, and a window
# capture taken before the patch shows the same. Running it here rather than
# by hand is the rule this pipeline keeps re-learning --- a step somebody has
# to remember is a step that quietly does not happen, and a source not read
# looks exactly like a source with nothing in it.
#
# It is inert once the catalogue is re-read from a patched client: there will
# be no zero-cost rank on a toggleable ability left to take off.
echo "==> AA disable ranks"
python3 "$here/tools/drop-disabled-aa-ranks.py" -o "$here/assets/aa.json"

# What the packet collector has seen (norrlog-collect), into the same two
# assets. After the screenshot intake and the AA window, because both are
# gap-fillers behind them: an item read from a screenshot keeps that reading,
# and an AA cost the catalogue states is never replaced. Absent store, absent
# step -- the collector runs on one machine and the assets carry the rest.
CAPTURE_STORE="$HOME/.local/share/norrlog-collector/collected.sqlite"
if [ -f "$CAPTURE_STORE" ]; then
    echo "==> packet capture: AA ranks"
    EQL_GAME_DIR="$GAMEDIR" python3 "$here/tools/merge-aa-capture.py" -o "$here/assets/aa.json"
    echo "==> packet capture: item records"
    EQL_GAME_DIR="$GAMEDIR" python3 "$here/tools/import-capture-items.py" --fold "$here/assets/item-facts.json"
else
    skip_asset "packet capture: no store at $CAPTURE_STORE"
fi

echo "==> exporting"
# The history is the one just written beside the reports. `--history` still
# exists as a flag because the path is `$WORK`-relative and the export has no
# other way to be told; what has gone is the config key that used to point it
# at eqlparser's own database in ~/.config, which was the last line here that
# knew where another program keeps its data.
"$export_bin" --config "$CONFIG" --history "$WORK/history.db"

echo "==> ingesting on the build box ($BUILD_ENV)"
# The bundle first and then the client's tables, in the order they depend on
# each other -- `--spells` replaces `spells` wholesale, and `--wiki-spells`
# and `--unobtainable` write columns on those rows, so they follow it every
# time; worker.sh refuses to ship a spell file without both. Then what each
# patch changed. These were seven commands against eqldb.sqlite here; they
# are the same seven, run beside the database rather than across the LAN,
# where one round trip per row makes an ingest take minutes.
#
# Forgetting the tag steps is silent: nothing errors and no page 404s; the
# site just shows a different number of spells than it should, and 822 looks
# like a plausible spell count rather than a symptom.
"$here/deploy/worker.sh" --env "$BUILD_ENV" --client "$WORK" --bundle "$BUNDLE"

# What this run left out, said plainly at the end.
#
# Last rather than only in passing, because the interesting output of a
# rebuild is not what it did -- that is visible on the site -- but what it
# could not do. A skip that scrolls past mid-run reads as progress.
if [ -n "$SKIPPED" ]; then
    echo
    echo "refresh: finished, and these sources are now MISSING from the site:"
    echo "$SKIPPED"
    echo
    echo "  Each is carried in the bundle from this run's own work, and a"
    echo "  bundle replaces everything its contributor previously asserted."
    echo "  So a source skipped this time has been removed rather than left"
    echo "  alone, whether or not it was there before. This is the list worth"
    echo "  doing something about."
fi
if [ -n "$SKIPPED_KEPT" ]; then
    echo
    echo "refresh: these sources had no new batch, and what they hold still stands:"
    echo "$SKIPPED_KEPT"
    echo
    echo "  Each of these reaches the bundle from a committed asset rather"
    echo "  than from the input that was missing, so the export published"
    echo "  what was already there. Nothing was lost; there was simply"
    echo "  nothing new to fold in."
fi
if [ -z "$SKIPPED" ] && [ -z "$SKIPPED_KEPT" ]; then
    echo
    echo "refresh: every configured source was included."
    echo
    echo "  Configured. Whether the config names everything on the disk is a"
    echo "  different question, and the answer to that one is above."
fi

