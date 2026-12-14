#!/usr/bin/env python3
"""Fold a batch of transcribed item tooltips into `assets/item-facts.json`.

Tooltip readings are the one part of this site that no log can supply: the
client never writes an item's numbers anywhere, so a screenshot and somebody
reading it is the only route. That makes them expensive, and it makes merging
two people's batches something worth doing carefully rather than by hand.

`eqldb-export --item-facts` reads the asset this writes. The export keys a
reading on the item and its grade — `PRIMARY KEY (contributor, base_key,
tier)` — so two readings of the same item at the same grade are one row, and
which of them wins has to be a decision rather than whichever sorted last.

What this does not do is decide quietly. Every disagreement between the two
files is printed: a field where they hold different values, a screenshot each
attributes to a different item, a reading present in one and not the other.
Merging is cheap to redo and a silently overwritten reading is not.

# A batch disagrees with itself before it disagrees with us

A batch holds one reading per photographed window, and the same item is
routinely photographed twice — on two servers, or twice on one. 60 of the 700
readings in the batch this was written against share a key with another, which
is the capture discipline working rather than a fault.

They have to be folded to one reading before the batch meets the held file,
because the export keys on `(contributor, base_key, tier)` and will collapse
them anyway. Folding them here rather than there is the difference between a
decision and an accident. Left unfolded they also make the report lie: each
one is compared against whatever the previous one just wrote, so a single
pair prints twice, in opposite directions, as though the held file held both
values.

# Two fields describe the observer, not the item

Where readings of one item disagree, the honest question is whether the item
has one answer at all. Twice it does not:

  * `dmg_bon` is a function of the character's level and the weapon's delay,
    so it describes whoever held the camera. Settled in `e345162`, which took
    it off the item page for this reason and named the six weapons whose two
    readings disagree — the same six this still sees. Neither figure is the
    item's, and no reading records the observer's level, so they cannot be
    qualified after the fact either. Where two readings disagree the field is
    dropped from the folded reading rather than won by one of them.

  * `Attunable` and `No Trade` are one axis, not two flags. An attunable item
    becomes no-trade once it is attuned, so the same item reads differently
    before and after, and the difference is the state of that copy. The
    evidence is that in 1,249 readings no reading has ever carried both, and
    that every flag disagreement on file is exactly this pair with the other
    flags steady across it. `Attunable` is the item's property and `No Trade`
    is what became of one copy, so the fold keeps `Attunable` and says so.

Everything else that disagrees is a transcription question, and gets a
majority where the readings supply one and a named pick where they do not.

# The fields it will not carry

A batch may hold more than `ItemFacts` models — a bow's `range`, a dagger's
`backstab_dmg`, a bag's `capacity`. Those stay in the file, because the file
is committed and a field that is written down can be used later, but the
export ignores what it does not know about. They are listed on the way past so
that "the site does not show this yet" is a thing somebody decided rather than
something that happened.

Two are dropped outright and on purpose:

  * `unmodified`, and the `checkbox_label` beside it. The client's item window
    carries a checkbox that is labelled "Unmodified" on some items and
    "Modified" on others -- both observed in the same batch, both unticked --
    and one polarity cannot be right for both. `ItemFacts.unmodified` is
    documented as null-means-nobody-recorded-it precisely so that an open
    question is not written down as an answer, so the open question is what
    gets written down.

Usage:
    tools/import-item-facts.py BATCH.json [-o assets/item-facts.json]
                               [--prefer batch|existing] [--dry-run]
"""

import argparse
import json
import pathlib
import re
import sys

# Everything `eqldb_core::bundle::ItemFacts` models. Anything else in a batch
# is preserved in the file and named in the report.
KNOWN = {
    "item", "server", "ruleset", "tier", "source", "unmodified", "evidence",
    "flags", "classes", "races", "slot", "size", "weight", "skill",
    "base_dmg", "delay", "dmg_bon", "ratio", "stats", "effects", "augments",
    "note", "lore", "value_copper", "augment_slots", "converts_to",
    # Not in `ItemFacts`, and carried anyway: `value_text` is the line the
    # client printed and the only reason `value_copper` can be checked at
    # all. The other two are the capture side saying its crops disagree.
    "value_text", "value_copper_variants", "value_note",
}

# What the client's coin words are worth, in copper.
COIN = {"platinum": 1000, "gold": 100, "silver": 10, "copper": 1}

# "25 platinum 7 gold 1 silver 4 copper", in any subset.
COIN_PART = re.compile(r"(\d+)\s*(platinum|gold|silver|copper)\b", re.I)


def coin(text):
    """The printed value line as a number, or None if it is not one.

    The line is the client speaking and the total beside it is somebody
    typing. Where the two disagree the line wins, because a number derived
    from it cannot drift and a transcribed one already has: twelve readings
    arrived with the platinum multiplied by ten, and one — Azure Sleeves —
    with a zero inserted in the middle, which is not a multiplier at all but
    a finger slipping. Deriving here as well as upstream is not distrust of
    the batch; it makes the failure impossible rather than caught when
    somebody happens to hold an older reading to compare against.
    """
    if not isinstance(text, str):
        # A list is the capture side saying its crops print different lines,
        # which is a disagreement to preserve rather than a value to pick
        # from. It carries `value_copper_variants` instead.
        return None
    t = text.strip().lower()
    if not t:
        return None
    # The client's way of saying nothing, and a real answer: the site prints
    # "absolutely nothing" for zero and nothing at all for absent.
    if t in ("absolutely nothing", "nothing", "0", "none"):
        return 0
    parts = COIN_PART.findall(t)
    if not parts:
        return None
    # Every word has to be accounted for, or a line this does not understand
    # would silently come out as the sum of the parts it did.
    if len(re.findall(r"\d+", t)) != len(parts):
        return None
    return sum(int(n) * COIN[w.lower()] for n, w in parts)


# Recorded, and deliberately not imported. See the module docstring.
REFUSED = {"unmodified", "checkbox_label"}

# Order carries no meaning in these: the client prints a stat block in its own
# order and a transcriber records it in reading order, so the same set arriving
# shuffled is one reading of one item, not two claims about it.
UNORDERED = {"flags", "classes", "races", "stats"}

# Describes whoever held the camera. See the module docstring.
OBSERVER = {"dmg_bon"}

# The two states of one flag, not two flags. See the module docstring.
ATTUNED, ATTUNABLE = "No Trade", "Attunable"

GRADE = re.compile(r"\s*\+(\d{1,2})$")


def tier_of(name):
    """The grade in a name. `Fangol +10` is a reading about the +10 copy."""
    m = GRADE.search(name.strip())
    return int(m.group(1)) if m else 0


def base_of(name):
    return GRADE.sub("", name.strip()).strip()


def spelling(name):
    """A name with the apostrophe question set aside.

    The client writes `` Kelin`s Seven Stringed Lute `` with a backtick, and an
    earlier pass through this file "corrected" fourteen such names to a
    straight quote. eqldb keys an item on `trim().to_lowercase()` and folds no
    punctuation, so the two spellings are two items: two pages, and a drop
    table split down the middle.

    Folding them here means a held reading and an arriving one meet on the
    same key whichever way each spells it, and the batch's spelling wins the
    row, which is the client's. That is the same rule as `cd1dc7a` -- the
    client's own spelling settles a transcription of it -- applied to the one
    character that decides identity.
    """
    return name.replace("`", "'")


KEYS_RS = pathlib.Path(__file__).resolve().parent.parent / "crates/eqldb-core/src/store/keys.rs"


def _scroll_splits():
    """`SCROLL_SPLITS` from keys.rs, read rather than copied so the two agree."""
    text = KEYS_RS.read_text(encoding="utf-8")
    m = re.search(r"pub const SCROLL_SPLITS: &\[&str\] = &\[(.*?)\];", text, re.S)
    if not m:
        sys.exit(f"import-item-facts: no SCROLL_SPLITS in {KEYS_RS}")
    return {n.lower(): n for n in re.findall(r'"([^"]+)"', m.group(1))}


SCROLL_SPLITS = _scroll_splits()
ONE_CLASS = re.compile(r"^([A-Z]{3})\(\d+\)$")


def scroll_class(row):
    """`Spell: Bounce (WIZ)` for a one-class copy of a per-class scroll.

    The same rule as `store::scroll_class_name` (EQLDB-74): a scroll in
    SCROLL_SPLITS whose Level Needed names one class is that class's copy,
    a different item from the shared one. None for anything else.
    """
    name = SCROLL_SPLITS.get(base_of(row["item"]).lower())
    tokens = (row.get("level_needed") or "").split()
    if name and len(tokens) == 1:
        m = ONE_CLASS.match(tokens[0])
        if m:
            return f"{name} ({m.group(1)})"
    return None


def key_of(row):
    """What the export will collapse on: the base item and its grade.

    `split_as` is part of that identity and not just another field. The
    ingest resolves a reading's base key through it -- `store::split_twin`
    then `base_key(&f.split_as)` -- so two readings that share a name but
    name different halves of an `ITEM_SPLITS` pair are two rows there, not
    one.

    Keying on `item` alone folded them here first, before the export ever
    saw them, and the surviving row was whichever won the merge. `Illegible
    Scroll` is two items, ids 12719 and 13225, and the fold took `TINY` from
    the Mistmoore one and "absolutely nothing" from the Oracle one onto a
    single row that described neither -- and dropped the `split_as` that
    would have separated them, because the winning row did not carry one.
    A disambiguator this file discards is worse than none: it means the
    transcriber recorded which half they looted and the pipeline threw it
    away without a word.

    The grade still comes from `item`, which is where the client writes it;
    `split_as` names the item, not the rung.
    """
    name = row.get("split_as") or scroll_class(row) or row["item"]
    return (spelling(base_of(name).lower()),
            row.get("tier", tier_of(row["item"])))


def load(path):
    doc = json.load(open(path, encoding="utf-8"))
    if isinstance(doc, list):
        return {}, doc
    return doc, doc.get("items", [])


def stated(v):
    """Whether a reading says anything about a field."""
    return v not in (None, "", [], {})


def canon(field, value):
    """A value in a form two readings can be compared on.

    Order is stripped from the fields it means nothing in, so a shuffled stat
    block does not read as a second opinion. Everything else compares as it
    is.
    """
    if field in UNORDERED and isinstance(value, list):
        return tuple(sorted(json.dumps(v, sort_keys=True) for v in value))
    return json.dumps(value, sort_keys=True)


def differences(a, b):
    """Fields the two readings both state and state differently.

    Evidence is excluded: two people photographing the same item is the point,
    not a conflict. It is reported separately, and only where the same
    filename is attributed to different items -- which is the case that means
    one of the two folders has been renumbered.

    So is `dmg_bon`, which is the observer's number rather than the item's and
    is expected to differ between two readings. See the module docstring.

    And so is the attunement axis. `Attunable` and `No Trade` are one flag in
    two states, and the fold inside a batch has always known that — but this
    comparison runs across the boundary between what is held and what is
    arriving, and did not. Golem Metal Wand and Selo`s Drums of the March each
    reported a flag disagreement that is the same "one copy was attuned" the
    batch fold resolves silently for everything else.
    """
    out = []
    for f in sorted((set(a) | set(b)) & KNOWN):
        if f in ("evidence", "source", "server", "ruleset") or f in OBSERVER:
            continue
        x, y = a.get(f), b.get(f)
        if not stated(x) or not stated(y):
            continue
        if f == "flags" and _attunement_only([a, b]):
            continue
        if canon(f, x) != canon(f, y):
            out.append((f, x, y))
    return out


def shots(row):
    """A reading may cite several screenshots, comma-joined."""
    return [s.strip() for s in str(row.get("evidence", "")).split(",") if s.strip()]


def unclaim_class_shots(rows):
    """Take a class copy's screenshot off the other copies of its scroll.

    Before EQLDB-74 the copies of a per-class scroll were folded into one
    row, and evidence is additive, so that row cites every copy's window.
    Once a copy has a row of its own, a window it cites shows that copy and
    nothing else. Returns how many citations were taken off.
    """
    claimed = {}
    for r in rows:
        if scroll_class(r):
            for x in shots(r):
                claimed.setdefault(base_of(r["item"]).lower(), {}).setdefault(x, set()).add(key_of(r))
    taken = 0
    for r in rows:
        mine = claimed.get(base_of(r["item"]).lower())
        if not mine:
            continue
        k = key_of(r)
        keep = [x for x in shots(r) if not (mine.get(x, set()) - {k})]
        if keep and len(keep) < len(shots(r)):
            taken += len(shots(r)) - len(keep)
            r["evidence"] = ", ".join(keep)
    # A row left with nothing keeps what it had: a window both copies cite
    # is a question for a person, not something to resolve by deletion.
    return taken


def true_shot(manifest, row):
    """The one screenshot that actually shows this reading.

    A batch may cite several, and the extras are not corroboration: a
    transcriber that groups near-identical windows files the neighbours under
    one name, so the list can name screenshots showing something else
    entirely. Observed: a `Bear Meat` reading citing seven, of which the
    second is Spider Silk -- different weight, different value, its own item.

    The crop manifest settles it. Each window is cropped to its own file, and
    the crop named for the item without a `_2` suffix is the one its name and
    numbers were read from; the suffixed ones are the absorbed neighbours. So
    the unsuffixed crop's screenshot is the evidence, and the rest are
    dropped rather than recorded as showing an item they do not.

    # The reading's own crops decide, not its name

    This searched the manifest by item name and returned the unsuffixed
    crop's screenshot. That assumes one name is one item, and `ITEM_SPLITS`
    exists because it is not. `Illegible Scroll` is two items: the Mistmoore
    one owns `eql_illegible_scroll.png` and the Oracle one owns `_3` and
    `_4`, both suffixed. Asked by name, this handed the Oracle reading
    EQ001960 -- the *other* scroll's window -- so a correctly transcribed
    reading ended up citing a screenshot that does not show it.

    A reading already lists the crops it was read from, and a crop names one
    window. So the row's own crops are what is searched, and the name is
    consulted only when a reading carries none.
    """
    by_file = {pathlib.Path(c.get("file", "")).name: c for c in manifest}
    crops = row.get("crops") or []
    if isinstance(crops, str):
        crops = [crops]
    mine = [by_file[pathlib.Path(f).name] for f in crops
            if pathlib.Path(f).name in by_file]
    if not mine:
        # No crops on the reading: fall back to the name, which is right for
        # every item the game does not give a twin.
        want = row["item"].strip().lower()
        mine = [c for c in manifest
                if c.get("item", "").split(" (")[0].strip().lower() == want]
    best = None
    for c in mine:
        stem = pathlib.Path(c.get("file", "")).stem
        if not re.search(r"_\d+$", stem):
            return c.get("screenshot", "")
        best = best or c.get("screenshot", "")
    return best or ""


def where(row):
    """How to find the window a reading was read from, for a report."""
    crops = row.get("crops") or []
    if isinstance(crops, str):
        crops = [crops]
    return ", ".join(crops) or row.get("evidence", "") or "?"


def settle(field, group):
    """One value for a field the readings of one item state differently.

    A majority decides where there is one -- three readings of Djarn's ring
    saying 109, 109 and 108 are not a stalemate. Where there is not, the
    reading whose crop sorts first wins, which is arbitrary but is at least
    the same arbitrary choice every time this is run, and the pick is printed
    either way. Nothing here is silent.
    """
    tally = {}
    for r in group:
        if not stated(r.get(field)):
            continue
        tally.setdefault(canon(field, r[field]), []).append(r)
    if not tally:
        return None, []
    ranked = sorted(tally.values(),
                    key=lambda rs: (-len(rs), sorted(where(r) for r in rs)[0]))
    winner = ranked[0]
    decided = "majority" if len(winner) > len(ranked[1]) else "first crop"
    return winner[0][field], [
        (rs[0][field], [where(r) for r in rs], rs is winner, decided)
        for rs in ranked
    ]


def fold(group, report):
    """Readings of one item and grade, folded into the one the export keeps.

    The batch photographs an item as often as it meets it, so this is the
    ordinary case rather than the exceptional one. Only what the readings
    state differently needs deciding, and most of them state nothing
    differently at all.
    """
    out = dict(group[0])
    for f in sorted({f for r in group for f in r if f in KNOWN} - REFUSED):
        if f in ("evidence", "source", "server", "ruleset"):
            continue
        values = {canon(f, r[f]) for r in group if stated(r.get(f))}
        if len(values) <= 1:
            for r in group:
                if stated(r.get(f)):
                    out[f] = r[f]
                    break
            continue

        if f in OBSERVER:
            # Not the item's number. Dropped rather than won -- e345162.
            out.pop(f, None)
            report.append(
                f"    {group[0]['item']}: {f} reads "
                + " and ".join(sorted({str(r[f]) for r in group
                                       if stated(r.get(f))}))
                + " — the observer's, not the item's; dropped")
            continue

        if f == "flags" and _attunement_only(group):
            out[f] = _unattuned(group)
            report.append(
                f"    {group[0]['item']}: flags differ only on "
                f"{ATTUNABLE}/{ATTUNED} — one copy was attuned; "
                f"kept {ATTUNABLE}")
            continue

        value, ranked = settle(f, group)
        out[f] = value
        how = ranked[0][3]
        report.append(f"    {group[0]['item']}: {f} — {how}")
        for val, crops, won, _ in ranked:
            report.append(f"        {'*' if won else ' '} {val!r}  "
                          f"{', '.join(crops)}")

    # Every window this item was seen through, kept whole.
    seen = sorted({s for r in group for s in shots(r)})
    if seen:
        out["evidence"] = ", ".join(seen)
    crops = sorted({c for r in group for c in (r.get("crops") or [])})
    if crops:
        out["crops"] = crops
    servers = sorted({r["server"] for r in group if r.get("server")})
    if servers:
        out["server"] = ", ".join(servers)
    return out


def _attunement_only(group):
    """Whether the flag lists differ on the attunement axis and nothing else."""
    axis = {ATTUNABLE, ATTUNED}
    rest = {frozenset(set(r["flags"]) - axis) for r in group
            if stated(r.get("flags"))}
    seen = {f for r in group for f in (r.get("flags") or [])} & axis
    return len(rest) == 1 and len(seen) == 2


def _unattuned(group):
    """The flags of the copy that had not been attuned yet, order kept."""
    for r in group:
        if ATTUNABLE in (r.get("flags") or []):
            return r["flags"]
    return group[0].get("flags", [])


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("batch")
    ap.add_argument("-o", "--out", default="assets/item-facts.json")
    ap.add_argument(
        "--prefer",
        choices=("batch", "existing"),
        default="batch",
        help="which side wins where the two state a field differently",
    )
    ap.add_argument("--dry-run", action="store_true",
                    help="report and write nothing")
    args = ap.parse_args()

    head, incoming = load(args.batch)

    # The batch's own crop manifest, where it has one, is a better authority
    # on which screenshot shows what than the reading's evidence list.
    manifest = []
    mpath = pathlib.Path(args.batch).parent / "crop_manifest.json"
    if mpath.exists():
        m = json.load(open(mpath, encoding="utf-8"))
        manifest = m if isinstance(m, list) else m.get("crops", [])
    existing_head, existing = ({}, [])
    if pathlib.Path(args.out).exists():
        existing_head, existing = load(args.out)

    say(f"{len(existing)} reading(s) held, {len(incoming)} arriving")

    # --- what the export cannot carry -----------------------------------
    extra = {}
    for r in incoming:
        for f in set(r) - KNOWN - REFUSED:
            extra.setdefault(f, 0)
            extra[f] += 1
    if extra:
        say("fields kept in the file but not modelled by the export:")
        for f, n in sorted(extra.items(), key=lambda kv: -kv[1]):
            say(f"    {f:18} on {n} reading(s)")
    refused = {f: sum(1 for r in incoming if f in r) for f in REFUSED}
    for f, n in refused.items():
        if n:
            say(f"dropped {f} from {n} reading(s) — see this tool's header")

    # --- screenshots the two files attribute differently -----------------
    def by_shot(rows):
        out = {}
        for r in rows:
            for s in shots(r):
                out.setdefault(s, set()).add(
                    spelling(base_of(r["item"]).lower()))
        return out

    mine, theirs = by_shot(existing), by_shot(incoming)
    clashes = [(s, mine[s], theirs[s]) for s in sorted(mine & theirs.keys())
               if mine[s] != theirs[s]]
    if clashes:
        say(f"{len(clashes)} screenshot(s) attributed to different items by "
            f"the two files — one folder has been renumbered:")
        for s, a, b in clashes:
            say(f"    {s}: held={sorted(a)} arriving={sorted(b)}")

    # --- merge ------------------------------------------------------------
    merged, order = {}, []
    for r in existing:
        k = key_of(r)
        if k not in merged:
            order.append(k)
        merged[k] = dict(r)

    # --- the batch folded onto itself ------------------------------------
    #
    # Before the batch can disagree with the held file it has to agree with
    # itself: the export keeps one row per (item, grade) and the batch holds
    # one reading per window. See the module docstring.
    added, replaced, conflicted = 0, 0, 0
    dropped_shots = {}
    prepared, groups = [], {}
    derived, corrected, unreadable = 0, [], []
    for r in incoming:
        row = {f: v for f, v in r.items() if f not in REFUSED}
        row.setdefault("tier", tier_of(row["item"]))
        # The printed line settles the total, wherever the two came from.
        if "value_text" in row:
            n = coin(row["value_text"])
            if n is None:
                if isinstance(row["value_text"], str):
                    unreadable.append((row["item"], row["value_text"]))
            else:
                if row.get("value_copper") not in (None, n):
                    corrected.append((row["item"], row["value_copper"], n,
                                      row["value_text"]))
                elif "value_copper" not in row:
                    derived += 1
                row["value_copper"] = n
        if manifest and len(shots(row)) > 1:
            one = true_shot(manifest, row)
            if one:
                dropped_shots[row["item"]] = [s for s in shots(row) if s != one]
                row["evidence"] = one
        k = key_of(row)
        if k not in groups:
            groups[k] = []
            prepared.append(k)
        groups[k].append(row)

    if corrected:
        say(f"{len(corrected)} transcribed total(s) disagreed with the line "
            f"the client printed; the line wins:")
        for item, was, now, text in corrected:
            say(f"    {item}: {was} -> {now}   ({text})")
    if derived:
        say(f"{derived} reading(s) had a printed line and no total; derived it")
    if unreadable:
        say(f"{len(unreadable)} value line(s) this could not read, left as they "
            f"came:")
        for item, text in unreadable[:10]:
            say(f"    {item}: {text!r}")

    doubled = [k for k in prepared if len(groups[k]) > 1]
    decisions = []
    incoming = []
    for k in prepared:
        g = groups[k]
        incoming.append(fold(g, decisions) if len(g) > 1 else g[0])
    if doubled:
        n = sum(len(groups[k]) for k in doubled)
        say(f"{n} arriving reading(s) share {len(doubled)} item(s) between "
            f"them — the same window photographed more than once, folded to "
            f"one reading each")
    if decisions:
        say("what the batch had to be asked about itself:")
        for line in decisions:
            say(line)

    for r in incoming:
        row = r
        k = key_of(row)
        if k not in merged:
            order.append(k)
            merged[k] = row
            added += 1
            continue
        diffs = differences(merged[k], row)
        if diffs:
            conflicted += 1
            say(f"disagreement on {row['item']!r}:")
            for f, x, y in diffs:
                say(f"    {f:12} held={x!r}")
                say(f"    {'':12} arriving={y!r}")
        if args.prefer == "batch":
            # Evidence is additive: both photographs are worth keeping.
            both = sorted(set(shots(merged[k])) | set(shots(row)))
            row["evidence"] = ", ".join(both)
            # The attunement axis does not follow "the batch wins". Preferring
            # the arriving row wholesale is right for a transcription, and
            # wrong here: if the held reading is the one taken before the copy
            # was attuned, it holds `Attunable`, which is the item's property,
            # and the arriving `No Trade` is what became of somebody's copy.
            # Whichever side it came from, the unattuned reading is the one
            # about the item.
            if _attunement_only([merged[k], row]):
                row["flags"] = _unattuned([merged[k], row])
            merged[k] = row
            replaced += 1

    out = list(existing_head) and dict(existing_head) or dict(head)
    out.setdefault("note", head.get("note", ""))
    out.setdefault("source", head.get("source", ""))
    # No top-level "server". It used to be the default for every entry
    # that named none, which meant a reading could not say it did not
    # know -- and because the head is taken from the existing asset,
    # the old default outlived every batch that tried to correct it.
    out["items"] = [merged[k] for k in order]
    unclaimed = unclaim_class_shots(out["items"])
    if unclaimed:
        say(f"{unclaimed} screenshot citation(s) moved off a scroll's shared row "
            f"onto its class copy (EQLDB-74)")

    if dropped_shots:
        n = sum(len(v) for v in dropped_shots.values())
        say(f"{len(dropped_shots)} reading(s) cited {n} screenshot(s) that show "
            f"something else; evidence narrowed to the crop each was read from")
    say(f"{added} new, {replaced} replaced, {conflicted} with a stated "
        f"disagreement — {len(out['items'])} reading(s) total")

    if args.dry_run:
        say("dry run; nothing written")
        return 0
    with open(args.out, "w", encoding="utf-8") as fh:
        json.dump(out, fh, indent=1, ensure_ascii=False)
        fh.write("\n")
    say(f"wrote {args.out}")
    return 0


def say(msg):
    print(f"import-item-facts: {msg}", file=sys.stderr)


if __name__ == "__main__":
    sys.exit(main())
