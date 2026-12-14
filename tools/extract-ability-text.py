#!/usr/bin/env python3
"""Read the ability, stance and invocation text out of the client binary.

The Actions window's tooltips are the only place the game shows what an
ability does, and until now the only way to get that text here was to
photograph the window and transcribe it. That was never true. The strings the
window renders are in `eqgame.exe`, in one contiguous block, in the clear.

This is the same bargain the rest of `tools/` already takes with
`spells_us.txt`, `dbstr_us.txt` and the DDS icon sheets: read a local
installation for facts about the game. The executable is a less usual place
to read from than a text file, so it is worth saying plainly what this does
and does not do. It recovers **strings the client displays to its own
player** — the same sentences a screenshot would have captured, minus the
transcription risk. It does not read code, and the output is data about the
game in the same sense a spell description is.

# Why the result can be believed

Ten of these strings describe abilities that were already captured
independently, by hand, from in-game tooltips: four stances and six
invocations. They match **word for word**.

That is the control, and it is the reason this file exists rather than a
one-off `strings | grep`. A method that reproduces ten known-good
descriptions exactly is a method that can be trusted about the thirty-nine it
is the only source for. `--verify` re-runs that check against a JSON export
of what is already stored, and a mismatch is a hard failure: if the ten stop
agreeing, the assumption that these strings are the tooltip text has broken,
and nothing here should be imported until somebody has found out why.

# Why the mapping is a written table and not an inference

The descriptions are unlabelled. The client keeps the names in a *different*
block, in a *different* order, so the two cannot be zipped together:

    names        Balanced, Evasive, Mage Hunter, Defensive, Offensive, ...
    descriptions Defensive, Offensive, Mage Hunter, Evasive, Balanced, ...

Five of the nine line up by coincidence and four do not, which is the worst
possible arrangement — enough agreement to look like a working rule, enough
disagreement to be wrong in production. There is also at least one
description in the invocation run with no invocation to belong to.

So each entry below carries an **anchor**: a fragment distinctive enough to
pick out exactly one string. If an anchor matches nothing, or matches more
than one, that is an error rather than a best guess. A heuristic that reads
names out of the prose would be quietly wrong on the handful that do not name
themselves, and quietly wrong is the failure this project spends the most
effort avoiding.

# What this cannot give

Reuse times, class lists, and the Actions window's category. `Reuse: %i sec`
is a format string — the number is computed from a table, and the class masks
are binary too. The category is the window's own tab, and the tabs are not a
tidy taxonomy: the rows already held sit under `Bash`, `Kick` and `Cleave`,
so there is no rule that would place `Backstab` without inventing one.

`Stance` and `Invocation` are the exception, and only because the client
names them itself in its `CMD_*_Stance` and `CMD_*_Invocation` commands. That
is evidence rather than inference, so those two categories are set here and
the other forty-one are left empty.

Those three fields are the whole remaining reason to photograph the Actions
window — three fields rather than a wall of text.

# Names, and which ones are actually known

`tooltip_title` is certain: it is the heading string the client itself pairs
with the ability. The **row** name — what the Actions list calls it — is a
different string, and it is not always the same one. The row says `Empower`
where the tooltip says `Empowering Invocation`, and `Defense Stance` where
the tooltip says `Defensive Stance`.

For anything already stored, the row name is known and is used. For anything
new, there is no honest way to derive it, so `name_confirmed` is false and
the name is a placeholder taken from the heading. Reconciling those is a job
for whoever next opens the Actions window; this file will not guess and then
present the guess as a fact.

Usage:
    tools/extract-ability-text.py "/path/to/EverQuest Legends" \\
        [--verify held.json] [-o abilities-from-client.json]
"""

import argparse
import json
import pathlib
import re
import sys
import time

# What `--bundle` writes, so this can be ingested without going through
# `eqldb-export`.
#
# That tool builds a bundle *around a parser history* — it opens the history
# database and carries drops, kills, vendor prices and the rest along with
# whatever the flags supplied. There is no parser history behind the client's
# own binary, and asking for one produces a bundle in which `client` asserts
# five thousand of somebody's drops. Since a bundle replaces everything its
# contributor previously said, that is not a cosmetic problem.
#
# So the bundle is written here instead: one contributor, one kind of fact,
# nothing borrowed from anyone's play.
BUNDLE_VERSION = 2
CONTRIBUTOR = "client"

# A run of printable bytes long enough to be a sentence rather than a symbol
# name. Twenty is comfortably below the shortest description here ("This
# ability attempts to disarm a nearby trap." is 44) and comfortably above the
# identifiers that would otherwise flood the output.
MIN_RUN = 20
PRINTABLE = re.compile(rb"[\x20-\x7e]{%d,}" % MIN_RUN)

# The client breaks tooltip paragraphs with a literal tag, in either case.
PARA = re.compile(r"<br>\s*<br>", re.I)
MACRO = re.compile(r"<br>\s*<br>\s*Macro command[^:]*:\s*(?P<cmd>/\S+)", re.I)

# name, tooltip_title, category, anchor
#
# `name` is the Actions-window row where that is known from a capture, and a
# placeholder equal to the heading where it is not — see `KNOWN` below, which
# is what decides between the two.
ENTRIES = [
    # --- stances: nine, from the client's own CMD_*_Stance commands ---
    ("Defense Stance", "Defensive Stance", "Stance",
     "All incoming physical damage is reduced by 50%"),
    ("Offense Stance", "Offensive Stance", "Stance",
     "Outgoing melee damage is increased by 100%"),
    ("Mage Hunter Stance", "Mage Hunter Stance", "Stance",
     "All incoming magical damage is reduced by 50%"),
    ("Evasive Stance", "Evasive Stance", "Stance",
     "95% chance to evade all incoming attacks"),
    ("Balanced Stance", "Balanced Stance", "Stance",
     "All incoming damage is reduced by 10%"),
    ("Striker Stance", "Striker Stance", "Stance",
     "Outgoing weapon skill abilities deal 3x damage"),
    ("Berserker Stance", "Berserker Stance", "Stance",
     "attack speed and combat skill recharge rate is doubled"),
    # Rewritten by the 22 September 2026 patch to parallel Offense Stance.
    # The old text -- no minimum distance, double and triple attack -- moved
    # to the Point Blank Fire AA, so the old anchor now matches nothing.
    ("Ranged Stance", "Ranged Stance", "Stance",
     "Outgoing ranged damage is increased by 100%"),
    ("Channeler Stance", "Channeler Stance", "Stance",
     "All incoming damage is reduced by 40%"),

    # --- invocations: nine, from CMD_*_Invocation ---
    ("Recover", "Recovery Invocation", "Invocation",
     "You regenerate mana twice as fast"),
    ("Empower", "Empowering Invocation", "Invocation",
     "per additional non-hybrid casting class to Damage effects"),
    ("Inversion", "Inversion Invocation", "Invocation",
     "Shifts two-thirds of spell cast time"),
    ("SpellBlade", "SpellBlade Invocation", "Invocation",
     "Treats the first spell-gem slot as a proc"),
    ("Over Channel", "OverChannel Invocation", "Invocation",
     "-150 resist adjust"),
    ("Inviolable", "Inviolable Invocation", "Invocation",
     "Cast spells are uninterruptible"),
    ("Divine", "Divine Invocation", "Invocation",
     "heal the group member with the lowest hp percentage"),
    ("Arcane Mastery", "Arcane Mastery Invocation", "Invocation",
     "per additional intelligence class"),
    ("Unyielding", "Unyielding Invocation", "Invocation",
     "loss of control from fear, mez, and charm"),

    # --- abilities ---
    #
    # No category on any of these, deliberately. The Actions window files
    # abilities under tabs, and the tab is frequently the ability's own name —
    # the rows already held sit under `Bash`, `Kick` and `Cleave`, not under
    # anything as tidy as "Combat". So there is no rule to apply, and a
    # plausible-looking guess ("Backstab is a Combat ability") would be a
    # fabrication wearing the same clothes as an observation. Category comes
    # from the window or it does not come at all.
    ("Cleave", "", "", "This ability cleaves your current target"),
    ("Backstab", "", "", "stabs your current target in the back"),
    ("Bind Wound", "", "", "puts you on one knee to heal your target"),
    ("Bash", "", "", "uses a shield to bash your current target"),
    ("Disarm", "", "", "attempts to disarm your target"),
    ("Disarm Trap", "", "", "attempts to disarm a nearby trap"),
    ("Dragon Punch", "", "", "dragon punches your current target"),
    ("Smite", "", "", "smites your current target"),
    ("Reave", "", "", "reaves your current target"),
    ("Eagle Strike", "", "", "eagle strikes your current target"),
    ("Feign Death", "", "", "causes you to fake your death"),
    ("Flying Kick", "", "", "flying kicks your current target"),
    ("Forage", "", "", "causes you to forage nearby to find items"),
    ("Hide", "", "", "attempt to look for cover nearby"),
    ("Kick", "", "", "This ability kicks your current target"),
    ("Mend", "", "", "attempts to focus your will to heal your wounds"),
    ("Pick Lock", "", "", "attempts to picklock a nearby locked device"),
    ("Round Kick", "", "", "round kicks your current target"),
    ("Sense Heading", "", "", "reports which direction you are facing"),
    ("Sneak", "", "", "causes you to attempt to sneak"),
    ("Steal", "", "", "attempt to steal from your current target"),
    ("Throwing", "", "", "throw an item in your ranged or ammo slot"),
    ("Tiger Claw", "", "", "tiger claws your current target"),
    ("Track", "", "", "causes you to track nearby enemies"),
    ("Fishing", "", "", "when used near water allows you to fish"),
    ("Apply Poison", "", "", "allows a Rogue to make a poison"),
    ("Sense Trap", "", "", "attempts to discover a nearby trap"),
    ("Begging", "", "", "ask your current target for money"),
    ("Intimidation", "", "", "attempts to intimidate your current target"),
    ("Frenzy", "", "", "frenzies your current target"),
    ("Remove Trap", "", "", "attempts to remove a nearby trap"),

    # --- the interface rows, including six that no capture ever got a
    # tooltip for. `Melee` and `Camp` are here as further controls: both are
    # already held, so both must reproduce.
    ("Melee", "Attack", "", "toggles your melee auto attacks"),
    ("Range", "", "", "activates your range attack"),
    ("Invite", "", "", "invite others to your group or accept"),
    ("Disband", "", "", "will disband you from a group"),
    ("Camp", "", "", "will start the camp (exit) sequence"),
    ("Sit", "", "", "toggling between sit and stand"),
    ("Walk", "", "", "toggling between walk and run"),
    ("Find", "", "", "toggling into and out of find mode"),
    ("Yell", "", "", "makes you yell taking you out of an encounter lock"),
    ("Who", "", "", "triggers a zone /who query"),
]

# The ten that were captured by hand first, and so are the control. If any of
# these stops matching what is stored, the premise of this tool is wrong.
KNOWN = {
    "Balanced Stance", "Channeler Stance", "Defense Stance", "Offense Stance",
    "Recover", "Empower", "Inversion", "Over Channel", "Divine",
    "Arcane Mastery",
    # Also already held, and so also checked when a --verify file is given.
    "Melee", "Camp", "Bash", "Kick", "Cleave", "Disarm", "Bind Wound",
    "Forage", "Fishing", "Begging", "Sense Heading",
}

# Disagreements between the stored text and the binary that have been looked
# at and understood. Everything else is fatal.
#
# This exists so the control can stay strict. Loosening the comparison to
# tolerate small differences would defeat the check — small differences are
# exactly what it is for — and dropping the check entirely on the first
# failure would throw away the only evidence that these strings are the
# tooltip text. A named exception with a reason keeps both.
RECONCILED = {
    "Cleave":
        "Stored (transcribed from a screenshot): 'then attacks up to 3'. "
        "Binary: 'then attacks to up to 3'. The client's own phrasing is "
        "ungrammatical and a reader silently fixed it while transcribing. "
        "Round Kick carries the same 'attacks to up to' construction, so it "
        "is the client's habit and not a one-off typo in one string. The "
        "binary wins: the job here is to reproduce what the client says, not "
        "what it evidently meant.",
}


def runs(path):
    """Every printable run in the file, in order, deduplicated."""
    data = path.read_bytes()
    seen, out = set(), []
    for m in PRINTABLE.finditer(data):
        s = m.group().decode("ascii")
        if s not in seen:
            seen.add(s)
            out.append(s)
    return out


def paragraphs(text):
    """The tooltip's own paragraph breaks, with the macro line taken off.

    The macro command travels in its own field rather than as a trailing
    paragraph, because that is how the screenshot importer already carries it
    and two shapes for one fact would be a thing to reconcile later.
    """
    text = MACRO.sub("", text)
    return [p.strip() for p in PARA.split(text) if p.strip()]


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("game_dir", help="the EverQuest Legends installation")
    ap.add_argument("--exe", default="eqgame.exe")
    ap.add_argument("--verify", help="JSON of what is already stored, to check "
                                     "the known descriptions against")
    ap.add_argument("--bundle", help="also write an ingest-ready bundle here, "
                                     "asserted by the reserved 'client' "
                                     "contributor")
    ap.add_argument("--game", default="everquest-legends",
                    help="which game this installation is; never inferred")
    ap.add_argument("-o", "--out", default="abilities-from-client.json")
    args = ap.parse_args()

    exe = pathlib.Path(args.game_dir) / args.exe
    if not exe.is_file():
        raise SystemExit(f"extract-ability-text: no {exe}")

    strings = runs(exe)
    say(f"{len(strings)} printable runs in {exe.name}")

    rows, claimed, bad = [], set(), []
    for name, title, category, anchor in ENTRIES:
        hits = [s for s in strings if anchor in s]
        if len(hits) != 1:
            bad.append((name, anchor, len(hits)))
            continue
        text = hits[0]
        claimed.add(text)
        macro = MACRO.search(text)
        rows.append({
            "name": name,
            "tooltip_title": title,
            "category": category,
            "description": paragraphs(text),
            "macro": macro.group("cmd") if macro else "",
            # True where an in-game capture has already shown the Actions
            # window's own wording for this row. False means the name here is
            # the tooltip heading standing in for a row name nobody has read
            # yet, and it must not be treated as the client's word.
            "name_confirmed": name in KNOWN,
            "source": "client binary",
        })

    if bad:
        for name, anchor, n in bad:
            say(f"  ANCHOR {'missed' if n == 0 else 'ambiguous'}: {name!r} "
                f"matched {n} strings on {anchor!r}")
        raise SystemExit(
            "extract-ability-text: the anchors no longer pick out exactly one "
            "string each. The client has changed, or the block has moved. "
            "Nothing written — fix the table rather than importing a guess."
        )

    # Anything the table did not claim from inside the block it claimed from.
    #
    # Bounded by the first and last claimed string rather than by what the
    # text looks like. A pattern loose enough to recognise a description it
    # has never seen — the point of looking — is also loose enough to match
    # several hundred unrelated game messages, and a report nobody reads is
    # the same as no report. The block is contiguous, so its own extent is
    # the honest boundary.
    #
    # Not an error. The invocation run holds at least one description with no
    # invocation to belong to, and there is no sense pretending to know what
    # it is. It is reported so it stays visible rather than quietly dropping.
    where = [i for i, s in enumerate(strings) if s in claimed]
    lo, hi = min(where), max(where)
    orphans = [s for s in strings[lo:hi + 1] if s not in claimed]

    if args.verify:
        held = json.loads(pathlib.Path(args.verify).read_text())
        by_name = {a["name"]: a for a in held.get("abilities", held)}
        checked = disagreed = 0
        for r in rows:
            have = by_name.get(r["name"])
            if not have or not have.get("description"):
                continue
            checked += 1
            mine = " ".join(r["description"]).split()
            theirs = " ".join(
                have["description"] if isinstance(have["description"], list)
                else [have["description"]]).split()
            if mine != theirs:
                if r["name"] in RECONCILED:
                    say(f"  known difference: {r['name']} — "
                        f"{RECONCILED[r['name']]}")
                    continue
                disagreed += 1
                say(f"  DISAGREES: {r['name']}")
                say(f"    stored: {' '.join(theirs)[:100]}")
                say(f"    client: {' '.join(mine)[:100]}")
        if disagreed:
            raise SystemExit(
                f"extract-ability-text: {disagreed} of {checked} already-held "
                "descriptions do not match the binary. These are the control; "
                "if they disagree then these strings are not the tooltip text "
                "after all. Nothing written."
            )
        say(f"  control: {checked} held description(s) reproduced exactly")

    doc = {
        "note": (
            "Ability, stance and invocation text read from the client's own "
            "executable, where the Actions window gets it. Reuse times and "
            "class lists are not here: they are computed from binary tables "
            "rather than stored as strings, and still need a tooltip. A row "
            "with name_confirmed false carries the tooltip heading in place "
            "of an Actions-window row name nobody has read yet."
        ),
        "source": exe.name,
        "abilities": rows,
    }
    if args.out == "-":
        json.dump(doc, sys.stdout, indent=1, ensure_ascii=False)
        sys.stdout.write("\n")
    else:
        pathlib.Path(args.out).write_text(
            json.dumps(doc, indent=1, ensure_ascii=False) + "\n"
        )

    if args.bundle:
        pathlib.Path(args.bundle).write_text(json.dumps({
            "bundle_version": BUNDLE_VERSION,
            "generated_at": int(time.time()),
            "generator": f"tools/extract-ability-text.py ({exe.name})",
            "contributor": CONTRIBUTOR,
            "game": args.game,
            "note": doc["note"],
            # Only the fields the bundle knows. `name_confirmed` and `source`
            # are for a reader of the JSON, and ingest has nowhere to put
            # them — serde drops unknown keys silently, which would make them
            # look carried when they are not.
            "abilities": [
                {k: r[k] for k in
                 ("name", "tooltip_title", "category", "description", "macro")}
                for r in rows
            ],
        }, indent=1, ensure_ascii=False) + "\n")
        say(f"bundle -> {args.bundle} (contributor {CONTRIBUTOR!r})")

    named = sum(1 for r in rows if r["name_confirmed"])
    say(f"{len(rows)} description(s) -> {args.out}")
    say(f"  {named} with a name the Actions window confirmed, "
        f"{len(rows) - named} carrying the tooltip heading instead")
    for s in orphans:
        say(f"  unclaimed: {s[:88]}")
    return 0


def say(msg):
    print(f"extract-ability-text: {msg}", file=sys.stderr)


if __name__ == "__main__":
    sys.exit(main())
