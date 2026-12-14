#!/usr/bin/env python3
"""Fold an AA-window screenshot pass into `assets/aa.json`.

The capture side reads the client's own Alternate Advancement window and
writes a *bundle* — `aa_to_import.json`. That cannot be ingested: a bundle
replaces everything its contributor has ever asserted, so loading an AA-only
bundle as `hammackj` would delete their drops, kills and achievements along
the way. `tools/refresh.sh` has been printing that as a skipped source ever
since, waiting for this.

The merge is not "the newer file wins". It is closer to the opposite.

# Why the window is worse than the wiki at most things, and better at some

`assets/aa.json` comes from eqlwiki's catalogue: an editor writing down the
whole of an ability. The window shows one character's view of it at the rank
they happen to own, which is a different and narrower thing:

  * **costs** — the Cost column prices only the *next* rank. The pass has
    `null` in 129 places the wiki has a real number, and a real number in 4
    the wiki does not. Preferring the pass would blank 129 prices.
  * **description** — the wiki writes every rank, `10/20/30%`. The window
    writes the owned rank, `10%`. Both are true; one is more of the answer.
  * **class** — the window says `RNG`, the catalogue says `Ranger`.
  * **requirements** — the window's wording is fuller ("Level: 1, No previous
    ability requirements.") and its *number* disagrees four times.

So each field has its own rule, and the rules are conservative: this can add
what is missing and can never replace something with less.

# What it takes

  * abilities the catalogue does not have at all
  * `ability_id`, the client's own Ability Activation ID — a field the
    catalogue has no column for, present on activated abilities only
  * a cost where the catalogue holds `null` and the window states a number
  * a class where the catalogue holds none, expanded to the site's spelling

# What it refuses, and says so

A requirement level that disagrees is reported and not applied. Only one
does: Hunter's Attack Power, which the catalogue puts at level 8 and the
window at level 1. Settle it by hand in `assets/aa.json`.

The Unbound line looked like three more until the comparison was written
properly. The catalogue states a level per rank — `Level 12/30/50` — and the
window states the rank the character is standing on, so 50 agrees with the
catalogue rather than contradicting it. Where the catalogue wrote `?` for a
rank it did not know, the window's level is reported separately as a gap it
could fill: real information, and which `?` it fills is a reading of the
string this tool should not be making.

Usage:
    tools/merge-aa-window.py PASS.json [-o assets/aa.json] [--dry-run]
"""

import argparse
import json
import pathlib
import re
import sys

# The alias table `tools/import-aa-dump.py` already keeps. Imported rather
# than restated: two spellings of "Shadowknight" is exactly the kind of drift
# this project keeps paying for.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
try:
    from importlib import import_module
    class_name = import_module("import-aa-dump").class_name
except Exception:  # noqa: BLE001
    def class_name(raw):
        return None


def say(msg):
    print(f"merge-aa-window: {msg}", file=sys.stderr)


# `eqldb_core::aa::aa_key`, mirrored. The fourth one-rule-two-implementations
# pair this week, and the reason it has to be here: keyed on the plain name,
# this merge added six "new" abilities of which five already existed under a
# spelling the ingest folds — `Warriors Endurance` beside `Warrior's
# Endurance`, and three toggle states of abilities already listed. The
# database was right because the ingest keys properly; the asset grew
# duplicates nobody would see until they read it.
#
# Keep in step with crates/eqldb-core/src/aa.rs.
WIKI_MISSPELLINGS = {"unbounded strikethrough": "unbound strikethrough"}


def aa_key(name):
    """Match key for an ability across the wiki and the client."""
    base = name
    for suffix in (": Enabled", ": Disabled"):
        if base.endswith(suffix):
            base = base[: -len(suffix)]
            break
    folded = " ".join(
        "".join(c for c in base.lower() if c.isascii() and (c.isalnum() or c == " "))
        .split()
    )
    return WIKI_MISSPELLINGS.get(folded, folded)


def levels_of(text):
    """Every level a requirements line states.

    The catalogue writes one per rank where it knows them — `Level 12/30/50`
    — and a `?` where it does not. The window states only the rank the
    character owns. So "does it agree" is *is the window\'s level among the
    catalogue\'s*, not "are the first numbers equal", which reported three
    false conflicts: Unbound Nature\'s window level of 50 is the third entry
    in the catalogue\'s own 12/30/50.
    """
    return [int(n) for n in re.findall(r"\d+", text or "")]


def has_gap(text):
    """Whether the catalogue admits a rank it does not know the level of."""
    return "?" in (text or "")


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("pass_file")
    ap.add_argument("-o", "--out", default="assets/aa.json")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    incoming = json.loads(pathlib.Path(args.pass_file).read_text(encoding="utf-8"))
    rows = incoming.get("aa") or []
    if not rows:
        say(f"{args.pass_file}: no `aa` array — nothing to merge")
        return 1

    out = pathlib.Path(args.out)
    doc = json.loads(out.read_text(encoding="utf-8"))
    held = doc.get("abilities") or []
    # Keyed the way the ingest keys, not by the name as written.
    by_name = {aa_key(a["name"]): a for a in held}

    added, ids, costs, classes = [], 0, [], 0
    conflicts, gaps = [], []

    for r in rows:
        name = r.get("name")
        if not name:
            continue
        a = by_name.get(aa_key(name))
        if a is None:
            # Not in the catalogue at all. Taken whole, with the window's own
            # wording, because there is nothing better to prefer.
            fresh = {
                "name": name,
                "category": r.get("category", ""),
                "class": class_name(r.get("class") or "") or "",
                "ranks": r.get("ranks", 0),
                "costs": r.get("costs") or [],
                "description": r.get("description", ""),
                "requirements": r.get("requirements", ""),
            }
            if r.get("ability_id"):
                fresh["ability_id"] = r["ability_id"]
            held.append(fresh)
            by_name[aa_key(name)] = fresh
            added.append(name)
            continue

        # The client's own activation id. The catalogue has no such field, so
        # there is nothing to disagree with.
        if r.get("ability_id") and not a.get("ability_id"):
            a["ability_id"] = r["ability_id"]
            ids += 1

        # A price where the catalogue has none. Never the other way: the
        # window prices only the next rank, so its nulls are silence rather
        # than evidence of a free rank.
        have, arriving = a.get("costs") or [], r.get("costs") or []
        for i in range(min(len(have), len(arriving))):
            if have[i] is None and arriving[i] is not None:
                have[i] = arriving[i]
                costs.append(f"{name} rank {i + 1} = {arriving[i]}")

        # A class where the catalogue has none, in the site's spelling.
        if not a.get("class") and r.get("class"):
            expanded = class_name(r["class"])
            if expanded:
                a["class"] = expanded
                classes += 1
            else:
                say(f"{name}: class {r['class']!r} is not one this knows — left empty")

        # Requirements are reported, never applied: the wording differs
        # everywhere and only a differing *level* is worth anybody\'s time.
        held_levels = levels_of(a.get("requirements"))
        window = levels_of(r.get("requirements"))
        if held_levels and window:
            got = window[0]
            if got in held_levels:
                pass  # the window\'s rank is one the catalogue already lists
            elif has_gap(a.get("requirements")):
                # The catalogue wrote `?` for a rank it did not know and the
                # window is standing on that rank. Reported rather than
                # written in, because which `?` it fills is a reading of the
                # string this should not be making.
                gaps.append((name, a.get("requirements"), got))
            else:
                conflicts.append((name, a.get("requirements"),
                                  r.get("requirements")))

    if added:
        say(f"{len(added)} ability(s) the catalogue did not have:")
        for n in added:
            say(f"    {n}")
    if ids:
        say(f"{ids} activation id(s) added — a field the catalogue has no column for")
    if costs:
        say(f"{len(costs)} rank price(s) filled where the catalogue held none:")
        for c in costs:
            say(f"    {c}")
    if classes:
        say(f"{classes} class(es) filled in")
    if gaps:
        say(f"{len(gaps)} requirement(s) where the catalogue wrote `?` and the "
            f"window stands on a rank — a level it does not know, not a "
            f"disagreement:")
        for n, stated, got in gaps:
            say(f"    {n}: catalogue {stated!r}, window says level {got}")
    if conflicts:
        say(f"{len(conflicts)} requirement(s) disagree and were NOT applied — "
            f"the window and the wiki state different levels. Settle these by "
            f"hand:")
        for n, a, b in conflicts:
            say(f"    {n}")
            say(f"        catalogue: {a}")
            say(f"        window:    {b}")

    held.sort(key=lambda a: a["name"].lower())
    doc["abilities"] = held
    # Guarded on the clause itself, which is the only thing that ends up in
    # the field. It used to guard on `args.pass_file` -- a path that never
    # appears in what is written -- so the test could not fire and every
    # refresh appended the sentence again. By the time it was noticed the
    # source field held 32 copies of it: a provenance note that had become
    # noise, in the field whose whole job is saying where the data came from.
    clause = (
        "plus the client's own AA window, merged by tools/merge-aa-window.py"
        " — new abilities, activation ids and otherwise-unknown rank prices"
        " only"
    )
    if "source" in doc and clause not in doc["source"]:
        doc["source"] = f"{doc['source']}; {clause}"
    say(f"{len(held)} ability(s) on file")
    if args.dry_run:
        say("dry run; nothing written")
        return 0
    out.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + "\n",
                   encoding="utf-8")
    say(f"wrote {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
