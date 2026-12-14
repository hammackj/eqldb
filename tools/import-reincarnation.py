#!/usr/bin/env python3
"""Read the Class and Race Reincarnation AAs out of the client, for /reincarnation.

Writes `assets/reincarnation.json`, which the site's /reincarnation page reads
and joins to the spells table for each ability's cast time, recast and cost.

# Where they are

`dbstr_us.txt`, as AA blocks, and `spells_us.txt` for the abilities:

  * **Class Reincarnation** is one AA a class, every fourth id from 26000 in
    the client's class order -- Warrior 26000, Cleric 26004, ... Berserker
    26060. Type 1 is the AA's name, types 2 and 3 the ability's name split
    over two lines (`Rune of` / `Twinning`), and type 4 the passive text.
    The row two ids on (26002 for Warrior) is the AA once it can be
    activated, and its type 4 is the activated text followed by
    `<br>As a passive effect, ...` -- the passive again, which is dropped.
  * Each class's ability is a spell, 74128 to 74143 **in the same order**.
    That is checked rather than assumed: the spell must carry the ability's
    name, or `Reincarnation Placeholder:<Class>` while it has none, and a
    row where neither holds stops the run.
  * **Race Reincarnation** is one AA a race, every third id from 26100, with
    a passive and nothing to activate.
  * Any other AA titled `Reincarnation: <name>` -- the first, from the 10 Nov
    2026 patch, is `Reincarnation: Completionist` at 26200, ranked up by
    completing every Class Reincarnation. Laid out as a class AA (types 2
    and 3 the ability, 4 the passive, two ids on the activated text), but
    its spell is found by name, not position: Improved Ranger Gate is 74147.
    The name must be exactly one spell, or the run stops.

A class whose ability is still `Reincarnation` / `<Class>` in types 2 and 3
has none yet, and is written with `ability: null`. The passive's `#1` is a
per-rank value the client does not carry: it comes with the AA from the
server, so it stays `#1` here and the page says what it stands for.

# When

From `assets/patches.json`: the first patch whose diff carries a class's
spell under any name but its placeholder is the one that released it, so a
later rename (Rune of Twinning to Rune of Twincast) does not move the date; for a race, the patch that added its AA and the last that
changed it.

Usage:
    tools/import-reincarnation.py                    from eqldb.json's game_dir
    tools/import-reincarnation.py --game-dir DIR
"""

import argparse
import json
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
PLACEHOLDER = "Reincarnation Placeholder:"

CLASSES = ["Warrior", "Cleric", "Paladin", "Ranger", "Shadow Knight", "Druid", "Monk", "Bard",
           "Rogue", "Shaman", "Necromancer", "Wizard", "Magician", "Enchanter", "Beastlord",
           "Berserker"]
CLASS_AA, CLASS_SPELL = 26000, 74128
RACE_AA, RACE_STEP = 26100, 3


def dbstr(path):
    out = {}
    for line in open(path, encoding="latin-1"):
        f = line.rstrip("\r\n").split("^")
        if len(f) >= 3 and f[0].isdigit() and f[1].isdigit():
            out[(int(f[0]), int(f[1]))] = f[2]
    return out


def spell_names(path):
    out = {}
    for line in open(path, encoding="latin-1"):
        f = line.split("^", 2)
        if len(f) >= 2 and f[0].isdigit():
            out[int(f[0])] = f[1]
    return out


# What the client says when a character without the expansion tries. It is
# in eqgame.exe and no text table: "You must own Rulers of Kunark to
# Reincarnate.", from the 10 Nov 2026 patch.
REQUIRES = re.compile(rb"You must own ([A-Z][A-Za-z' ]+?) to Reincarnate\.")


def requirement(exe, patches, snapshots):
    """The expansion Reincarnation needs, its message, and the first patch
    whose snapshot of eqgame.exe carries it; None while the client names none."""
    m = REQUIRES.search(exe.read_bytes())
    if not m:
        return None
    added = None
    for p in sorted(patches, key=lambda p: (p.get("date") or p["label"][:10], p["label"])):
        z = snapshots / p["label"] / "eqgame.exe.zst"
        if not z.is_file():
            continue
        blob = subprocess.run(["zstd", "-dcq", str(z)], check=True, capture_output=True).stdout
        if m[0] in blob:
            added = p["label"]
            break
    return {"expansion": m[1].decode(), "message": m[0].decode(), "added": added}


def activated(text):
    """The activated half of a `...<br>As a passive effect, ...` row."""
    return text.split("<br>", 1)[0].strip()


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--game-dir", default="")
    ap.add_argument("--patches", default=str(ROOT / "assets/patches.json"))
    ap.add_argument("--show-on", action="append", default=[], metavar="LABEL",
                    help="also link this table from that patch's page; repeatable")
    ap.add_argument("--snapshots", default=str(ROOT / "snapshots/everquest-legends"))
    ap.add_argument("-o", "--out", default=str(ROOT / "assets/reincarnation.json"))
    args = ap.parse_args()

    game = pathlib.Path(args.game_dir or json.load(open(ROOT / "eqldb.json"))["game_dir"])
    db = dbstr(game / "dbstr_us.txt")
    names = spell_names(game / "spells_us.txt")
    patches = json.load(open(args.patches))["patches"]

    def released(spell_id):
        for p in patches:
            for s in p.get("spells_added", []) + p.get("spells_changed", []):
                if s.get("id") == spell_id and not s.get("name", "").startswith(PLACEHOLDER):
                    return p["label"]
        return None

    def aa_dates(aa):
        added = changed = None
        for p in patches:
            if any(x["id"] == aa for x in p.get("dbstrings_added", [])) and added is None:
                added = p["label"]
            elif any(x["id"] == aa for x in p.get("dbstrings_changed", [])
                     + p.get("dbstrings_added", [])):
                changed = p["label"]
        return added, changed

    wrong, classes = [], []
    for i, cls in enumerate(CLASSES):
        aa, spell = CLASS_AA + 4 * i, CLASS_SPELL + i
        title = db.get((aa, 1), "")
        if title != f"Class Reincarnation: {cls}":
            wrong.append(f"{aa}: type 1 is {title!r}, not Class Reincarnation: {cls}")
            continue
        two, three = db.get((aa, 2), ""), db.get((aa, 3), "")
        ability = None if (two, three) == ("Reincarnation", cls.replace(" ", "")) \
            or (two == "Reincarnation" and three in (cls, cls.replace(" ", ""))) \
            else " ".join(x for x in (two, three) if x)
        have = names.get(spell, "")
        placeholder = f"Reincarnation Placeholder:{cls.replace(' ', '')}"
        if have != (ability or placeholder) and have != f"Reincarnation Placeholder:{cls}":
            wrong.append(f"{cls}: AA {aa} names {ability or 'no ability'}, spell {spell} is {have!r}")
            continue
        classes.append({
            "class": cls,
            "aa": aa,
            "ability": ability,
            "spell": spell if ability else None,
            "passive": db.get((aa, 4), ""),
            "activated": activated(db.get((aa + 2, 4), "")) if ability else "",
            "released": released(spell) if ability else None,
        })

    # Spell ids by name, for the AAs whose spell is not at a fixed offset.
    by_name = {}
    for sid, n in names.items():
        by_name.setdefault(n, []).append(sid)

    others = []
    for (aa, kind), title in sorted(db.items()):
        if kind != 1 or not title.startswith("Reincarnation: "):
            continue
        ability = " ".join(x for x in (db.get((aa, 2), ""), db.get((aa, 3), "")) if x) or None
        spell = None
        if ability:
            ids = by_name.get(ability, [])
            if len(ids) != 1:
                wrong.append(f"{aa}: {ability!r} is {len(ids)} spells ({ids[:5]}), not one")
                continue
            spell = ids[0]
        added, _ = aa_dates(aa)
        others.append({
            "class": title.removeprefix("Reincarnation: "),
            "aa": aa,
            "ability": ability,
            "spell": spell,
            "passive": db.get((aa, 4), ""),
            "activated": activated(db.get((aa + 2, 4), "")) if ability else "",
            "released": (released(spell) if spell else None) or added,
        })

    races = []
    aa = RACE_AA
    while (aa, 1) in db and db[(aa, 1)].startswith("Race Reincarnation: "):
        added, changed = aa_dates(aa)
        races.append({
            "race": db[(aa, 1)].removeprefix("Race Reincarnation: "),
            "aa": aa,
            "passive": db.get((aa, 4), ""),
            "added": added,
            "changed": changed,
        })
        aa += RACE_STEP

    if wrong:
        sys.exit("import-reincarnation: refusing to write:\n  " + "\n  ".join(wrong))
    # The patch pages that link to this table: every patch the data says
    # changed something in it, any kept from the last run, and any asked for
    # with --show-on.
    try:
        shown_on = json.load(open(args.out)).get("shown_on", [])
    except (OSError, ValueError):
        shown_on = []
    derived = {c["released"] for c in classes + others if c["released"]} | {
        r[k] for r in races for k in ("added", "changed") if r.get(k)}
    shown_on = sorted(set(shown_on) | derived | set(args.show_on))
    out = {
        "shown_on": shown_on,
        "note": "The Class and Race Reincarnation AAs, read from dbstr_us.txt by "
                "tools/import-reincarnation.py. `#1` in a passive is a per-rank value "
                "the client does not carry.",
        "requires": requirement(game / "eqgame.exe", patches, pathlib.Path(args.snapshots)),
        "classes": classes,
        "others": others,
        "races": races,
    }
    pathlib.Path(args.out).write_text(json.dumps(out, indent=1, ensure_ascii=False) + "\n")
    named = sum(1 for c in classes if c["ability"])
    print(f"import-reincarnation: {len(classes)} classes ({named} with an ability), "
          f"{len(others)} other(s), {len(races)} races -> {args.out}", file=sys.stderr)


if __name__ == "__main__":
    main()
