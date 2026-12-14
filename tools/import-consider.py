#!/usr/bin/env python3
"""Read levels and rare markers out of consider lines.

Considering something prints one line that carries three separate things:

    A noxious spider - a rare creature - scowls at you, ready to attack
      -- looks like it would wipe the floor with you! (Lvl: 45)

    Sergeant Slate glares at you threateningly
      -- he appears to be quite formidable. (Lvl: 41)

Three of them are facts about the creature and are taken:

  * **Level.** Nothing else in a log states it. A creature's level is not in
    its death message, its loot, or its melee, so this line is the only place
    it appears at all.

  * **Rare.** The client interjects "- a rare creature -" between the name
    and the attitude. Its absence is weaker evidence than its presence: a
    creature seen once as ordinary may still have a rare version, so an
    unmarked creature is recorded as "not seen rare" rather than "common".

  * **Raid.** A second line, on its own, immediately after:

        [Sat Aug 01 22:24:40 2026] Eye of Veeshan regards you indifferently
          -- what would you like your tombstone to say? (Lvl: 70)
        [Sat Aug 01 22:24:40 2026] This creature would take an army to defeat!

    It names no creature, so it belongs to whichever was considered on the
    line before — and that is safe to assume here rather than merely
    convenient: every one of the 29 in these logs carries the *same
    timestamp* as the consider above it, to the second. A line that does not
    is not attributed.

    This is a different mechanism from the rare mark and not a stronger
    version of it. Rare is an interjection inside the consider line; raid is
    a line of its own. Nothing in these logs carries both, and Cazic-Thule
    cons with no interjection at all — so looking for a raid marker where the
    rare one lives finds nothing, which is what the first attempt at this did.

The third is not taken. The attitude — scowling, glowering, regarding you
indifferently — is a function of *your* faction standing, not of the
creature, and would change for a different character. It belongs with the
progress this project already leaves behind.

Levels are kept per value rather than averaged: one name can cover spawns at
several levels, and a mean of 30 and 41 describes neither.

Usage:
    tools/import-consider.py LOGFILE [-o consider.json] [--game eql]
"""

import argparse
import collections
import json
import re
import sys

STAMP = re.compile(r"^\[([^\]]{10,40})\]\s*")
# The raid line. Stands alone and names nothing, so it is pinned to the
# consider above it by an identical timestamp.
ARMY = re.compile(r"^This creature would take an army to defeat!\s*$")
# <name>[ - a rare creature -] <attitude> -- <difficulty> (Lvl: N)
CONSIDER = re.compile(
    r"^(?P<name>.+?)"
    r"(?P<rare>\s+-\s+a rare creature\s+-\s+|\s+)"
    r"(?:scowls|glowers|glares|regards|judges|looks|kindly|warmly|amiably|con)"
    r".*?--.*?\(Lvl:\s*(?P<level>\d+)\)\s*$"
)


def strip_article(name):
    """The creature's identity: the name with the client's article off.

    Identity only. The article is part of what the game calls the thing --
    "a gnoll pup", not "gnoll pup" -- and this used to be applied to the
    display name as well, to match a convention the parser has since dropped.
    It now folds the key and nothing else, which is the same split the
    bestiary makes between `key` and `name`.
    """
    n = name.strip()
    for a in ("a ", "an ", "A ", "An "):
        if n.startswith(a):
            return n[len(a):]
    return n


def spoken(name):
    """The name as the client wrote it, with the article's case normalised.

    A capital on the article is grammar rather than the name: the same
    creature is "A gnoll pup" at the start of a line and "a gnoll pup" in the
    middle of one, and those are not two creatures or two spellings.
    """
    n = name.strip()
    for a, article in (("a ", "a"), ("an ", "an"), ("A ", "a"), ("An ", "an")):
        if n.startswith(a):
            return f"{article} {n[len(a):].strip()}"
    return n


def parse(lines):
    seen = collections.defaultdict(
        lambda: {"levels": collections.Counter(), "rare": False, "raid": False})
    display = {}
    # The creature considered on the previous line, and when — so the raid
    # line that follows can be attributed, and only to a line it shares a
    # second with.
    last_key, last_stamp = None, None
    orphans = 0
    for raw in lines:
        stamp = STAMP.match(raw)
        line = STAMP.sub("", raw)

        if ARMY.match(line):
            if last_key and stamp and stamp.group(1) == last_stamp:
                seen[last_key]["raid"] = True
            else:
                orphans += 1
            continue

        m = CONSIDER.match(line)
        if not m:
            continue
        raw = m.group("name")
        name = strip_article(raw)
        if not name or len(name) > 64:
            continue
        key = name.lower()
        # The key folds the article; what is shown keeps it. `setdefault`
        # would pin whichever line came first, so a spelling that carries an
        # article replaces one that does not -- the client omits it on plenty
        # of lines and its absence is not evidence of anything.
        said = spoken(raw)
        if said != name or key not in display:
            display[key] = said
        seen[key]["levels"][int(m.group("level"))] += 1
        if "rare creature" in m.group("rare"):
            seen[key]["rare"] = True
        last_key = key
        last_stamp = stamp.group(1) if stamp else None
    return seen, display, orphans


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("log")
    ap.add_argument("-o", "--out", default="consider.json")
    ap.add_argument("--game", default="unknown")
    args = ap.parse_args()

    with open(args.log, errors="replace") as f:
        lines = f.read().splitlines()
    seen, display, orphans = parse(lines)

    rows = []
    for key, d in sorted(seen.items()):
        rows.append({
            "creature": display[key],
            "game": args.game,
            "levels": [{"level": lv, "times": n} for lv, n in sorted(d["levels"].items())],
            "rare": d["rare"],
            "raid": d["raid"],
            "considers": sum(d["levels"].values()),
        })

    out = {
        "note": (
            "Levels and rare markers read from consider lines, which are the "
            "only place a log states a creature's level. The attitude in the "
            "same line is the observer's faction standing and is not carried. "
            "An unmarked creature is one nobody has seen a rare version of, "
            "which is not the same as one that has none. `raid` comes from a "
            "line of its own -- 'This creature would take an army to defeat!' "
            "-- attributed to the consider it shares a timestamp with."
        ),
        "source": args.log.rsplit("/", 1)[-1],
        "considers": rows,
    }
    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2, ensure_ascii=False)

    rare = sum(1 for r in rows if r["rare"])
    raid = sum(1 for r in rows if r["raid"])
    multi = sum(1 for r in rows if len(r["levels"]) > 1)
    print(f"{len(rows)} creatures considered -> {args.out}")
    print(f"  {sum(r['considers'] for r in rows)} consider lines, {rare} marked rare, "
          f"{raid} would take an army")
    if orphans:
        print(f"  {orphans} raid line(s) had no consider on the line above at the "
              f"same second, and were not attributed")
    print(f"  {multi} seen at more than one level")
    return 0


if __name__ == "__main__":
    sys.exit(main())
