#!/usr/bin/env python3
"""Take the Disabled ranks off the toggleable AAs in `assets/aa.json`.

The 9 September 2026 patch says:

    Spell Casting Subtlety, Symphonic Aura, and Reaching Notes are now
    toggleable without the rank of the AA changing.
    The 'Disabled' Ranks of AAs have been removed, and 'Enabled' removed from
    the names of the AAs.

Three abilities used to spend a rank to turn themselves off and another to
turn back on, so half their ranks were a switch rather than a step. The
catalogue was transcribed while that was true and still shows it:

    Symphonic Aura         10 ranks   [0, 0, 3, 0, 3, 0, 3, 0, 3, 0]
    Spell Casting Subtlety  6 ranks   [2, 0, 4, null, null, null]
    Reaching Notes          6 ranks   [2, 4, 6, null, null, null]

A rank that costs nothing is the Disabled half. That is not a guess about
what a zero means; it is what the client says in its own description of the
ability --- `Purchase the 0 cost rank to enable its effects`.

## Why this is not "remove every zero-cost rank"

A zero cost is legitimate on 20 of the 145 abilities in the catalogue and
usually means the opposite of a switch: `Full Potential` autogrants at level
50, the `Innate *` line is racial, the fourteen `Unbound *` are granted. The
asset's own note says so --- "zero is a real cost and means the ability is
granted rather than bought" --- and stripping those would empty the row.

So the rule is not about the cost at all. **An ability is a toggle when the
client's own description says it is**, in one of the two ways it says it:

    This ability is ENABLED. Expend the current rank to disable its effects.
    This ability is DISABLED. Purchase the 0 cost rank to enable its effects.

That sentence picks out exactly the three the announcement names, and nothing
else in the catalogue. `Intimidation` --- `[0, 5]`, a free first rank beside
a bought second --- is the near miss the cost rule would have caught and this
one does not.

## What it cannot settle, and says out loud

The catalogue records what somebody could see, and nobody saw every rank:

* `Symphonic Aura` loses six ranks and keeps four, but its own description
  ends "Total 5 songs at max rank". Four ranks and five songs do not agree.
  If the real shape is every *other* rank rather than every priced one, the
  answer is `[0, 3, 3, 3, 3]` and the first rank is granted.
* `Spell Casting Subtlety` has one recorded zero and three unpriced ranks.
  If it alternated the way Symphonic Aura's costs do, more than one rank is
  a switch, and the others are unpriced rather than absent.
* `Reaching Notes` has no zero recorded at all, so nothing here changes it,
  and its rank count of 6 is still the pre-patch shape.

Every one of those is a fact about the patched client, and the patched client
is what settles them. This does the removal the evidence supports and reports
the three disagreements rather than resolving them by preference.

Idempotent, and inert once the catalogue is re-read from a patched client:
there will be no zero-cost rank on a toggle ability left to remove.

Usage:
    tools/drop-disabled-aa-ranks.py                 -o assets/aa.json
    tools/drop-disabled-aa-ranks.py --dry-run
    tools/drop-disabled-aa-ranks.py --self-test
"""

import argparse
import json
import pathlib
import re
import sys

# The two sentences the client writes on an ability that is a switch. Both
# are in `assets/aa.json` today, one on each of two of the three.
TOGGLE = re.compile(
    r"Expend the current rank to disable"
    r"|Purchase the 0 cost rank to enable",
    re.I,
)

NOTE = (
    "Alternate Advancement catalogue transcribed from eqlwiki.com's Alternate "
    "Advancement page. A null cost is a rank nobody has established, which is "
    "not the same as a rank that is free; zero is a real cost and means the "
    "ability is granted rather than bought. The exception was the toggleable "
    "abilities, whose zero-cost ranks were a switch rather than a step; the "
    "9 September 2026 patch removed those and tools/drop-disabled-aa-ranks.py "
    "takes them out here."
)


def say(msg):
    print(f"drop-disabled-aa-ranks: {msg}", file=sys.stderr)


def is_toggle(ability):
    """Does the client call this one a switch?"""
    return bool(TOGGLE.search(ability.get("description") or ""))


def collapse(ability):
    """The ability with its zero-cost ranks gone. Returns `(new, removed)`.

    `ranks` follows the list, because a rank count that outlives the ranks it
    counted is the same lie in a shorter field.
    """
    costs = ability.get("costs")
    if not isinstance(costs, list):
        return ability, 0
    kept = [c for c in costs if c != 0]
    removed = len(costs) - len(kept)
    if not removed:
        return ability, 0
    new = dict(ability)
    new["costs"] = kept
    new["ranks"] = len(kept)
    return new, removed


def selftest():
    tog = {
        "name": "Symphonic Aura",
        "ranks": 10,
        "costs": [0, 0, 3, 0, 3, 0, 3, 0, 3, 0],
        "description": "Expend the current rank to disable this ability's effects.",
    }
    grant = {
        "name": "Full Potential",
        "ranks": 1,
        "costs": [0],
        "description": "This passive ability is granted at level 50.",
    }
    near = {
        "name": "Intimidation",
        "ranks": 2,
        "costs": [0, 5],
        "description": "This ability lets you frighten an opponent.",
    }
    assert is_toggle(tog)
    # The two that a cost rule would have taken and this one does not. The
    # second is the whole reason the rule reads the description: it has a
    # zero *and* a price, so "has a non-zero cost" would have caught it.
    assert not is_toggle(grant)
    assert not is_toggle(near)

    new, removed = collapse(tog)
    assert new["costs"] == [3, 3, 3, 3], new
    assert new["ranks"] == 4, new
    assert removed == 6
    # The original is left alone; the caller decides what to keep.
    assert tog["ranks"] == 10

    # Twice is the same as once.
    again, removed = collapse(new)
    assert again["costs"] == [3, 3, 3, 3] and removed == 0

    # A null is not a zero. It is a rank nobody priced, and dropping it would
    # delete a rank that exists.
    part = {"name": "x", "ranks": 6, "costs": [2, 0, 4, None, None, None],
            "description": "Purchase the 0 cost rank to enable its effects."}
    new, removed = collapse(part)
    assert new["costs"] == [2, 4, None, None, None], new
    assert new["ranks"] == 5 and removed == 1

    # And an ability with no costs at all is not touched.
    assert collapse({"name": "y", "ranks": 1}) == ({"name": "y", "ranks": 1}, 0)

    say("self-test: the description picks the toggles, nulls survive, twice is once")
    return 0


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("-o", "--out", default="assets/aa.json")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()

    if args.self_test:
        return selftest()

    out = pathlib.Path(args.out)
    if not out.exists():
        say(f"no {out}; nothing to do")
        return 0
    doc = json.loads(out.read_text(encoding="utf-8"))
    abilities = doc.get("abilities") or []

    toggles = [a for a in abilities if is_toggle(a)]
    if not toggles:
        say("no ability describes itself as toggleable; nothing to do")
        return 0

    changed = 0
    new_abilities = []
    for a in abilities:
        if not is_toggle(a):
            new_abilities.append(a)
            continue
        was = a.get("costs")
        new, removed = collapse(a)
        new_abilities.append(new)
        if removed:
            changed += 1
            say(f"{a['name']}: {a.get('ranks')} rank(s) {was} "
                f"-> {new['ranks']} {new['costs']} ({removed} removed)")
        else:
            say(f"{a['name']}: no zero-cost rank recorded, left at "
                f"{a.get('ranks')} rank(s) {was}")

    # The disagreements, named rather than resolved. Each is a question the
    # patched client answers and the catalogue cannot.
    for a in new_abilities:
        if not is_toggle(a):
            continue
        d = a.get("description") or ""
        m = re.search(r"Total (\d+) \w+ at max rank", d)
        if m and int(m.group(1)) != a.get("ranks"):
            say(f"  ? {a['name']} now has {a['ranks']} rank(s) and its own "
                f"description says {m.group(1)} at max rank. Confirm against "
                f"the patched client.")
        if isinstance(a.get("costs"), list) and any(c is None for c in a["costs"]):
            n = sum(1 for c in a["costs"] if c is None)
            say(f"  ? {a['name']} has {n} unpriced rank(s) left. If those were "
                f"switches too, more should come off. Confirm against the "
                f"patched client.")

    doc["abilities"] = new_abilities
    doc["note"] = NOTE
    say(f"{len(toggles)} toggleable ability(ies), {changed} changed")
    if args.dry_run:
        say("dry run; nothing written")
        return 0
    out.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    say(f"wrote {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
