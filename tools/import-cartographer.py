#!/usr/bin/env python3
"""Read map markers out of the log, where somebody walked and wrote them down.

`tools/import-labels.py` reads eqmaps' label store, which is a file somebody
edits. This reads the same kind of fact straight out of the game, from a
convention the player follows at the spot:

    You say, '--EQLCartographer--  Ranger Guildmaster'
    You say, 'Hail, Megosh Thistlethorn'
    Megosh Thistlethorn says, 'Hail, traveler...'
    Your Location is -27.08, -440.14, -11.75
    Megosh Thistlethorn glowers at you dubiously -- ... (Lvl: 70)
    Players in EverQuest Legends:
    [50 WAR/DRU/BRD] Corwin (Ogre) ZONE: Rivervale (rivervale)

One block gives everything a marker needs and nothing has to be typed twice:
what it is, where it stands, which zone's map that is, and often its level.

# The parts, and which are optional

**The tag opens the block** and everything is read from the lines after it,
up to the next tag. Its suffix is the marker's *role* — `Banker`,
`Berserker Guildmaster`, `Smithing Supplies` — which is what the player knows
and the game never states.

**The line after the tag names the thing.** `Hail, X` means a creature and is
recorded as `kind: npc`; anything else is a label for a place, and
`Zone Line: X` is recorded as `kind: zone`. 39 of 48 blocks on file are hails
and the other 9 are zone lines, so both shapes are ordinary rather than
exceptional.

**`Your Location` is the only required part.** A block without one is not a
marker at all and is skipped.

**`/loc` is not map space.** The client prints `(worldX, worldY, z)` and a map
file is in `(-worldY, -worldX, z)`, so a position is swapped and both values
negated on the way in:

    map(x, y, z) = (-loc2, -loc1, loc3)

That rule is eqmaps' and is confirmed in the client rather than inferred —
`label_from_log.py` documents the procedure: write one marker per candidate
transform into a spare layer and see which lands on your own character arrow.
Exactly one does.

Storing the raw numbers put 16 of 45 markers outside their zone's geometry,
which is how this was noticed. Worth repeating the warning that comes with the
rule: **distance to the nearest map line is not a valid test of it.** It
measures how densely a zone happens to be contoured, and a wrong transform can
score better than the right one in a dense dungeon and then miss by 400 units
in the next zone. Zone bounds are the test that holds, because a player cannot
stand outside the geometry.

**The zone comes from `/who`, not from the label.** The two are genuinely
different: standing in the Southern Desert of Ro at the line to Innothule
Swamp, the label reads `Zone Line: Innothule Swamp` and `/who` reads
`ZONE: The Southern Desert of Ro (sro)`. The marker belongs on the map you
are standing on, which is what `/who` reports and what `zone_short` keys.

That line also pairs the two halves, which is worth more than the markers.
A shortname is what a map file is called and a zone name is what a player
calls the place, and nothing in the client states the pairing — so eqldb had
19 of 186 maps named, learned one at a time from eqmaps' label store. `/who`
says both in one line, so every marker teaches a pairing for free, and the
zones list here is emitted alongside the markers for that reason.

# Why the block is bounded by the next tag

Nothing closes a block, so it is read forward to the next tag or a dozen
lines, whichever comes first. That is enough for every block on file and it
cannot run into the following marker, which is the failure that would matter:
it would put one creature's name on another's coordinates.

Usage:
    tools/import-cartographer.py LOGFILE [-o cartographer.json] [--game eql]
"""

import argparse
import json
import re
import sys

STAMP = re.compile(r"^\[[^\]]{10,40}\]\s*")
TAG = re.compile(r"^You say, '--EQLCartographer--(?P<role>[^']*)'")
SAY = re.compile(r"^You say, '(?P<text>.+)'")
HAIL = re.compile(r"^Hail,\s+(?P<name>.+)$")
ZONELINE = re.compile(r"^Zone\s*Line:\s*(?P<to>.+)$", re.I)
# Named for what the client prints, not for what they mean: the first value
# is worldX and the second worldY, and map space wants them swapped and
# negated. See the header.
LOC = re.compile(r"^Your Location is (?P<x>-?[\d.]+), (?P<y>-?[\d.]+), (?P<z>-?[\d.]+)")
# `/who` writes the instance id into the zone name when you are in one:
# "ZONE: The City of Guk 2976 (guktop)". The number is which copy of the zone
# you are standing in, not part of its name, and carrying it would file
# "Befallen 10250" as a zone. Five spellings of Befallen are in these logs.
WHO = re.compile(r"ZONE:\s*(?P<zone>.+?)(?:\s+\d{3,})?\s*\((?P<short>\w+)\)")
CONSIDER = re.compile(r"\(Lvl:\s*(?P<level>\d+)\)\s*$")

# How far past the tag to read. Bounded by the next tag in practice; this is
# the backstop for the last block in a file.
WINDOW = 14


def blocks(lines):
    """Every marker block, as (role, [lines after the tag])."""
    out = []
    starts = []
    for i, raw in enumerate(lines):
        m = TAG.match(STAMP.sub("", raw))
        if m:
            starts.append((i, m.group("role").strip()))
    for n, (i, role) in enumerate(starts):
        stop = min(i + WINDOW, len(lines))
        if n + 1 < len(starts):
            stop = min(stop, starts[n + 1][0])
        out.append((role, [STAMP.sub("", l) for l in lines[i + 1 : stop]]))
    return out


def read(role, body):
    """One block as a marker, or None if it has no location."""
    name, kind, level, loc, short, zone = None, None, None, None, None, None
    for line in body:
        if name is None:
            s = SAY.match(line)
            if s:
                text = s.group("text").strip()
                h = HAIL.match(text)
                if h:
                    name, kind = h.group("name").strip(), "npc"
                elif ZONELINE.match(text):
                    name, kind = text, "zone"
                else:
                    name, kind = text, "place"
                continue
        if loc is None:
            l = LOC.match(line)
            if l:
                # map(x, y, z) = (-loc2, -loc1, loc3). See the header.
                a, b, c = (float(l.group("x")), float(l.group("y")),
                           float(l.group("z")))
                loc = (-b, -a, c)
                continue
        if short is None:
            w = WHO.search(line)
            if w:
                zone, short = w.group("zone").strip(), w.group("short")
                continue
        if level is None and name and line.lower().startswith(name.lower()[:16]):
            c = CONSIDER.search(line)
            if c:
                level = int(c.group("level"))
    if loc is None:
        return None
    return {
        "name": name or "",
        "kind": kind or "place",
        "role": role or "",
        "zone": zone or "",
        "zone_short": short or "",
        "x": loc[0],
        "y": loc[1],
        "z": loc[2],
        "level": level,
    }


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("log")
    ap.add_argument("-o", "--out", default="cartographer.json")
    ap.add_argument("--game", default="unknown")
    args = ap.parse_args()

    with open(args.log, errors="replace") as f:
        lines = f.read().splitlines()

    rows, no_loc, no_zone, no_name = [], 0, 0, 0
    for role, body in blocks(lines):
        r = read(role, body)
        if r is None:
            no_loc += 1
            continue
        if not r["zone_short"]:
            no_zone += 1
            continue
        if not r["name"]:
            no_name += 1
            continue
        r["game"] = args.game
        rows.append(r)

    # One marker per name and spawn point, merged by distance.
    #
    # Rounding to whole units was the first attempt and it does not work: two
    # visits to Arias gave -186.84 and -186.41, which round to -187 and -186
    # and survive as two markers a unit apart. What separates a second visit
    # from a second spawn point is distance, not equality.
    #
    # 15 units is a body's width or two. The model is one row per spawn point
    # and those are far apart where they exist — Befallen holds five
    # `a shadowknight` hundreds of units from each other — so the threshold
    # has a wide margin either side of it.
    NEAR = 15.0
    uniq = []
    for r in rows:
        n, z = r["name"].strip().lower(), r["zone_short"]
        if any(o["name"].strip().lower() == n and o["zone_short"] == z
               and (o["x"] - r["x"]) ** 2 + (o["y"] - r["y"]) ** 2 <= NEAR * NEAR
               for o in uniq):
            continue
        uniq.append(r)

    # The zone name and its archive shortname, paired by /who. Emitted even
    # for a zone whose markers were all skipped: the pairing is the more
    # durable half and costs nothing to keep.
    zones, zseen = [], set()
    for r in rows:
        if r["zone"] and r["zone_short"] and r["zone_short"] not in zseen:
            zseen.add(r["zone_short"])
            zones.append({"zone": r["zone"], "zone_short": r["zone_short"],
                          "game": args.game})

    out = {
        "zones": zones,
        "note": (
            "Map markers read from the log, from the --EQLCartographer-- "
            "convention: a tag, a hail or a label, a /loc and a /who. The tag's "
            "suffix is the role. The zone is /who's, not the label's — a zone "
            "line names where it goes and the marker belongs where you stood."
        ),
        "source": args.log.rsplit("/", 1)[-1],
        "markers": uniq,
    }
    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2, ensure_ascii=False)

    kinds = {}
    for r in uniq:
        kinds[r["kind"]] = kinds.get(r["kind"], 0) + 1
    print(f"{len(uniq)} marker(s) -> {args.out}")
    print(f"  {kinds}")
    print(f"  {sum(1 for r in uniq if r['role'])} with a role, "
          f"{sum(1 for r in uniq if r['level'])} with a level")
    if zones:
        print(f"  {len(zones)} zone name(s) paired with an archive by /who")
    for label, n in (("no location", no_loc), ("no zone from /who", no_zone),
                     ("nothing named", no_name)):
        if n:
            print(f"  {n} block(s) skipped: {label}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
