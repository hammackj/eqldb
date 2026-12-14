#!/usr/bin/env python3
"""Turn an inventory dump into a character profile: what was worn, and as what.

`eqlparserd` reads the same file and deliberately throws away four of its five
columns, because it is answering a question about the *game* — which name goes
with which item ID — and where a thing sits in one player's bags is not part of
that answer.

This asks the other question. A profile is explicitly about one character on
one afternoon: what they had equipped, and which three classes they were
running when the picture was taken. That is not a fact about EverQuest Legends
and it does not belong in a contributed bundle; it is a personal page, kept
local, for showing a loadout in a video.

    Location                Name                                  ID     Count  Slots
    Any Slot                Enchanted Fine Steel Morning Star +4   5214   1      10
    Ear                     Diamondine Earring +5                 10165   1      10

The `Location` column travels verbatim. Deciding which locations mean "worn"
is left to `eqldb-ingest`, in Rust, beside the rest of the site's rules about
this game — so a location this script has never seen is data that arrived
rather than data that was dropped, and correcting the rule is a re-ingest
rather than a re-dump. What this does do is print every distinct location it
saw, because that list is the only way to find out what the client actually
writes.

# Where the loadout comes from

The dump does not say. The parser's history does: `levels`, `encounters` and
`boss_kills` each carry a `build` column holding the loadout in force —
`WAR/BRD/SHM` — against a timestamp. So the build is looked up by *time*: the
encounter or level bracketing the moment the dump was written, and failing
that the nearest one before it. Which of those it was, and how far away, is
recorded in the profile and shown on the page, because "the loadout at the
time" and "the loadout three days earlier" are worth telling apart.

The moment itself is the file's modification time unless `--taken-at` says
otherwise. The client writes no timestamp inside the file, and mtime is the
honest answer rather than a guessed one.

Usage:
    tools/import-profile.py Corwin_freeport-Inventory.txt \\
        [--history ~/.config/eqlparser/history.db] \\
        [--character Corwin] [--server freeport] \\
        [--taken-at 1786698375] [-o profile.json]
"""

import argparse
import csv
import datetime
import json
import os
import pathlib
import re
import sqlite3
import sys

# The grade rule, restated. It used to be borrowed from
# `tools/import-inventory.py` next door, so that "+5 is a grade but +40 is part
# of the name" was written once; that tool is gone, because reading item ids
# out of the client's dumps moved into `eqlparserd` -- see
# `eqlparser-core/src/itemids.rs`, which is where the rule now lives for
# everything that reaches the site.
#
# Copied rather than imported across two repositories, and small enough to
# read. What keeps it honest is that this script produces nothing the site
# ingests: a profile is one character on one afternoon, kept local, so a drift
# here shows up in a loadout page and not in the item table.
MAX_GRADE = 10
EMPTY = {"", "Empty"}
_GRADE = re.compile(r"^(?P<base>.*?)\s*\+(?P<grade>\d{1,2})$")


def split_grade(name):
    """Return (base name, grade). Grade 0 means the name carried no suffix."""
    m = _GRADE.match(name.strip())
    if not m:
        return name.strip(), 0
    grade = int(m.group("grade"))
    if not 1 <= grade <= MAX_GRADE:
        return name.strip(), 0
    return m.group("base").strip(), grade

# `Corwin_freeport-Inventory.txt`. The client names the file after the character
# and the server, which is exactly the pair a profile is keyed on, so it is
# worth reading rather than making the caller retype.
def from_filename(path):
    stem = pathlib.Path(path).stem
    for suffix in ("-Inventory", "-Equipment"):
        if stem.endswith(suffix):
            stem = stem[: -len(suffix)]
    character, _, server = stem.partition("_")
    return character or None, server or None


def when(text):
    """A timestamp, either unix seconds or an ISO date."""
    if text.isdigit():
        return int(text)
    try:
        return int(datetime.datetime.fromisoformat(text).timestamp())
    except ValueError:
        raise SystemExit(
            f"import-profile: {text!r} is neither unix seconds nor an ISO date"
        )


def build_at(history, character, server, taken_at):
    """The class loadout in force at `taken_at`, and where that came from.

    Three tables record it. They are asked in order of how precisely they pin
    a moment down: an encounter is minutes long, a level can be a whole
    evening, and a boss kill is an instant. A row whose interval contains the
    moment is an answer; otherwise the nearest row wins and the distance is
    reported, because a build from a week either side is a guess and should
    read as one.
    """
    if not pathlib.Path(history).exists():
        return None
    db = sqlite3.connect(f"file:{history}?mode=ro", uri=True)
    db.row_factory = sqlite3.Row

    sources = [
        ("encounter", "SELECT build, start AS a, end AS b, zone AS ctx FROM encounters"),
        ("level", "SELECT build, started AS a, ended AS b, '' AS ctx FROM levels"),
        ("boss kill", "SELECT build, timestamp AS a, timestamp AS b, boss AS ctx FROM boss_kills"),
    ]
    best = None
    for kind, sql in sources:
        try:
            rows = db.execute(
                sql + " WHERE character = ?1 AND server = ?2 AND build <> ''",
                (character, server),
            ).fetchall()
        except sqlite3.Error:
            # A history from an older parser may not have all three tables.
            continue
        for r in rows:
            a, b = r["a"], r["b"] or r["a"]
            if a <= taken_at <= b:
                db.close()
                return {
                    "build": r["build"],
                    "from": kind,
                    "context": r["ctx"] or "",
                    "away": 0,
                }
            away = a - taken_at if a > taken_at else taken_at - b
            if best is None or away < best["away"]:
                best = {
                    "build": r["build"],
                    "from": kind,
                    "context": r["ctx"] or "",
                    "away": away,
                }
    db.close()
    return best


def level_at(history, character, server, taken_at, build):
    """The level the client would print beside the name.

    `/who` shows the highest of the classes being run, so that is what this
    asks for: the best level among the classes in the build. `class_levels`
    holds every class the character has ever levelled -- six, for a character
    running three -- so taking its maximum outright would report a level from
    a class they are not currently wearing gear for.

    Falls back to the `levels` table, which counts time spent *at* a level and
    so tops out one short of the current one; that is a floor rather than an
    answer, and only used when there is nothing better.
    """
    if not pathlib.Path(history).exists():
        return 0
    db = sqlite3.connect(f"file:{history}?mode=ro", uri=True)
    try:
        codes = [c.strip() for c in build.split("/") if c.strip()]
        if codes:
            holes = ",".join("?" * len(codes))
            row = db.execute(
                f"SELECT MAX(level) FROM class_levels "
                f"WHERE character = ? AND server = ? AND at <= ? "
                f"AND class IN ({holes})",
                (character, server, taken_at, *codes),
            ).fetchone()
            if row and row[0]:
                return int(row[0])
        row = db.execute(
            "SELECT MAX(level) FROM levels WHERE character = ? AND server = ? "
            "AND started <= ?",
            (character, server, taken_at),
        ).fetchone()
        return int(row[0] or 0)
    except sqlite3.Error:
        return 0
    finally:
        db.close()


def main():
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("inventory")
    ap.add_argument("-o", "--out", default="profile.json")
    ap.add_argument("--history",
                    default=os.path.expanduser("~/.config/eqlparser/history.db"),
                    help="the parser's history, for the class loadout")
    ap.add_argument("--character", help="defaults to the name in the filename")
    ap.add_argument("--server", help="defaults to the server in the filename")
    ap.add_argument("--taken-at", help="unix seconds or an ISO date; "
                                       "defaults to the file's modification time")
    ap.add_argument("--build", help="state the loadout instead of looking it up")
    args = ap.parse_args()

    name, server = from_filename(args.inventory)
    character = args.character or name
    server = args.server or server
    if not character or not server:
        return fail("cannot tell which character this is. The filename is "
                    "normally Corwin_freeport-Inventory.txt; pass --character "
                    "and --server if it is not")

    taken_at = (when(args.taken_at) if args.taken_at
                else int(os.path.getmtime(args.inventory)))

    with open(args.inventory, encoding="utf-8", errors="replace") as f:
        rows = list(csv.DictReader(f, delimiter="\t"))
    if not rows or "Location" not in rows[0]:
        return fail("no Location column; is this an inventory dump?")

    gear, locations = [], {}
    for r in rows:
        item = (r.get("Name") or "").strip()
        slot = (r.get("Location") or "").strip()
        if item in EMPTY or not slot:
            continue
        base, grade = split_grade(item)
        if not base:
            continue
        raw_id = (r.get("ID") or "").strip()
        raw_count = (r.get("Count") or "").strip()
        raw_slots = (r.get("Slots") or "").strip()
        locations[slot] = locations.get(slot, 0) + 1
        gear.append({
            "slot": slot,
            "item": base,
            "grade": grade,
            # How many sockets the piece has. Kept because a loadout is partly
            # about what is *not* filled in yet.
            "slots": int(raw_slots) if raw_slots.isdigit() else 0,
            # Absent rather than zero when the client wrote nothing: an item
            # with no ID is one this dump cannot name canonically, which is
            # different from an item whose ID is 0.
            "item_id": int(raw_id) if raw_id.isdigit() and raw_id != "0" else None,
            "count": int(raw_count) if raw_count.isdigit() else 1,
        })

    if not gear:
        return fail("every row was an empty slot; nothing to record")

    if args.build:
        found = {"build": args.build, "from": "stated", "context": "", "away": 0}
    else:
        found = build_at(args.history, character, server, taken_at)

    doc = {
        "note": (
            "One character's inventory on one afternoon: what was worn, and "
            "which classes were being run. Personal, not a fact about the "
            "game — this does not belong in a contributed bundle."
        ),
        "source": pathlib.Path(args.inventory).name,
        "game": "everquest-legends",
        "character": character,
        "server": server,
        "taken_at": taken_at,
        "build": (found or {}).get("build", ""),
        "build_from": (found or {}).get("from", ""),
        "build_context": (found or {}).get("context", ""),
        "build_away": (found or {}).get("away", 0),
        "level": level_at(args.history, character, server, taken_at,
                          (found or {}).get("build", "")),
        "gear": gear,
    }

    if args.out == "-":
        json.dump(doc, sys.stdout, indent=1, ensure_ascii=False)
        sys.stdout.write("\n")
    else:
        with open(args.out, "w", encoding="utf-8") as fh:
            json.dump(doc, fh, indent=1, ensure_ascii=False)
            fh.write("\n")

    stamp = datetime.datetime.fromtimestamp(taken_at).isoformat(" ", "seconds")
    say(f"{character} on {server}, {stamp}: {len(gear)} row(s) -> {args.out}")
    if found and found["build"]:
        if found["away"] == 0:
            say(f"  loadout {found['build']} ({found['from']} at the time)")
        else:
            say(f"  loadout {found['build']} — nearest {found['from']}, "
                f"{fmt_gap(found['away'])} away. Pass --build to state it instead")
    else:
        say("  no loadout found in the history; the profile will say so")
    # The only way to learn what the client actually writes here.
    say("  locations seen: "
        + ", ".join(f"{k} x{v}" for k, v in sorted(locations.items())))
    return 0


def fmt_gap(seconds):
    for size, unit in ((86400, "d"), (3600, "h"), (60, "m")):
        if seconds >= size:
            return f"{seconds // size}{unit}"
    return f"{seconds}s"


def say(msg):
    print(f"import-profile: {msg}", file=sys.stderr)


def fail(msg):
    say(msg)
    return 1


if __name__ == "__main__":
    sys.exit(main())
