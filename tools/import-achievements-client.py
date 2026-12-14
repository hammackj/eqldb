#!/usr/bin/env python3
"""Read the achievement tables the client ships.

`tools/import-achievements.py` reads `/outputfile achievements`, which is one
character's window: what they have done and what they have not. This reads
the tables underneath it — every achievement in the game, its points, the
category tree it hangs in, and the components that make it up — none of which
depends on anybody having played.

Four files under `Resources/Achievements`:

    AchievementsClient.txt                     id, name, description, points
    AchievementCategories.txt                  the category tree
    AchievementCategoryAssociationsClient.txt  which achievement is in which
    AchievementComponentsClient.txt            the steps of each one

6,574 achievements against the 496 a log has shown, and 32,302 components
between them.

# Two fields are not decoded

`AchievementsClient.txt` has seven fields and this names four. One holds
1,541 distinct numbers and two are flags, and no reading of them has been
established. They are carried through under `unknown_3`, `flag_5` and
`flag_6` rather than being given names that sound right, on the grounds that
a wrong label is worse than an honest number — the same reason the dbstr
parser leaves 25 of its types unnamed.

# The category tree

Categories point at their parent, and the ones whose parent is not itself a
category are the roots — 39 of them. `path` is the walk back up, so an
achievement can be filed as "General Achievements: Advancement" without a
consumer having to climb the tree itself.

Usage:
    tools/import-achievements-client.py --resources ~/EverQuest/Resources \\
        --game eq -o achievements-client.json
"""

import argparse
import json
import os
import sys

# How the client writes "you do not have to do this one".
OPTIONAL_MARK = "(Optional)"

# What a component's type field means. Only the shapes that actually occur.
#
# A guess that the data does not support, kept because nothing reads it: on
# the 1 Sep 2026 table, `3` names an achievement 69 times out of 503 and `1`
# does 290 times out of 2,475, so "3 means achievement" is not what this field
# says. It is carried rather than trusted, and no page shows it.
COMPONENT_KIND = {
    "1": "task",
    "2": "item",
    "3": "achievement",
    "0": "unknown",
}


def rows(path, fields):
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


def main():
    ap = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--resources", required=True)
    ap.add_argument("--game", default="unknown")
    ap.add_argument("-o", "--out", default="achievements-client.json")
    args = ap.parse_args()

    base = os.path.join(args.resources, "Achievements")

    # parent^order^id^short^full^icon^
    cats = {}
    for r in rows(os.path.join(base, "AchievementCategories.txt"), 6):
        cats[r[2]] = {"id": r[2], "parent": r[0], "order": r[1],
                      "name": r[3], "display": r[4]}

    def path_of(cid):
        """The category and everything above it, outermost first."""
        seen, out = set(), []
        while cid in cats and cid not in seen:
            seen.add(cid)
            out.append(cats[cid]["name"])
            cid = cats[cid]["parent"]
        return list(reversed(out))

    for c in cats.values():
        c["path"] = path_of(c["id"])

    # category^?^achievement^
    category_of = {}
    for r in rows(os.path.join(base, "AchievementCategoryAssociationsClient.txt"), 3):
        category_of.setdefault(r[2], r[0])

    # achievement^index^type^value^description^
    #
    # The client marks a requirement you do not have to meet by writing
    # "(Optional) " on the front of its own text, and that is the only place
    # it says so -- the type field looks like it should carry it and does not.
    # Measured on the 1 Sep 2026 patch, which turned 53 requirements optional:
    # 81 rows with type 2 carry the prefix and 149 do not, and 2 rows with
    # type 1 carry it. So the text is the fact and the field is a coincidence.
    #
    # Stripped from what is shown, because it is a property of the
    # requirement rather than part of its name -- "(Optional) Freeport Sewers
    # Traveler" is not the name of an achievement, and leaving it in the
    # string is what stops it linking to the one it names.
    steps = {}
    for r in rows(os.path.join(base, "AchievementComponentsClient.txt"), 5):
        text = r[4]
        optional = text.startswith(OPTIONAL_MARK)
        if optional:
            text = text[len(OPTIONAL_MARK):].lstrip()
        steps.setdefault(r[0], []).append({
            "index": int(r[1]) if r[1].isdigit() else 0,
            "kind": COMPONENT_KIND.get(r[2], r[2]),
            "value": int(r[3]) if r[3].lstrip("-").isdigit() else 0,
            "text": text,
            "optional": optional,
        })
    for v in steps.values():
        v.sort(key=lambda s: s["index"])

    out_rows, uncategorised = [], 0
    for r in rows(os.path.join(base, "AchievementsClient.txt"), 7):
        aid = r[0]
        cid = category_of.get(aid, "")
        cat = cats.get(cid)
        if not cat:
            uncategorised += 1
        out_rows.append({
            "id": int(aid) if aid.isdigit() else 0,
            "name": r[1],
            "description": r[2],
            "game": args.game,
            "points": int(r[4]) if r[4].isdigit() else 0,
            "category": cat["name"] if cat else "",
            "path": cat["path"] if cat else [],
            "components": steps.get(aid, []),
            # Not decoded. Carried rather than named or dropped.
            "unknown_3": r[3],
            "flag_5": r[5],
            "flag_6": r[6],
        })

    out = {
        "note": (
            "Every achievement the client knows, from Resources/Achievements. "
            "Not one character's window: nothing here says what anybody has "
            "done. Three of the seven columns in AchievementsClient.txt have "
            "no established meaning and are carried as unknown_3, flag_5 and "
            "flag_6 rather than being given names that merely sound right."
        ),
        "source": "Resources/Achievements",
        "game": args.game,
        "categories": sorted(
            ({"name": c["name"], "display": c["display"], "path": c["path"]}
             for c in cats.values()),
            key=lambda c: c["path"]),
        "achievements": out_rows,
    }
    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=1, ensure_ascii=False)

    comps = sum(len(a["components"]) for a in out_rows)
    points = sum(a["points"] for a in out_rows)
    print(f"{len(out_rows)} achievements -> {args.out}")
    print(f"  {len(cats)} categories, {comps} components, {points} points in all")
    if uncategorised:
        print(f"  {uncategorised} achievement(s) are in no category",
              file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
