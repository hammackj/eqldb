#!/usr/bin/env python3
"""Item records from the packet collector, as tooltip readings.

norrlog's collector keeps every item the server sent this client in
`~/.local/share/norrlog-collector/collected.sqlite` (`records`, kind 'item').
The server sends an item's *base* record — the grade a copy has reached is
its experience and never reaches the wire — so each record is a reading of
the ungraded item at tier 0, as the game holds it rather than as one
character's window shows it: no observer's modifiers, no misread glyphs.

This writes them in the vocabulary of `assets/item-facts.json` (the
screenshot readings), so the export, the ingest and the item page need no
change to carry them. `source` is "capture" and `evidence` names the record.

Two modes:

  * default: write the readings to `-o` (a batch, not the asset).
  * `--compare ASSET`: for every item both sources hold at tier 0, print the
    fields where they disagree. That is the check on this decoder: the
    screenshots were read by eye from the game's own window.

Only `--game eql` exists: the store holds live EverQuest too, and that never
comes here.
"""

import argparse
import json
import os
import sqlite3
import sys
from collections import Counter

STORE = os.path.expanduser("~/.local/share/norrlog-collector/collected.sqlite")
LEGENDS = os.environ.get("EQL_GAME_DIR", "/path/to/EverQuest Legends")  # the game directory

CLASSES = ["WAR", "CLR", "PAL", "RNG", "SHD", "DRU", "MNK", "BRD",
           "ROG", "SHM", "NEC", "WIZ", "MAG", "ENC", "BST", "BER"]
RACES = ["HUM", "BAR", "ERU", "ELF", "HIE", "DEF", "HEF", "DWF", "TRL",
         "OGR", "HFL", "GNM", "IKS", "VAH", "FRG", "DRK"]
# Bit order of the slots mask. The window prints the two ears, wrists and
# fingers as one word each.
SLOTS = ["Charm", "Ear", "Head", "Face", "Ear", "Neck", "Shoulders", "Arms",
         "Back", "Wrist", "Wrist", "Range", "Hands", "Primary", "Secondary",
         "Fingers", "Fingers", "Chest", "Legs", "Feet", "Waist",
         "Power Source", "Ammo"]
SIZES = ["TINY", "SMALL", "MEDIUM", "LARGE", "GIANT"]
SKILLS = {0: "1H Slashing", 1: "2H Slashing", 2: "1H Piercing",
          3: "1H Blunt", 4: "2H Blunt", 5: "Archery", 7: "Throwing",
          27: "Archery",
          35: "2H Piercing", 45: "Hand to Hand"}
# In the order the window prints them.
STATS = [("astr", "Strength"), ("asta", "Stamina"), ("aagi", "Agility"),
         ("adex", "Dexterity"), ("awis", "Wisdom"), ("aint", "Intelligence"),
         ("acha", "Charisma"), ("hp", "HP"), ("mana", "Mana"),
         ("endurance", "End"), ("ac", "AC"),
         ("mr", "SV Magic"), ("fr", "SV Fire"), ("cr", "SV Cold"),
         ("dr", "SV Disease"), ("pr", "SV Poison"),
         ("svcorruption", "SV Void"), ("haste", "Haste"),
         ("regen", "HP Regen"), ("manaregen", "Mana Regen"),
         ("enduranceregen", "End Regen"), ("healamt", "Heal Amount"),
         ("spelldmg", "Spell Dmg"), ("clairvoyance", "Clairvoyance"),
         ("backstabdmg", "Backstab Dmg")]
# Augment slot types by number. Only the one the screenshots confirm: 229
# of 229 items read both ways put type 20 where the window says Ornamentation.
AUG_TYPES = {20: "Ornamentation"}


# The layout norrlog-collect wrote from 6bba507 (8 Dec): every field past
# the eighth effect block lands where it belongs.
NEW_LAYOUT = "eql-2026-12-08"

# What a record states outright and a later patch can change. Value is the
# window's (charisma), effects carry a label guessed from charges, and
# Attunable is inferred, so none of those overrule a screenshot.
RECORD_FIELDS = ("slot", "size", "weight", "skill", "base_dmg", "delay",
                 "classes", "races", "stats")
RECORD_FLAGS = {"No Trade", "Quest"}
# Flags the server sends and the Legends window never prints, so a
# screenshot reading cannot have them: they come from the record alone.
SERVER_ONLY = ("Tradeskill", "Magic")


def spell_names(path):
    names = {}
    with open(path, encoding="latin-1") as f:
        for line in f:
            p = line.split("^", 2)
            if len(p) > 1 and p[0].isdigit():
                names[int(p[0])] = p[1]
    return names


def bits(mask, table):
    return [table[i] for i in range(len(table)) if mask >> i & 1]


def who(mask, table):
    full = (1 << len(table)) - 1
    if mask & full == full:
        return ["ALL"]
    if mask == 0:
        return ["None"]
    out = []
    for n in bits(mask, table):
        if n not in out:
            out.append(n)
    return out


def aug_slots(hexs):
    """(type, visible) per slot, six bytes each: u32 type, u8 visible, u8."""
    out = []
    b = bytes.fromhex(hexs or "")
    for i in range(0, len(b) - 5, 6):
        t = int.from_bytes(b[i:i + 4], "little")
        if t and b[i + 4]:
            out.append(t)
    return out


def click_label(d):
    """Which of the window's three words a click is printed under.

    Unlimited charges (-1) is a Click Effect; a potion (itemtype 21) spends
    itself and is a Consumable Effect; anything else with charges is a Charge
    Effect. 80 of 81 clicks read both ways agree.
    """
    if d.get("clickcharges", -1) == -1:
        return "Click Effect"
    if d.get("itemtype") == 21:
        return "Consumable Effect"
    return "Charge Effect"


def reading(d, spells, layout="", complete=True):
    r = {"item": d["name"], "tier": 0, "source": "capture",
         "evidence": f"item record {d['id']}", "unmodified": True}
    # Flags, as norrlog's decoder and 1,049 screenshot readings agree:
    #   * `nodrop` 0 is No Trade (564 of 568).
    #   * Attunable has no byte in Legends; it is a tradeable item that can be
    #     worn (nodrop 1, slots non-zero), 108 of 110.
    #   * `questitem` is Quest, but only from layout eql-2026-12-08 on: the
    #     older layout read everything after the eighth effect block 35
    #     bytes early. Lore, Lore Equipped and Placeable are not in the record.
    new_layout = layout >= NEW_LAYOUT
    flags = []
    if not d.get("nodrop"):
        flags.append("No Trade")
    elif d.get("slots"):
        flags.append("Attunable")
    if new_layout and d.get("questitem"):
        flags.append("Quest")
    # `tradeskills`, the byte live EverQuest prints as "Tradeskill". Legends
    # sends it and does not print it; both layouts hold it where it belongs
    # (gems, ores, molds and Bandages are 1, gear is 0). Anything but 0 or 1
    # is not a reading of it.
    if d.get("tradeskills") == 1:
        flags.append("Tradeskill")
    # `magic`, live EverQuest's MAGIC ITEM line, also unprinted in Legends.
    # Both layouts hold it where it belongs: gear 660 of 693 and spell
    # scrolls are 1, tradeskill components 16 of 274 (9 Dec).
    if d.get("magic") == 1:
        flags.append("Magic")
    # `norent` 0 is Temporary. Both layouts read it from the item's head,
    # before anything the 12-08 layout moved (norlog, 9 Dec); the eight
    # zeros are an event token set (ids 20511-20516), two quest notes and a
    # no-drop helm, none seen since the layout change. The window prints
    # Temporary, so it is a record reading's flag only: a screenshot keeps
    # what it printed.
    if d.get("norent") == 0:
        flags.append("Temporary")
    if flags:
        r["flags"] = flags
    r["classes"] = who(d.get("classes", 0), CLASSES)
    # The mask is live EverQuest's race set (Shining Metallic Robes carries
    # the caster races), and the Legends window prints ALL for any of them.
    r["races"] = ["ALL"] if d.get("races") else ["None"]
    slots = []
    for n in bits(d.get("slots", 0), SLOTS):
        if n not in slots:
            slots.append(n)
    if slots:
        r["slot"] = " ".join(slots)
    if 0 <= d.get("size", -1) < len(SIZES):
        r["size"] = SIZES[d["size"]]
    r["weight"] = round(d.get("weight", 0) / 10, 1)
    if d.get("damage"):
        if d.get("itemtype") in SKILLS:
            r["skill"] = SKILLS[d["itemtype"]]
        r["base_dmg"] = d["damage"]
        if d.get("delay"):
            r["delay"] = d["delay"]
            r["ratio"] = round(d["damage"] / d["delay"], 3)
    # A few fields hold a shifted word on some records (Heal Amount
    # 201326592); a stat that size is the decoder, not the item.
    # The fields past the eighth effect block are right only in the new
    # layout; before it they held shifted words (Heal Amount 201326592).
    # A book's filename is text inside the record, and in the old layout it
    # moved every field after it: Treatise on the Triumvirate Arte read
    # Haste 1702125938.
    book = d.get("itemclass") == 2 or bool(d.get("book"))
    late = {"healamt", "spelldmg", "clairvoyance", "backstabdmg"}
    # A record re-read under the new layout from an old raw (complete 0) has
    # its head -- questitem and before -- and may run out before the late
    # fields: those are unknown, not zero (norrlog, 9 Dec).
    tail = new_layout and complete
    stats = [{"name": label, "value": d[k]} for k, label in STATS
             if d.get(k) and (tail or (k not in late and not book))]
    # Every piercer carries a backstab figure, equal to its damage unless
    # the item says otherwise, and the window prints only the exception:
    # Thornstinger (12/12) shows no line, Reactive Honed Gem of Uprising
    # (19 against 24) does.
    if d.get("backstabdmg") == d.get("damage"):
        stats = [s for s in stats if s["name"] != "Backstab Dmg"]
    if stats:
        r["stats"] = stats
    eff = []
    for kind, label in (("click", click_label(d)), ("proc", "Combat Effect"),
                        ("worn", "Worn Effect"), ("focus", "Focus Effect"),
                        ("bard", "Focus Effect")):
        sid = d.get(kind + "effect", -1)
        if sid is None or sid <= 0:
            continue
        # The record's own name for the effect where it has one: a token's
        # "Study Potential" is spell 7651, which the file calls Use Ability.
        name = d.get(kind + "name") or spells.get(sid)
        if not name:
            continue
        eff.append(f"{label}: {name}")
    if eff:
        r["effects"] = eff
    # The old layout packed the slots into one hex run; from eql-2026-12-08
    # each has its own augslotNtype and augslotNvisible.
    if "augslot1type" in d:
        augs = [d[f"augslot{i}type"] for i in range(1, 12)
                if d.get(f"augslot{i}type") and d.get(f"augslot{i}visible")]
    else:
        augs = aug_slots(d.get("unknown_augslots", ""))
    if augs and all(t in AUG_TYPES for t in augs):
        r["augment_slots"] = [AUG_TYPES[t] for t in augs]
    # `price` is the base value; the window prints it after the observer's
    # charisma and faction (4500 reads 4286), so it is not carried.
    return r


def load(game):
    """(record, layout, complete) for every item record of the game."""
    db = sqlite3.connect(f"file:{STORE}?mode=ro", uri=True)
    rows = db.execute(
        "SELECT data, layout, complete FROM records WHERE game = ? AND kind = 'item'",
        (game,))
    return [(json.loads(x), layout, bool(c)) for (x, layout, c) in rows]


def compare(caps, asset):
    held = {}
    for x in json.load(open(asset))["items"]:
        if (x.get("tier", 0) == 0 and not x.get("split_as")
                and x.get("source") != "capture"):
            held.setdefault(x["item"].lower(), x)
    diff = Counter()
    agree = Counter()
    seen = Counter()
    examples = {}

    def norm_eff(es):
        return sorted(e.split(",")[0].split(" (")[0] for e in es)

    for c in caps:
        s = held.get(c["item"].lower())
        if not s:
            continue
        for f in ("slot", "size", "weight", "skill", "base_dmg", "delay",
                  "classes", "races", "stats", "effects", "flags",
                  "value_copper"):
            a, b = c.get(f), s.get(f)
            if b in (None, "", []):
                continue
            seen[f] += 1
            if f == "stats":
                a = sorted((x["name"], x["value"]) for x in a or [])
                b = sorted((x["name"], x["value"]) for x in b)
            elif f == "effects":
                a, b = norm_eff(a or []), norm_eff(b)
            elif f == "flags":
                keep = {"No Trade", "Attunable", "Quest", "Augmentation"}
                a = sorted(set(a or []) & keep)
                b = sorted(set(b) & keep)
                # One copy attuned reads No Trade; see import-item-facts.py.
                if "Attunable" in a and "No Trade" in b:
                    b = sorted((set(b) - {"No Trade"}) | {"Attunable"})
            if a == b:
                agree[f] += 1
            else:
                diff[f] += 1
                examples.setdefault(f, []).append((c["item"], a, b))
    for f in seen:
        print(f"{f:13} {agree[f]:5} agree {diff[f]:5} differ")
        for e in examples.get(f, [])[:6]:
            print(f"    {e[0]}: capture {e[1]!r} / screenshot {e[2]!r}")


def update(held, c):
    """Bring a screenshot reading up to date with a newer item record.

    The screenshots are from August on and items have been changed since
    (Rubicite Breastplate's HP Regen 6 -> 3, Aloe made tradeable), but the
    screenshot holds the only slot the export has for the item. So the
    fields the record states outright are taken from it, and the rest --
    lore, value, what the window shows of the observer -- stay the
    screenshot's. Returns the fields changed.
    """
    changed = []
    for f in RECORD_FIELDS:
        a, b = c.get(f), held.get(f)
        if b in (None, "", []):
            continue  # the screenshot is silent; nothing to overrule
        if f == "stats":
            same = (sorted((x["name"], x["value"]) for x in a or [])
                    == sorted((x["name"], x["value"]) for x in b))
        else:
            same = a == b
        if not same:
            held[f] = a
            changed.append(f)
    # The window prints an empty Ornamentation slot on a line of its own,
    # and ten readings from December left it out. The record agreed with
    # every window that did transcribe it (666 of 666), so it fills the gap.
    if c.get("augment_slots") and not held.get("augment_slots"):
        held["augment_slots"] = c["augment_slots"]
        changed.append("augment_slots")
    flags = held.get("flags") or []
    # Tradeskill and Magic never come from the window, so they do not make a
    # silent screenshot a speaking one: counting one, a second run overruled
    # flags the first had left alone (Beacon Mount's No Trade, 9 Dec).
    if [f for f in flags if f not in SERVER_ONLY]:
        want = set(c.get("flags") or []) & RECORD_FLAGS
        have = set(flags) & RECORD_FLAGS
        # One copy attuned reads No Trade on its window; see compare().
        if "Attunable" in (c.get("flags") or []):
            have -= {"No Trade"}
        if want != have:
            held["flags"] = [x for x in flags if x not in RECORD_FLAGS] + sorted(want)
            changed.append("flags")
    if changed:
        # Not in `evidence`: that is a comma list of screenshots, and a note
        # appended to it read as one more shot, which import-item-facts then
        # added the real screenshot beside.
        held["updated_from"] = c["evidence"]
        held["updated_from_record"] = sorted(
            set(held.get("updated_from_record") or []) | set(changed))
    return changed


def unnote(x):
    """Take the old `; updated from item record N` off a reading's evidence."""
    ev = x.get("evidence", "")
    if "; updated from " not in ev:
        return
    ev, _, rec = ev.partition("; updated from ")
    x["updated_from"] = rec.strip()
    seen = []
    for s in ev.split(","):
        if s.strip() and s.strip() not in seen:
            seen.append(s.strip())
    x["evidence"] = ", ".join(seen)


def fold(caps, asset, fresh=()):
    """Add a capture reading for every item the asset has no reading of.

    A screenshot reading of an item wins over a capture of it: the export
    keys readings on (contributor, item, grade), so the two cannot both
    stand, and the screenshot carries what the decoder does not read yet --
    lore, flags, races, value. Earlier capture readings are replaced
    wholesale, so a rerun after a decoder fix takes effect.

    One name with several records whose readings differ (a scroll per class,
    the Bixie Stinger pair) is skipped: the name alone cannot say which.
    """
    doc = json.load(open(asset))
    kept = [x for x in doc["items"] if x.get("source") != "capture"]
    for x in kept:
        unnote(x)
    have = {x["item"].replace("`", "'").lower() for x in kept
            if x.get("tier", 0) == 0}
    by_name = {}
    for c in caps:
        by_name.setdefault(c["item"].replace("`", "'").lower(), []).append(c)
    added = ambiguous = 0
    by_fresh = {}
    for c in fresh:
        by_fresh.setdefault(c["item"].replace("`", "'").lower(), []).append(c)
    updated = []
    for x in kept:
        if x.get("tier", 0) != 0 or x.get("split_as"):
            continue
        cs = by_fresh.get(x["item"].replace("`", "'").lower(), [])
        bodies = {json.dumps({f: v for f, v in r.items() if f != "evidence"},
                             sort_keys=True) for r in cs}
        if len(bodies) == 1:
            got = update(x, cs[0])
            if got:
                updated.append(f"{x['item']} ({', '.join(got)})")
    # The window never prints Tradeskill or Magic, so a screenshot reading
    # cannot have them; each comes from the record, from any layout, where
    # every record of the name agrees.
    flagged = {f: 0 for f in SERVER_ONLY}
    for x in kept:
        if x.get("tier", 0) != 0 or x.get("split_as"):
            continue
        rs = by_name.get(x["item"].replace("`", "'").lower(), [])
        for f in SERVER_ONLY:
            if rs and all(f in (r.get("flags") or []) for r in rs):
                if f not in (x.get("flags") or []):
                    x["flags"] = (x.get("flags") or []) + [f]
                    flagged[f] += 1
    for k, rs in sorted(by_name.items()):
        if k in have:
            continue
        bodies = {json.dumps({f: v for f, v in r.items() if f != "evidence"},
                             sort_keys=True) for r in rs}
        if len(bodies) > 1:
            ambiguous += 1
            continue
        r = dict(rs[0])
        r["evidence"] = ", ".join(x["evidence"] for x in rs)
        kept.append(r)
        added += 1
    doc["items"] = kept
    with open(asset, "w") as f:
        json.dump(doc, f, indent=1, ensure_ascii=False)
        f.write("\n")
    print(f"{added} capture reading(s) folded into {asset}; "
          f"{len(have)} item(s) already read from a screenshot; "
          f"{ambiguous} name(s) with differing records skipped; "
          f"{len(updated)} screenshot reading(s) brought up to date from a "
          f"newer record: {', '.join(updated)}; "
          + "; ".join(f"{f} added to {n} screenshot reading(s) from the record"
                      for f, n in flagged.items()))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--game", default="eql", choices=["eql"])
    ap.add_argument("--spells", default=os.path.join(LEGENDS, "spells_us.txt"))
    ap.add_argument("--compare")
    ap.add_argument("--fold", metavar="ASSET",
                    help="add readings for items ASSET has none of")
    ap.add_argument("-o")
    a = ap.parse_args()
    spells = spell_names(a.spells)
    rows = load(a.game)
    caps = [reading(d, spells, lay, full) for d, lay, full in rows]
    # Only a whole new-layout record may bring a screenshot up to date: one
    # that stops short would read its missing stats as gone.
    fresh = [reading(d, spells, lay, full) for d, lay, full in rows
             if lay >= NEW_LAYOUT and full]
    if a.compare:
        compare(caps, a.compare)
        return
    if a.fold:
        fold(caps, a.fold, fresh)
        return
    if not a.o:
        sys.exit("give -o or --compare")
    json.dump({"items": caps}, open(a.o, "w"), indent=1)
    print(f"{len(caps)} capture reading(s) -> {a.o}")


if __name__ == "__main__":
    main()
