#!/usr/bin/env python3
"""Fold hand-picked icon numbers into `assets/item-icons.json`.

`tools/match-item-icons.py` compares the sprite in a screenshot against the
client's own icon sheets and emits the number it is confident about. It is
deliberately timid — a wrong icon is the site asserting something nobody
checked — so it leaves behind every item whose best match was close but not
clear enough to act on.

`icon-picker.html` is the other half of that: it shows a person the crop
beside the matcher's top candidates from the same sheets, and they say which
number's art was actually on screen. That is the judgement the matcher was
approximating, made directly.

# Why a pick outranks a match

A score is a proxy for "does this look like the same picture". A person
comparing the two pictures answers the question the score is estimating, so
where the two disagree the pick wins. Today they never do — of 78 picks, 20
land on an item that already had an icon and all 20 agree — but the rule has
to be written down before the first disagreement, not after it.

# Why a pick does not outrank the loot filter

A row whose evidence names an `LF_*.ini` is not a match at all: it is the
client's own loot filter stating the item's icon number in a file. That is
the game speaking, and no amount of looking at a picture beats it. Those
rows are kept and the pick is reported as refused — unless the two say the
same number, which is not a refusal at all but the strongest corroboration
available, two wholly separate routes to one answer.

This is the same ordering the file's own note already describes, with the
pick slotted between the filter and the matcher.

# What a picked row looks like

    {"item": "Aldryn, Blade of the Ocean", "icon": 890,
     "basis": "picked", "evidence": "eql_aldryn_blade_of_the_ocean.png"}

No `score` and no `gap`, because nothing was scored — and a zero there would
read as a terrible match rather than as an absent one. `basis` says which it
is without anybody having to infer it from a missing field.

# What is not taken

`not_picked` lists the items a person looked at and could not read. That is
not a decision to record: the item simply has no icon yet, which is what its
absence from this file already says. It is reported so the count adds up.

Usage:
    tools/import-icon-picks.py PICKS.json [-o assets/item-icons.json]
                               [--dry-run]
"""

import argparse
import json
import pathlib
import sys


def say(msg):
    print(f"import-icon-picks: {msg}", file=sys.stderr)


def from_loot_filter(row):
    """Whether this row is the client stating the number, not a match."""
    return ".ini" in (row.get("evidence") or "").lower()


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("picks")
    ap.add_argument("-o", "--out", default="assets/item-icons.json")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    picks = json.loads(pathlib.Path(args.picks).read_text(encoding="utf-8"))
    out = pathlib.Path(args.out)
    doc = json.loads(out.read_text(encoding="utf-8")) if out.exists() else {}
    rows = doc.get("items") or []
    by_item = {r["item"]: r for r in rows}

    added = agreed = overrode = refused = 0
    for p in picks.get("picks") or []:
        item, icon = p.get("item"), p.get("icon")
        if not item or not icon:
            say(f"a pick names {item!r} and icon {icon!r} — skipped")
            continue
        held = by_item.get(item)
        if held and from_loot_filter(held):
            # The client already said so, in its own file. Agreeing with it
            # is not a refusal — it is the strongest thing a pick can do,
            # since the two arrived by wholly separate routes.
            if held["icon"] == icon:
                agreed += 1
            else:
                say(f"{item}: kept the loot filter's {held['icon']} over the "
                    f"picked {icon}")
                refused += 1
            continue
        row = {
            "item": item,
            "icon": icon,
            "basis": "picked",
            # The crop the person was looking at, so a wrong icon leads back
            # to the picture that produced it — the same contract the
            # matcher's `evidence` has.
            "evidence": p.get("crop") or "",
        }
        # A pick made *because* a match was wrong should be able to say why.
        # `Damask Robe +2` is the case: its crop's window is inset about 100px,
        # the matcher's search box never reached the icon, and it correlated
        # the game's background and returned a grey stone bar for a blue robe.
        # Without somewhere to write that down, the correction lived only as a
        # hand-edited row and every rebuild of this file silently put the wrong
        # icon back.
        if p.get("note"):
            row["note"] = p["note"]
        if held is None:
            rows.append(row)
            by_item[item] = row
            added += 1
        else:
            if held["icon"] == icon:
                agreed += 1
            else:
                say(f"{item}: picked {icon} over the matcher's {held['icon']}")
                overrode += 1
            held.clear()
            held.update(row)

    rows.sort(key=lambda r: r["item"].lower())
    doc["items"] = rows
    doc["note"] = (
        "Which icon each item shows. Rows whose evidence names an `LF_*.ini` "
        "are the client's own loot filter stating it and outrank everything "
        "else. Rows marked `basis: picked` are a person comparing the crop "
        "against the client's icon sheets by eye, which outranks a match "
        "because it is the judgement a match approximates — they carry no "
        "score, since nothing was scored. The rest were matched from a "
        "screenshot and carry the score and margin of that match."
    )

    skipped = (picks.get("not_picked") or {}).get("count") or 0
    say(f"{added} new, {agreed} already agreed, {overrode} overrode a match, "
        f"{refused} refused in favour of the loot filter — "
        f"{len(rows)} icon(s) on file")
    if skipped:
        say(f"{skipped} item(s) the picker could not read are not here; an "
            f"item with no icon is absent rather than recorded as unknown")
    if args.dry_run:
        say("dry run; nothing written")
        return 0
    out.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + "\n",
                   encoding="utf-8")
    say(f"wrote {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
