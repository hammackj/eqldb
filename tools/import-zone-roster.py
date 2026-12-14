#!/usr/bin/env python3
"""Work out which zones EverQuest Legends actually has, from its achievements.

The client ships 186 map files and they are EverQuest's, not this game's.
Nothing else here enumerates the zones Legends holds: a zone appears in the
database when somebody walks into it, so the site knows 36 and has no way to
say whether that is a third of the game or a twentieth.

The achievement window answers it. Legends gives one `<Zone> Traveler` for
every zone it has and `Hunter of <Zone>` for the ones with a bestiary, and
those are the game's own list rather than anybody's guess:

    Befallen Traveler          Hunter of Befallen
    Ak'Anon Traveler           Hunter of Crushbone
    Dragoncrypt Traveler       Hunter of Faydwer

# The Traveler list is the roster; the Hunter list is not

A `Traveler` is per zone. A `Hunter` is not always: `Hunter of Faydwer`,
`Hunter of Odus`, `Hunter of Northeast Antonica` and `Hunter of The Planes`
name a continent or a group of them.

Worse, the game spells the same place two ways across the two families:

    Hunter of North Desert of Ro        The Northern Desert of Ro Traveler
    Hunter of South Desert of Ro        The Southern Desert of Ro Traveler

Folding the article pairs neither, and "North" against "Northern" is exactly
the similarity guess `ZONE_FOLD` in the store declines to make — its comment
names this very zone. So a Hunter that matches a Traveler marks that zone as
having a bestiary, and one that does not is *reported and not added*. Nine are
in that state and they need a person to say which are regions and which are
the game contradicting itself.

# Where the game's grouping has a hole

`BY_HAND` below is for a zone the Explorers do not name. It is not a licence
to fill in geography by eye — every entry needs a reason as specific as the
one it has:

    The Oasis of Marr   Antonica, and it sits between North and South Ro,
                        both of which Southeast Antonica Explorer requires.
                        The game lists the two deserts either side of it and
                        skips the strip in the middle.

Anything not in an Explorer and not here groups as "Other", which is the
honest answer for a zone nobody has placed.

# The Explorer achievements are the grouping

`<Continent> Explorer` requires the Travelers of every zone on it, so the
game states which zone is where — no geography has to be typed in here:

    Faydwer Explorer      -> Northern Felwithe, The Greater Faydark, Crushbone...
    Odus Explorer         -> Erudin, Toxxulia Forest, Paineel...
    The Planes Explorer   -> Fear, Hate, Sky

Antonica arrives in four quadrants and is folded back into one, because a
reader looking for Befallen does not know it is northeast. `Norrathian
Explorer` is skipped: it requires the other Explorers rather than any zone.

91 of the 140 zones are covered. The other 49 are Kunark and Velious, which
have no Explorer achievement at all, so they group as "Other" rather than
being assigned a continent nothing states.

An Explorer is not itself a zone — it names no place — so it is never a
roster entry.

# What this is not

**It is not a pairing to a map.** A map file is named by its archive
shortname — `guktop`, `airplane` — and an achievement names the place a
player calls it. Nothing in the client states the pairing, which is why only
25 of 186 maps have a zone name against them, learned one at a time from
eqmaps' label store and from `/who`. Inventing the rest by similarity is the
mistake `ZONE_FOLD` in the store already declines to make: the catalogue's
"North Ro" is a log's "North Desert of Ro", and its single "Freeport" is
three zones in the game.

So this produces a roster of names and says nothing about which picture goes
with which. Pairing stays evidence-driven, one `/who` line at a time.

# What the roster is worth without that

It is the denominator. "36 zones" means nothing on its own and "36 of 101"
means a great deal, and it is the only way to say which of the 186 shipped
maps are this game's at all.

# Read the window, not the client's resource files

The client ships both games' achievement tables. Its list carries 140 zones
including 14 Kunark and 12 Velious — Chardok, Cabilis, Firiona Vie, Kael
Drakkel — which are EverQuest's and which Legends does not have. The window
shows what this game actually gives: 92 zones, no Kunark, no Velious.

The window is not a list of what has been *earned*. It shows unearned
achievements too, so preferring it costs nothing and it is the only one of
the two that describes this game.

Usage:
    tools/import-zone-roster.py ACHIEVEMENTS.json [-o assets/zone-roster.json]
"""

import argparse
import json
import os
import re
import sys

TRAVELER = re.compile(r"^(?P<zone>.+?)\s+Traveler$")
HUNTER = re.compile(r"^Hunter of\s+(?P<zone>.+)$")
# Not a zone: these require the Travelers rather than naming a place.
GROUPING = re.compile(r"\s+(Explorer|Conqueror)$")
EXPLORER = re.compile(r"^(?P<of>.+?)\s+Explorer$")
# Zones no Explorer names, placed by hand. See the header — each needs a
# reason, not a guess.
# Achievements for zones this game does not have.
#
# The roster's whole argument is that the client's own achievement list names
# the client's own zones, and it is right 96 times in 98. These two are the
# exceptions, and both are post-classic EverQuest in a Classic-era game:
#
#   Nedaria's Landing   Legacy of Ykesha. Has both a Traveler and a Hunter,
#                       and no log has ever named it.
#   The Commonlands     the modern merged zone. The game the logs describe
#                       has East Commonlands and West Commonlands, both well
#                       attested, and listing all three makes one place three.
#
# They are the only two names in the whole roster that are not classic, which
# is what makes this a short list of mistakes rather than a filter over a
# superset. Confirmed by hammackj, who plays it.
#
# Removed here rather than from `assets/zone-roster.json`, which this script
# overwrites on every refresh.
NOT_IN_THIS_GAME = {
    "Nedaria's Landing",
    "The Commonlands",
}
# Not excluded, though no log has entered it: `Neriak - Third Gate` has its
# own Traveler achievement, and a zone the game gives an achievement for
# stays on the roster (hammackj, 12 Nov 2026).

BY_HAND = {
    # Between the Northern and Southern Deserts of Ro, both of which
    # Southeast Antonica Explorer requires. The game lists the deserts either
    # side and skips the strip between them.
    "The Oasis of Marr": "Antonica",

    # Zones the logs name and no Traveler does. Several are the game calling
    # a place something the achievement does not — the roster says
    # "Crushbone" and a log says "Clan Crushbone", "The Commonlands" against
    # an east and a west half — and one, New Sebilis Expedition, has no
    # achievement of any kind. They are placed rather than paired: saying
    # where a zone is does not require deciding that two names are one zone,
    # and that second claim needs evidence this does not have.
    "Clan Crushbone": "Faydwer",
    "East Commonlands": "Antonica",
    "West Commonlands": "Antonica",
    "New Sebilis Expedition": "Antonica",
    "Permafrost Keep": "Antonica",
    "EverQuest Legends Tutorial": "Antonica",

    # Two zones the achievement *window* does not name at all, so nothing
    # above can place them, and both are on the site because logs file
    # creatures there.
    #
    # North Freeport is the third quarter of a city whose other two the
    # window does give -- East Freeport Traveler and West Freeport Traveler,
    # both required by Southeast Antonica Explorer. The client's full
    # achievement table has a North Freeport Traveler as well; the roster
    # reads the window rather than that table, so the neighbours are what
    # place it here.
    "North Freeport": "Antonica",

    # Kerra Isle is off the Odus coast, and the evidence for it is on this
    # site: the Kerra Isle faction is one of the four lines Tiam Khonsir in
    # Erudin moves, beside Deepwater Knights and High Council of Erudin.
    # A zone whose faction an Erudin turn-in adjusts is not on another
    # continent. Odus Explorer names Erudin, Toxxulia Forest and Paineel.
    "Kerra Isle": "Odus",

    # The two zones of the 10 Nov 2026 patch, which no achievement names yet.
    # The logs place them: every entry to Lake Nerius is from Nektulos
    # Forest, and Nektropos Castle is entered from Lake Nerius -- the patch
    # notes call its wine cellar "accessible from Lake Nerius".
    "Lake Nerius": "Antonica",
    "Nektropos Castle": "Antonica",
}
# Antonica is given in quadrants and read back as one place.
CONTINENT = {
    "Faydwer": "Faydwer",
    "Odus": "Odus",
    "Northeast Antonica": "Antonica",
    "Northwest Antonica": "Antonica",
    "Southeast Antonica": "Antonica",
    "Southwest Antonica": "Antonica",
    "The Planes": "The Planes",
    # Rulers of Kunark, 8 Dec 2026: the window calls it "Rulers of Kunark
    # Explorer", and it requires the Traveler of all 27 Kunark zones.
    "Rulers of Kunark": "Kunark",
    "Guild Locals": "Guild halls",
    "Housing": "Housing",
    "Special Events": "Special events",
}


def rows_of(doc):
    if isinstance(doc, list):
        return doc
    for k in ("achievements", "items", "rows"):
        if isinstance(doc.get(k), list):
            return doc[k]
    return []


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("achievements")
    ap.add_argument("-o", "--out", default="assets/zone-roster.json")
    ap.add_argument("--game", default="eql")
    ap.add_argument("--allow-shrink", action="store_true",
                    help="write the dump alone, dropping zones already on file "
                         "that it does not name. For the day the game really "
                         "does remove one.")
    args = ap.parse_args()

    doc = json.load(open(args.achievements, encoding="utf-8"))
    rows = rows_of(doc)

    travelers, hunters, where = {}, [], {}
    for r in rows:
        name = (r.get("name") if isinstance(r, dict) else str(r)) or ""
        e = EXPLORER.match(name.strip())
        if e and e.group("of") in CONTINENT:
            for req in (r.get("requirements") or []) if isinstance(r, dict) else []:
                m = TRAVELER.match(str(req).strip())
                if m:
                    where[m.group("zone").strip()] = CONTINENT[e.group("of")]
    for r in rows:
        name = (r.get("name") if isinstance(r, dict) else str(r)) or ""
        name = name.strip()
        if not name or GROUPING.search(name):
            continue
        m = TRAVELER.match(name)
        if m and m.group("zone").strip():
            z = m.group("zone").strip()
            travelers.setdefault(z, {"zone": z, "bestiary": False, "continent": ""})
            continue
        m = HUNTER.match(name)
        if m and m.group("zone").strip():
            hunters.append(m.group("zone").strip())

    def fold(z):
        z = z.strip().lower()
        return z[4:] if z.startswith("the ") else z

    for z, e in travelers.items():
        e["continent"] = where.get(z) or BY_HAND.get(z, "Other")

    # A hand-placed zone the achievements do not name at all still needs a
    # row, or nothing carries its landmass. Marked so the count of what the
    # *game* lists stays separable from what somebody added.
    for z, c in BY_HAND.items():
        if z not in travelers:
            travelers[z] = {"zone": z, "bestiary": False,
                            "continent": c, "from_achievement": False}
    for e in travelers.values():
        e.setdefault("from_achievement", True)

    by_fold = {fold(z): z for z in travelers}
    unmatched = []
    for h in hunters:
        z = by_fold.get(fold(h))
        if z:
            travelers[z]["bestiary"] = True
        else:
            unmatched.append(h)
    zones = {z: e for z, e in travelers.items() if z not in NOT_IN_THIS_GAME}
    dropped = sorted(set(travelers) & NOT_IN_THIS_GAME)
    if dropped:
        print(
            f"import-zone-roster: left out {len(dropped)} zone(s) the achievements "
            f"name and this game does not have: {', '.join(dropped)}",
            file=sys.stderr,
        )

    out = {
        "note": (
            "Zones EverQuest Legends has, taken from its own achievements: one "
            "`<Zone> Traveler` per zone and `Hunter of <Zone>` where the zone "
            "has a bestiary. This is a roster of names and says nothing about "
            "which map file belongs to which — a map is named by its archive "
            "shortname and nothing in the client pairs the two. Two "
            "achievements name post-classic zones the game does not have and "
            "are left out; see NOT_IN_THIS_GAME in the importer."
        ),
        "game": args.game,
        "zones": sorted(zones.values(), key=lambda z: z["zone"].lower()),
        "hunters_without_a_zone": sorted(set(unmatched)),
    }
    # The roster is a running total: a zone already on file stays on file.
    #
    # The achievement window loads its categories when you open them, so a
    # dump taken without expanding them all names only what happened to be
    # loaded. On 1 Sep 2026 that was 308 achievements against the previous
    # 492, the roster went from 98 zones to 46, and Erudin, Paineel and
    # Toxxulia Forest stopped existing as far as the site was concerned.
    #
    # That used to be refused outright, which kept the zones and also kept
    # everything else out: on 12 Nov a 48-zone dump was refused and Lake
    # Nerius and Nektropos Castle, placed by hand above, could not land. So a
    # short dump now adds what it names and keeps the rest -- the game does
    # not remove zones, and the ones it lists that it does not have are
    # NOT_IN_THIS_GAME's to drop, here and in what was kept.
    #
    # `--allow-shrink` writes the dump alone, for the day the game really
    # does lose a zone. It has to be typed.
    before = []
    if os.path.exists(args.out):
        try:
            with open(args.out, encoding="utf-8") as f:
                before = json.load(f).get("zones") or []
        except (OSError, ValueError):
            before = []
    if not args.allow_shrink:
        kept = []
        for old in before:
            z = old.get("zone", "")
            if not z or z in NOT_IN_THIS_GAME:
                continue
            if z in zones:
                # Named again: the dump's row, but not at the cost of what an
                # earlier dump knew better. A hand placement standing in for a
                # Traveler this dump did not load is the weaker row, and so is
                # a continent the dump could not place.
                if old.get("from_achievement") and not zones[z].get("from_achievement"):
                    zones[z] = old
                elif zones[z]["continent"] == "Other" and old.get("continent") not in (None, "Other"):
                    zones[z]["continent"] = old["continent"]
                continue
            zones[z] = old
            kept.append(z)
        if kept:
            print(
                f"import-zone-roster: the dump names {len(zones) - len(kept)} "
                f"zone(s); kept {len(kept)} more from {args.out} that it did not "
                f"name. A dump taken with every category expanded would name them.",
                file=sys.stderr,
            )
        out["zones"] = sorted(zones.values(), key=lambda z: z["zone"].lower())

    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=1, ensure_ascii=False)
        f.write("\n")

    import collections as _c
    by = _c.Counter(z["continent"] for z in zones.values())
    from_ach = sum(1 for z in zones.values() if z.get("from_achievement"))
    print(f"{len(zones)} zone(s) -> {args.out}  ({from_ach} named by an "
          f"achievement, {len(zones) - from_ach} placed by hand)")
    print("  " + ", ".join(f"{k} {v}" for k, v in by.most_common()))
    placed = [z for z in zones if z in BY_HAND and z not in where]
    if placed:
        print(f"  {len(placed)} placed by hand, no Explorer names them: "
              + ", ".join(sorted(placed)))
    orphan = [z for z, e in zones.items() if e["continent"] == "Other"]
    if orphan:
        print(f"  {len(orphan)} in no Explorer and not placed: "
              + ", ".join(sorted(orphan)))
    print(f"  {sum(1 for z in zones.values() if z['bestiary'])} of them have a Hunter, "
          f"so a bestiary")
    if unmatched:
        print(f"  {len(set(unmatched))} Hunter(s) name no zone on the roster — a region, "
              f"or the game spelling one place two ways:")
        for h in sorted(set(unmatched)):
            print(f"      Hunter of {h}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
