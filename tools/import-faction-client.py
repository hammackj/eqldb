#!/usr/bin/env python3
"""Read the faction tables the client ships.

`tools/import-faction.py` reads what a log saw: "your faction standing with
Guards of Qeynos got worse", one pair at a time, and only for the factions
somebody happened to anger. This reads the tables underneath that — every
faction in the game, what it is called, which expansion's window it sits in,
and where every race, class and deity starts with it.

Four files under `Resources/Faction`, all caret separated, plus the names,
which are not there.

    FactionBaseData.txt                    id, floor, ceiling
    FactionAssociations.txt                id, race/class/deity id, modifier
    FactionWindowCategories.txt            id, name, parent, display, icon
    FactionWindowCategoryAssociations.txt  category id, faction id

# The names are in dbstr

`FactionBaseData.txt` is 624 rows of numbers with no name in sight. The names
are in `dbstr_us.txt` under type 45, keyed by the same id: 65 is Brownies of
Faydwer, 106 is Pixies of Faydwer, 121 is Qeynos Citizens. Nothing in either
file says they belong together; the join was found by taking ids from one and
looking them up in the other, and it lands on all 624.

# What the associations are

`FactionAssociations.txt` is the interesting one, and it is not a log's kind
of fact. It is the **starting standing**: `251^178^-1000` says an Iksar begins
at -1000 with Frogloks of Guk before doing anything at all.

The second id is not a faction. Every one of the 48 that appear is a race, a
class or a deity, and the client bands them:

    1-16       the sixteen classes, in the game's own class order
    51-1106    the sixteen races, each named `Race: Iksar`
    201-216    the sixteen gods

Two signals agree on that and neither is a guess: the race band carries a
`Race: ` prefix the others do not, and 1-16 are the classes in the canonical
order the client uses everywhere else. Anything outside all three bands is
reported and filed as unknown rather than sorted by eye.

This was read the wrong way round first — as "which other factions ripple when
this one moves" — and the giveaway was in the database rather than the file:
of 3,677 target ids, **not one** was a faction id. A ripple graph whose targets
are all outside the faction table is not a ripple graph.

It is worth more than the misreading was. A character's standing is race plus
class plus deity before a single kill, which is why a Troll cannot walk into
Kelethin, and no amount of playing produces the table — a log shows only the
row for the character writing it.

Usage:
    tools/import-faction-client.py --resources ~/EverQuest/Resources \\
        --dbstr ~/EverQuest/dbstr_us.txt --game eq -o faction-client.json
"""

import argparse
import json
import os
import sys


def rows(path, fields):
    """Every row of a caret file, checked for shape rather than trusted."""
    out, bad = [], 0
    with open(path, errors="replace") as f:
        for line in f:
            line = line.rstrip("\n").rstrip("\r")
            if not line:
                continue
            parts = line.split("^")
            if len(parts) < fields:
                bad += 1
                continue
            out.append(parts)
    # A file where most rows are the wrong shape is not a file this importer
    # understands. A patch that adds a column mid-row shifts every index after
    # it, and the reading that follows is not partial — it is confidently
    # wrong. Skipping strays is right; skipping a format change and writing
    # what is left is how a rebuild ends up with a plausible catalogue nobody
    # can tell is false.
    #
    # The spell importer already takes this stance: it proves its field map
    # against known spells and refuses to write when the proof fails. This is
    # the same rule for the caret files, which have no such proof to run.
    if bad and bad >= len(out):
        raise SystemExit(
            f"{os.path.basename(path)}: {bad} row(s) the wrong shape against "
            f"{len(out)} good — this file does not have {fields} fields any "
            f"more. Refusing to write a catalogue from it; the field map "
            f"needs rechecking against the new client."
        )
    if bad:
        print(f"  {os.path.basename(path)}: {bad} row(s) too short, skipped",
              file=sys.stderr)
    return out


def faction_names(dbstr):
    """id -> name, from dbstr type 45."""
    names = {}
    with open(dbstr, errors="replace") as f:
        for line in f:
            parts = line.rstrip("\n").split("^")
            if len(parts) >= 3 and parts[1] == "45" and parts[2].strip():
                names[int(parts[0])] = parts[2]
    return names


# The bands the client uses. See the header — the `Race: ` prefix and the
# canonical class order agree on these, so neither is carrying it alone.
KIND_ORDER = {"race": 0, "class": 1, "deity": 2}


def kind_of(fid, name):
    """race, class or deity — or unknown, which is never guessed away."""
    if name.startswith("Race: "):
        return "race"
    if 1 <= fid <= 16:
        return "class"
    if 201 <= fid <= 216:
        return "deity"
    return "unknown"


def main():
    ap = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--resources", required=True,
                    help="the client's Resources directory")
    ap.add_argument("--dbstr", required=True, help="the client's dbstr_us.txt")
    ap.add_argument("--game", default="unknown")
    ap.add_argument("-o", "--out", default="faction-client.json")
    args = ap.parse_args()

    base = os.path.join(args.resources, "Faction")
    names = faction_names(args.dbstr)

    categories = {}
    for r in rows(os.path.join(base, "FactionWindowCategories.txt"), 5):
        categories[r[0]] = {"id": int(r[0]), "name": r[1], "display": r[3]}

    in_category = {}
    for r in rows(os.path.join(base, "FactionWindowCategoryAssociations.txt"), 2):
        cat = categories.get(r[0])
        if cat:
            in_category[r[1]] = cat["name"]

    factions, unnamed = [], 0
    for r in rows(os.path.join(base, "FactionBaseData.txt"), 3):
        fid = int(r[0])
        name = names.get(fid)
        if not name:
            unnamed += 1
        factions.append({
            "id": fid,
            "name": name or "",
            "game": args.game,
            # Where standing can go. The client caps every faction, and the
            # pair is worth carrying: a page saying somebody is at 1,100 out
            # of 2,000 says more than one saying 1,100.
            "floor": int(r[1]),
            "ceiling": int(r[2]),
            "category": in_category.get(r[0], ""),
        })

    # Where each race, class and deity starts with this faction.
    starting = {}
    for r in rows(os.path.join(base, "FactionAssociations.txt"), 3):
        try:
            src, dst, adjust = int(r[0]), int(r[1]), int(r[2])
        except ValueError:
            continue
        name = names.get(dst, "")
        starting.setdefault(src, []).append({
            "id": dst,
            "who": name[6:] if name.startswith("Race: ") else name,
            "kind": kind_of(dst, name),
            "adjust": adjust,
        })
    for f in factions:
        f["starting"] = sorted(starting.get(f["id"], []),
                               key=lambda a: (KIND_ORDER.get(a["kind"], 9),
                                              -abs(a["adjust"]), a["who"]))

    unknown = sorted({(a["id"], a["who"]) for f in factions
                      for a in f["starting"] if a["kind"] == "unknown"})
    if unknown:
        print(f"{len(unknown)} starting-standing target(s) in no band — "
              f"not sorted by eye, filed as unknown:", file=sys.stderr)
        for i, w in unknown[:10]:
            print(f"    {i}: {w}", file=sys.stderr)

    out = {
        "note": (
            "Every faction the client knows, from Resources/Faction, with "
            "names from dbstr_us.txt type 45 — the two are keyed on the same "
            "id and nothing in either file says so. `starting` is the "
            "standing a character begins with before any play: a race, a "
            "class and a deity each shift it. No amount of playing would "
            "produce the table, since a log only ever shows the row for the "
            "one character writing it. Nothing here is anybody's current "
            "standing."
        ),
        "source": "Resources/Faction + dbstr_us.txt",
        "game": args.game,
        "categories": [c["name"] for c in categories.values()],
        "factions": factions,
    }
    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=1, ensure_ascii=False)

    edges = sum(len(f["starting"]) for f in factions)
    placed = sum(1 for f in factions if f["category"])
    print(f"{len(factions)} factions -> {args.out}")
    print(f"  {len(factions) - unnamed} named, {placed} in a window category, "
          f"{len(categories)} categories")
    print(f"  {edges} starting-standing modifier(s) by race, class and deity")
    if unnamed:
        print(f"  {unnamed} faction(s) have no name in dbstr and are carried "
              f"by id alone", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
