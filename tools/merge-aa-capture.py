#!/usr/bin/env python3
"""Fold the packet collector's AA ranks into `assets/aa.json`.

norrlog's collector records every AA rank the server sends this client
(`records`, kind 'aa', game 'eql'): the rank, the ability's max rank, the
rank's cost and the level it needs, keyed by the rank's own id. Names come
from the client's dbstr_us.txt, type 1 (name) and type 4 (description).

The server sends a character its current rank of each ability and the next
one, so a ladder fills in over characters and purchases, never all at once.
That shapes the rules, which follow merge-aa-window.py's: add what is
missing, never replace something with less.

  * `ranks` becomes the capture's max_rank where that is higher -- Rulers of
    Kunark lengthened about 25 ladders, gated at level 51.
  * a cost is filled where the catalogue holds null or had no such rank.
    Where both hold a number and they differ, the catalogue stays and the
    difference is printed.
  * the requirement, where it is only a level (`level 1`, `Level 12/30/50`)
    and the ladder grew or the capture knows a level the catalogue does not,
    is rewritten per rank, `Level 1/1/1/51/51`, with `?` where nothing knows.
  * abilities the catalogue lacks are added from the capture and dbstr.
    Reincarnation abilities are not: assets/reincarnation-ranks.json holds
    those, and they are a different page.

Never fed from live EverQuest: --game is eql only, and ids are never joined
across games.
"""

import argparse
import json
import os
import re
import sqlite3
from collections import defaultdict

STORE = os.path.expanduser("~/.local/share/norrlog-collector/collected.sqlite")
LEGENDS = os.environ.get("EQL_GAME_DIR", "/path/to/EverQuest Legends")  # the game directory
CLASS_NAMES = ["Warrior", "Cleric", "Paladin", "Ranger", "Shadow Knight",
               "Druid", "Monk", "Bard", "Rogue", "Shaman", "Necromancer",
               "Wizard", "Magician", "Enchanter", "Beastlord", "Berserker"]
CATEGORY = {1: "General", 2: "Archetype", 3: "Class", 4: "Special"}
LEVELS = re.compile(r"^level ((?:\d+|\?)(?:/(?:\d+|\?))*)$", re.I)


def dbstr(path):
    out = defaultdict(dict)
    with open(path, encoding="latin-1") as f:
        for line in f:
            p = line.rstrip("\n").split("^")
            if len(p) >= 3 and p[0].isdigit() and p[1].isdigit():
                out[int(p[1])][int(p[0])] = p[2]
    return out


def ladders(game, names):
    db = sqlite3.connect(f"file:{STORE}?mode=ro", uri=True)
    out = defaultdict(dict)
    for (data,) in db.execute(
            "SELECT data FROM records WHERE game = ? AND kind = 'aa'", (game,)):
        r = json.loads(data)
        name = names.get(r.get("name_sid"))
        if name:
            out[name][r["rank"]] = r
    return out


def one_class(mask):
    got = [CLASS_NAMES[i - 1] for i in range(1, 17) if mask >> i & 1]
    return got[0] if len(got) == 1 else ""


def merge(ab, ladder, report):
    name = ab["name"]
    top = max(r.get("max_rank", 0) for r in ladder.values())
    old_ranks = ab["ranks"]
    changed = False
    if top > ab["ranks"]:
        report.append(f"  {name}: ranks {ab['ranks']} -> {top}")
        ab["ranks"] = top
        changed = True
    costs = list(ab.get("costs") or [])
    costs += [None] * (ab["ranks"] - len(costs))
    for rank, r in sorted(ladder.items()):
        i = rank - 1
        if i >= len(costs) or r.get("cost") is None:
            continue
        if costs[i] is None:
            costs[i] = r["cost"]
            changed = True
        elif costs[i] != r["cost"]:
            report.append(f"  {name} rank {rank}: catalogue costs {costs[i]}, "
                          f"capture {r['cost']} -- catalogue kept")
    ab["costs"] = costs

    m = LEVELS.match(ab.get("requirements", "").strip())
    known = {rank: r["level"] for rank, r in ladder.items() if r.get("level")}
    if m and known:
        parts = m.group(1).split("/")
        if len(parts) == 1:
            # One level for the whole ability: what the catalogue claimed for
            # the ranks it knew about, and nothing for ranks it did not.
            levels = [parts[0]] * old_ranks + ["?"] * (ab["ranks"] - old_ranks)
        else:
            levels = parts + ["?"] * (ab["ranks"] - len(parts))
        for rank, lvl in known.items():
            if rank - 1 < len(levels):
                was = levels[rank - 1]
                if was not in ("?", str(lvl)) and len(parts) > 1:
                    report.append(f"  {name} rank {rank}: catalogue level {was}, "
                                  f"capture {lvl} -- capture taken")
                levels[rank - 1] = str(lvl)
        new = "Level " + "/".join(levels)
        if len(set(levels)) == 1:
            new = "level " + levels[0]
        if new.lower() != ab["requirements"].strip().lower():
            ab["requirements"] = new
            changed = True
    return changed


def new_ability(name, ladder, strings):
    first = ladder[min(ladder)]
    top = max(r.get("max_rank", 0) for r in ladder.values())
    costs = [None] * top
    levels = ["?"] * top
    for rank, r in ladder.items():
        if rank <= top:
            costs[rank - 1] = r.get("cost")
            levels[rank - 1] = str(r["level"]) if r.get("level") else "?"
    req = "level " + levels[0] if len(set(levels)) == 1 else "Level " + "/".join(levels)
    return {
        "name": name,
        "category": CATEGORY.get(first.get("type"), "General"),
        "class": one_class(first.get("classes", 0)),
        "ranks": top,
        "costs": costs,
        "description": strings.get(4, {}).get(first.get("desc_sid"), ""),
        "requirements": req,
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--game", default="eql", choices=["eql"])
    ap.add_argument("--dbstr", default=os.path.join(LEGENDS, "dbstr_us.txt"))
    ap.add_argument("-o", default="assets/aa.json")
    a = ap.parse_args()
    strings = dbstr(a.dbstr)
    lads = ladders(a.game, strings[1])
    doc = json.load(open(a.o))
    by_name = defaultdict(list)
    for ab in doc["abilities"]:
        by_name[ab["name"]].append(ab)
    report, touched, added = [], 0, []
    for name, ladder in sorted(lads.items()):
        if "Reincarnation" in name:
            continue
        held = by_name.get(name)
        if not held:
            ab = new_ability(name, ladder, strings)
            doc["abilities"].append(ab)
            added.append(name)
            continue
        if len(held) > 1:
            report.append(f"  {name}: {len(held)} catalogue entries, left alone")
            continue
        touched += merge(held[0], ladder, report)
    doc["abilities"].sort(key=lambda x: (x["name"], x.get("class", "")))
    with open(a.o, "w") as f:
        json.dump(doc, f, indent=1, ensure_ascii=False)
        f.write("\n")
    print(f"AA capture: {touched} ability(s) changed, {len(added)} added "
          f"({', '.join(added)})")
    print("\n".join(report))


if __name__ == "__main__":
    main()
