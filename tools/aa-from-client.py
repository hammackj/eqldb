#!/usr/bin/env python3
"""Correct an AA's rank count and per-rank text from the patched client.

`assets/aa.json` is transcribed from eqlwiki. The client knows better about
two things the wiki cannot see: how many ranks an ability really has, and what
each rank does. Both are in `dbstr_us.txt`, where an ability is a block --- one
row carrying the name in field 1, then a run of rows carrying only field 4, one
per rank.

The 9 September 2026 patch rewrote that field for the three toggleable
abilities and made the answers legible:

    Symphonic Aura          49901-49908   8 ranks, one song ... eight songs
    Spell Casting Subtlety     98-100     3 ranks, 5% / 10% / 20% hate
    Reaching Notes            665-670     6 ranks, +10/15/25/55/60/65% radius

# Why this takes the block id and not just the name

38 of the catalogue's 145 names appear at more than one id, because the client
reuses a name across an AA, a skill and a spell --- `Spell Casting Subtlety` is
at 98 as the AA and at 3392 as the skill, whose text is about NPCs noticing
your magical activities. There is no tiebreak here that has been checked
against a control set, and guessing one over 145 abilities is how a plausible
rule quietly rewrites the catalogue. So the id is given, once per ability, by
somebody who looked.

That is also why this is not `import-aa-client.py`: it corrects the abilities
named on the command line and nothing else.

# What it will not do

Costs. `dbstr_us.txt` carries none, so a rank this adds is a rank with a null
cost --- unknown, which is what the asset already means by null and is not the
same as free. Shrinking an ability drops trailing costs and says so.

Usage:
    tools/aa-from-client.py --dbstr FILE --ability "Symphonic Aura=49901" [...]
    tools/aa-from-client.py --dbstr FILE --ability ... --dry-run
"""

import argparse
import re
import json
import pathlib
import sys


def say(msg):
    print(f"aa-from-client: {msg}", file=sys.stderr)


def blocks(path):
    """-> {id: {field: text}} for every row in `dbstr_us.txt`."""
    rows = {}
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            p = line.rstrip("\n").split("^")
            if len(p) >= 3 and p[0].isdigit():
                rows.setdefault(int(p[0]), {})[p[1]] = p[2]
    return rows


# How much opening wording a rank must share with rank 1.
#
# "unnamed row after a named one" is not enough to say a row is another rank.
# Reaching Notes is 665-670 and 671 is `This passive ability prevents
# components used in the summoning of pets from being expended` --- a different
# ability whose own name row is missing. Walking on unnamedness alone made
# Reaching Notes nine ranks and gave it a pet component and a run speed.
#
# Ranks of one ability restate one sentence with one number changed, so they
# share a long opening: 31 characters across Symphonic Aura's eight, 75 across
# Reaching Notes' six, 92 across Spell Casting Subtlety's three. A different
# ability diverges almost at once --- `This passive ability` and `This
# toggleable ability` part company at character five.
#
# Twenty is comfortably below every real block measured here and far above
# every intruder. The measured prefix is printed, so the number is checkable
# rather than trusted.
SHARED = 20


BREAK = re.compile(r"\s*<br\s*/?>\s*", re.I)


def unwrap(text):
    """-> the client's paragraph text with its markup turned into newlines.

    `dbstr_us.txt` writes a line break as a literal `<br>`, which is how the
    game's own tooltip renderer takes it. The site's is not a tooltip
    renderer: it escapes what it is given, on purpose, so passing the markup
    through put thirty-two visible `<br>`s on /aa/symphonic_aura. The break is
    real and worth keeping --- these are the long multi-paragraph abilities
    --- so it becomes the character that means a break everywhere else.
    """
    return BREAK.sub("\n", text).strip()


def _shared(a, b):
    n = 0
    for x, y in zip(a, b):
        if x != y:
            break
        n += 1
    return n


def ranks_at(rows, start):
    """-> ([description], shared prefix) for the block beginning at `start`.

    A block is its name row plus every row after it that carries a description,
    has no name of its own, and restates rank 1's sentence. The walk stops at
    the next named row, at the first gap --- an id with nothing in it is the end
    of the run rather than a rank with no text --- and at the first row that
    stops sounding like the same ability.
    """
    out = []
    i = start
    keep = None
    while True:
        r = rows.get(i)
        if r is None:
            break
        if i != start and r.get("1"):
            break
        text = unwrap(r.get("4") or "")
        if not text:
            break
        if out:
            n = _shared(out[0], text)
            if n < SHARED:
                break
            keep = n if keep is None else min(keep, n)
        out.append(text)
        i += 1
    return out, (keep if keep is not None else len(out[0]) if out else 0)


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dbstr", required=True, help="the client's dbstr_us.txt")
    ap.add_argument("--ability", action="append", default=[], metavar="NAME=ID",
                    help="an ability and the dbstr id its block starts at")
    ap.add_argument("-o", "--out", default="assets/aa.json")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()
    if not args.ability:
        raise SystemExit("nothing to correct; pass --ability 'NAME=ID'")

    rows = blocks(args.dbstr)
    asset = json.loads(pathlib.Path(args.out).read_text(encoding="utf-8"))
    by_name = {a["name"]: a for a in asset["abilities"]}

    changed = 0
    for spec in args.ability:
        name, _, raw = spec.partition("=")
        name = name.strip()
        if not raw.isdigit():
            raise SystemExit(f"--ability wants NAME=ID, got {spec!r}")
        start = int(raw)
        a = by_name.get(name)
        if a is None:
            say(f"{name}: not in {args.out}. Nothing done.")
            continue
        head = (rows.get(start) or {}).get("1", "")
        if head != name:
            say(f"{name}: dbstr {start} is named {head!r}, not this ability. "
                f"Nothing done -- check the id.")
            continue
        texts, shared = ranks_at(rows, start)
        if not texts:
            say(f"{name}: dbstr {start} has no rank text. Nothing done.")
            continue

        was, now = a.get("ranks"), len(texts)
        costs = list(a.get("costs") or [])
        if now > len(costs):
            costs += [None] * (now - len(costs))
        elif now < len(costs):
            dropped = costs[now:]
            costs = costs[:now]
            if any(c is not None for c in dropped):
                say(f"{name}: {now} ranks, so these recorded costs are dropped: "
                    f"{dropped}")
        if was == now and a.get("rank_descriptions") == texts:
            say(f"{name}: already {now} rank(s), text unchanged.")
            continue
        say(f"{name}: {was} -> {now} rank(s) from dbstr "
            f"{start}-{start + now - 1}, sharing {shared} characters of "
            f"opening wording")
        a["ranks"] = now
        a["costs"] = costs
        # Beside `description`, not instead of it: that one is the wiki's
        # sentence about the ability and reads as a whole; these are what each
        # rank does, which is the thing the wiki never had.
        a["rank_descriptions"] = texts
        changed += 1

    if args.dry_run:
        say(f"dry run; {changed} ability(ies) would change, nothing written")
        return 0
    if not changed:
        say("nothing to write")
        return 0
    pathlib.Path(args.out).write_text(
        json.dumps(asset, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    say(f"wrote {args.out}; {changed} ability(ies) corrected")
    return 0


if __name__ == "__main__":
    sys.exit(main())
