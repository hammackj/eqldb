#!/usr/bin/env python3
"""Read the labelled points on the map files shipped beside the client.

Every marker on the site was walked to and typed in by hand — 183 of them,
from the eqmaps label store and the `--EQLCartographer--` convention. There
are 1,717 labelled points sitting in `maps/`, on 126 zones, and nobody had
looked.

**Most of them are not about this game, and none of them are the game
speaking.** That is the whole caveat and it is why this is not wired into
`tools/refresh.sh`. Read the next two sections before using its output.

    P -533.0000, -1612.0000, -695.0000,  150, 0, 200,  3,  Megosh_(GM_Ranger)

That is the EQ map format: `P x, y, z, r, g, b, size, label`. The `L` lines
beside them are the zone's line geometry, which eqmaps already owns and this
ignores.

# Whose maps these are

Not the client's. They are the community EverQuest map pack, carried into a
Legends install and checksummed by it — 192 of the files have a `:crc`
beside them, so the client does manage them. But the labels are somebody's
annotations, and they say so:

    map by Blindheart of Drinal
    map by Jyve of Antonius Bayle

Drinal, Povar, Antonius Bayle and Bristlebane are EverQuest servers. So this
is third-party annotation about another game, which is the same shape as the
item catalogue `985e31e` removed for having live EverQuest's stats, and the
achievement table and zone roster that ship both games' data.

It shows in the zone list: `abysmal`, `acrylia`, `bazaar`, `burningwood`,
`cabeast` — Luclin, Kunark and Planes-era zones that a level-50 classic game
does not have. Of the 126 zones, eqldb can confirm 22 as Legends zones, and
that confirmation is itself limited: the shortname-to-zone pairing exists in
no client file — checked — and is only ever learned from a `/who` line, so
eqldb knows 25 of them. Every new pairing unlocks a whole zone's labels at
once.

Of the 240 points on a zone eqldb can place, 117 claim an NPC by name, and
**one** names a creature eqldb has independently seen exist in Legends. The
rest are EverQuest NPCs, or NPCs Legends changed. Taking them on trust would
put another game's cast on this game's maps.

What survives is the structural half — a forge is a forge, a zone line is a
zone line, and neither is a claim about who stands anywhere. That is roughly
123 points today, against 183 walked by hand.

# They are in the site's own coordinate space

Checked rather than assumed, against markers walked to independently:

    Darfumpel Zirubbel   walked (-895, -4096)   Darfumpel_(Gems)      3 away
    Megosh Thistlethorn  walked  (440,    27)   Megosh_(GM_Ranger)    1 away

So no transform. That is worth stating because a `/loc` *does* need one —
the client prints `(worldX, worldY, z)` and a map file is in
`(-worldY, -worldX, z)` — and getting the two confused is how 16 of 45
markers once landed outside their zone's geometry.

# The label carries the role, in the site's own convention

`Darfumpel_(Gems)` is a name and what the thing is for, which is exactly what
a marker's `role` field holds and exactly what no log line supplies. 806 of
the labels carry one: Merchant 119 times, Spells 83, Smith 41, Banker 23, and
the class guildmasters as `GM Warrior`, `GM Cleric` and so on.

Underscores are the format's way of writing a space, so they come out.

# What kind of thing each is

Four kinds, and the rules are the labels' own rather than a guess about what
a name means:

  * **craft** — a label that *is* a station: Forge, Oven, Kiln, Loom, Pottery
    Wheel, Brew Barrel. 118 of them, and the tradeskills section will want
    them whenever it can ship.
  * **zone** — a portal or a boundary: `to_Innothule_Swamp`, `Portal_to_...`.
  * **npc** — anything with a parenthetical role, or a name shaped like a
    creature's. These are the ones that link to a page.
  * **place** — everything else, which is mostly street and district names.

A label that is plainly a group rather than a person — `Merchants`,
`Spell_Merchants` — is a place, because the marker would otherwise claim a
creature by that name exists.

Usage:
    tools/import-client-maps.py MAPDIR [-o client-maps.json] [--game eql]
"""

import argparse
import collections
import json
import pathlib
import re
import sys

# `P x, y, z, r, g, b, size, label`. The label is the last field and may
# itself contain commas in principle; splitting from the right on the known
# count keeps one that does.
POINT = re.compile(r"^P\s+(?P<rest>.*)$")

# Labels that name a crafting station rather than somebody standing there.
STATIONS = (
    "forge", "oven", "kiln", "loom", "pottery wheel", "brew barrel",
    "tanning kit", "sewing kit", "mixing bowl", "brewing barrel",
)
# Labels that are a way somewhere else.
WAYS = ("portal", "zone line", "to ", "wizard spire", "druid ring", "translocator")
# Labels that describe a counter rather than a person.
GROUPS = ("merchants", "vendors", "bankers", "guildmasters", "trainers")


def say(msg):
    print(f"import-client-maps: {msg}", file=sys.stderr)


def unslug(label):
    """The format writes a space as an underscore."""
    return label.replace("_", " ").strip()


def split_role(label):
    """`Darfumpel (Gems)` -> ("Darfumpel", "Gems")."""
    m = re.match(r"^(?P<name>.*?)\s*\((?P<role>[^)]*)\)\s*$", label)
    if not m:
        return label.strip(), ""
    return m.group("name").strip(), m.group("role").strip()


def classify(label, role):
    low = label.lower()
    if any(low == s or low.startswith(s + " ") or low.endswith(" " + s) for s in STATIONS):
        return "craft"
    if any(w in low for w in WAYS):
        return "zone"
    if any(low == g or low.endswith(" " + g) for g in GROUPS):
        # A counter, not a person. Claiming a creature called "Merchants"
        # would put a name in the bestiary that nobody can hail.
        return "place"
    if role:
        return "npc"
    # A name shaped like a creature's — the client's own article.
    if re.match(r"^(a|an|the)\s+\w", low):
        return "npc"
    # A person's name is one or two capitalised words and nothing else — and
    # no digits. "Island 1" and "From 2" are places the mapper numbered, and
    # the first version of this rule called them people.
    if re.search(r"\d", label):
        return "place"
    if re.match(r"^[A-Z][A-Za-z`']+(\s+[A-Z][A-Za-z`']+){0,2}$", label):
        return "npc"
    return "place"


def read(path):
    """Every labelled point in one map file."""
    out = []
    for n, line in enumerate(path.read_text(errors="replace").splitlines(), 1):
        m = POINT.match(line.strip())
        if not m:
            continue
        parts = [p.strip() for p in m.group("rest").split(",")]
        if len(parts) < 8:
            say(f"{path.name}:{n}: {len(parts)} field(s), expected 8 — skipped")
            continue
        # The label is everything after the seventh comma, so a label with a
        # comma in it survives.
        label = ",".join(parts[7:]).strip()
        try:
            x, y, z = float(parts[0]), float(parts[1]), float(parts[2])
        except ValueError:
            say(f"{path.name}:{n}: unreadable position — skipped")
            continue
        if not label:
            continue
        text = unslug(label)
        # The mapper signing their work. A watermark, not a thing in the zone.
        if re.match(r"^map\s+by\b", text, re.I):
            continue
        out.append((x, y, z, text))
    return out


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("mapdir")
    ap.add_argument("-o", "--out", default="client-maps.json")
    ap.add_argument("--game", default="unknown",
                    help="which game these maps are from; never inferred")
    # Only zones named here are emitted. Without it the output is mostly
    # EverQuest — see the header.
    ap.add_argument("--zones", default="",
                    help="comma-separated zone shortnames to keep; "
                         "everything else is dropped")
    ap.add_argument("--structural-only", action="store_true",
                    help="drop every point that claims an NPC by name, keeping "
                         "forges, zone lines and places. The safe subset.")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    d = pathlib.Path(args.mapdir)
    if not d.is_dir():
        say(f"no map directory at {d}")
        return 1

    keep_zones = {z.strip().lower() for z in args.zones.split(",") if z.strip()}
    markers, kinds, zones = [], collections.Counter(), set()
    files = dropped_zone = dropped_npc = 0
    for f in sorted(d.glob("*.txt")):
        # `.bak` is the client's own backup and `:crc` its checksum; neither
        # is a map and both would double every point.
        if f.name.endswith(".bak") or ":crc" in f.name:
            continue
        pts = read(f)
        if not pts:
            continue
        files += 1
        # `guktop_1.txt` is a layer of `guktop`, not a zone of its own: the
        # client splits a multi-level map across files and the site draws them
        # as one place.
        short = re.sub(r"_\d+$", "", f.stem).lower()
        zones.add(short)
        if keep_zones and short not in keep_zones:
            dropped_zone += len(pts)
            continue
        for x, y, z, label in pts:
            name, role = split_role(label)
            kind = classify(label, role)
            if args.structural_only and kind == "npc":
                dropped_npc += 1
                continue
            kinds[kind] += 1
            markers.append({
                "name": name,
                "zone_short": short,
                "game": args.game,
                "x": x, "y": y, "z": z,
                "role": role,
                "kind": kind,
            })

    # One label can sit on two layers of the same map at the same spot.
    seen, uniq = set(), []
    for m in markers:
        k = (m["name"].lower(), m["zone_short"], round(m["x"]), round(m["y"]))
        if k in seen:
            continue
        seen.add(k)
        uniq.append(m)

    out = {
        "note": (
            "Labelled points off the client's own map files — `P x, y, z, r, "
            "g, b, size, label` lines. Already in the site's coordinate "
            "space, unlike a /loc, which is swapped and negated on the way "
            "in. The label's parenthetical is the role, which is the one part "
            "of a marker no log line supplies."
        ),
        "source": str(d),
        "markers": sorted(uniq, key=lambda m: (m["zone_short"], m["name"].lower())),
    }
    say(f"{files} map file(s), {len(zones)} zone(s), {len(markers)} point(s), "
        f"{len(uniq)} after folding layers")
    if dropped_zone:
        say(f"  {dropped_zone} point(s) on a zone not in --zones, dropped")
    if dropped_npc:
        say(f"  {dropped_npc} point(s) naming an NPC, dropped by --structural-only")
    say("  " + ", ".join(f"{k} {n}" for k, n in kinds.most_common()))
    if args.dry_run:
        say("dry run; nothing written")
        return 0
    pathlib.Path(args.out).write_text(
        json.dumps(out, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    say(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
