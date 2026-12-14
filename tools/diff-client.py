#!/usr/bin/env python3
"""Say what a patch changed, by comparing two client snapshots.

`tools/snapshot-client.py` keeps a dated copy of the client's data files.
This reads two of them and reports the difference at two resolutions.

# The manifest: what moved at all

Every file the client ships is fingerprinted in a snapshot, so this can say
which of the 3,808 changed even for the ones whose bytes nobody kept. That is
the map: a patch that touches `freeportwest.eqg` and nothing else is a zone
art change, and one that touches `spells_us.txt` wants reading properly.

Not everything under the game directory came from the patch, though. The
client writes its own settings, UI layout and logs there, the patcher leaves
bookkeeping behind, and a player's `/output` dumps land in the same place. On
18 Aug those accounted for twelve of the twenty-two files that "changed",
which buries the ten that actually shipped. They are listed separately rather
than dropped — a local file is still a fact about the directory, just not one
about the patch.

# The spells: what changed inside

A diff of `spells_us.txt` as text is 74,000 rows of 173 caret-separated
numbers and is not something a person reads. So both snapshots are run
through `tools/import-spells.py` — the same parser the site uses — and
compared spell by spell, field by field:

    Spirit of Wolf (278)
        mana        40 -> 30
        recast_ms   0 -> 1500

That has a property worth stating: it reports what *eqldb understands* to have
changed, not what the file did. A patch that alters a field the parser does
not read shows as "no spell changed" while the manifest still shows the file
moved — and those two lines together are the useful signal, because they mean
the game changed something in a way the site is blind to.

Descriptions and messages come from the other two files and are compared
alongside, since a spell whose text changed and whose numbers did not is
usually a wording fix and worth telling apart from a balance change.

# The strings: what the client calls things

`eqstr_us.txt` is the client's own wording for everything it prints, and the
project reads it for the name of every skill. It is compared line by line and
reported the same way, so a patch that renames a skill says so instead of
showing up as one more fingerprint that moved.

Older snapshots only fingerprinted it, so a comparison that reaches back past
25 Aug 2026 says the file moved and declines to say what in it did.

Usage:
    tools/diff-client.py OLD_LABEL NEW_LABEL
    tools/diff-client.py snapshots/everquest-legends/a snapshots/.../b
    tools/diff-client.py A B --spells-only --limit 40
"""

import argparse
import fnmatch
import hashlib
import json
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
NEEDED = ["spells_us.txt", "spells_us_str.txt", "dbstr_us.txt"]
STRINGS = "eqstr_us.txt"
# Written where the game lives but not shipped with it: the client's own
# settings and logs, the patcher's bookkeeping, and the player's dumps. Each
# is named or shaped precisely, because the cost of guessing too widely is
# hiding a file the patch really did change.
LOCAL = [
    ".DownloadInfo.txt", ".DownloadStats.txt",   # patcher
    "Uninstaller.dg0", "Uninstaller.soe",        # patcher
    "debug.log", "UIErrors.txt", "texture.txt",  # client logs
    "eqclient.ini", "eqlsUIConfig.ini",          # client settings
    "sc_characters.ini",                         # the launcher's character list
    "UI_*.ini", "*_LO[0-9]*.ini",                # per-character UI layout
    "*-Inventory.txt", "*-Achievements.txt",     # /output dumps
    "*-Spellbook.txt", "*-RaidRoster.txt",       # /output dumps
    # Once the snapshot covers subdirectories, the same distinction has to be
    # drawn one level down. `snapshot-client.py` skips the wholly-local trees
    # outright (Screenshots, Logs, userdata, GPUCache, .git); these are the
    # local files that sit *among* shipped ones and so are fingerprinted.
    "*/UI_*.ini", "*/*_LO[0-9]*.ini",            # per-character UI layout
    "*/debug.log", "*/UIErrors.txt",             # client logs, one per skin
    # Map sets. The client ships its maps flat in `maps/`; a subfolder is a
    # set the player installed (Brewall's) or the in-game editor saves, and
    # the editor rewrites every file in it on save -- 198 "changed" maps on
    # 1 Dec 2026 that no patch touched.
    "maps/*/*",
]


def is_local(path):
    return any(fnmatch.fnmatch(path, pat) for pat in LOCAL)
# `id text`, one a line, after a two-line header.
EQSTR = re.compile(r"^(?P<id>\d+)\s+(?P<text>.+?)\s*$")
# Fields compared per spell. Everything the parser emits except the ones that
# are not facts about the spell: `game` is which game it came from and
# `expansion_order` is derived from `expansion`.
SKIP_FIELDS = {"game", "expansion_order"}


def resolve(arg, base):
    p = pathlib.Path(arg)
    if (p / "manifest.json").is_file():
        return p
    for cand in sorted(pathlib.Path(base).glob(f"*/{arg}")):
        if (cand / "manifest.json").is_file():
            return cand
    sys.exit(f"no snapshot at {arg} (looked in {base}/*/{arg})")


def manifest(snap):
    return json.loads((snap / "manifest.json").read_text(encoding="utf-8"))


def unpack(snap, into):
    """Restore a snapshot's kept files into a directory shaped like a game dir.

    Only the files the manifest says it kept, each checked against the digest
    the manifest recorded (EQLDB-316). This walked the directory instead, so
    a label snapshotted twice handed back a file the second run had recorded
    as gone -- an old spell file parsed as though the patch still shipped it.
    """
    got = []
    for row in manifest(snap)["files"]:
        if not row.get("kept"):
            continue
        rel = row["path"]
        dst = into / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        packed, plain = snap / (rel + ".zst"), snap / rel
        if packed.is_file():
            try:
                subprocess.run(["zstd", "-d", "-q", "-f", "-o", str(dst), str(packed)],
                               check=True)
            except (FileNotFoundError, subprocess.CalledProcessError) as e:
                sys.exit(f"could not decompress {packed}: {e}")
        elif plain.is_file():
            # A snapshot taken without zstd stores plain files.
            shutil.copy2(plain, dst)
        else:
            sys.exit(f"{snap.name}: the manifest kept {rel} and the snapshot does not hold it")
        h = hashlib.sha256()
        with open(dst, "rb") as f:
            for chunk in iter(lambda: f.read(1 << 20), b""):
                h.update(chunk)
        if h.hexdigest() != row["sha256"]:
            sys.exit(f"{snap.name}: {rel} does not match the digest its manifest recorded")
        got.append(rel)
    return got


_RESTORED = {}


def restore(snap, work):
    """Unpack a snapshot's kept files, once however many readers ask."""
    key = str(snap)
    if key not in _RESTORED:
        into = work / snap.name
        into.mkdir(parents=True, exist_ok=True)
        _RESTORED[key] = (into, unpack(snap, into))
    return _RESTORED[key]


# `id^type^text^flag^`. The database strings: a spell's description, an item's
# lore, the text of a promotion. Keyed on the pair, because one id carries
# several kinds of text -- 5051 alone holds a title at type 30 and its body at
# 31.
DBSTR = "dbstr_us.txt"


# The client's achievement tables. `AchievementsClient.txt` is
# `id^name^description^?^points^?^?^` and the components file is
# `achievement^index^type^value^text^`.
OPTIONAL_MARK = "(Optional)"
ACH_FILE = "Resources/Achievements/AchievementsClient.txt"
ACH_COMPONENTS = "Resources/Achievements/AchievementComponentsClient.txt"


def achievements_of(snap, work):
    """A snapshot's achievements as {id: (name, points, [requirement text])}.

    The requirements come along because that is where most of the movement
    is: the 1 Sep 2026 patch withdrew four achievements and rewrote 53
    requirements, and a diff that counted only the four would have called it
    a small patch.
    """
    into, have = restore(snap, work)
    if ACH_FILE not in have:
        return None, f"snapshot {snap.name} does not keep the achievement table"
    steps = {}
    if ACH_COMPONENTS in have:
        with open(into / ACH_COMPONENTS, encoding="utf-8", errors="replace") as fh:
            for line in fh:
                f = line.rstrip("\n").rstrip("\r").split("^")
                if len(f) < 5 or not f[0].isdigit():
                    continue
                steps.setdefault(int(f[0]), []).append(f[4])
    out = {}
    with open(into / ACH_FILE, encoding="utf-8", errors="replace") as fh:
        for line in fh:
            f = line.rstrip("\n").rstrip("\r").split("^")
            if len(f) < 5 or not f[0].isdigit():
                continue
            aid = int(f[0])
            points = int(f[4]) if f[4].isdigit() else 0
            out[aid] = (f[1], points, steps.get(aid, []))
    return out, None


def dbstrings_of(snap, work):
    """A snapshot's database strings as {(id, type): text}.

    Read as well as `eqstr_us.txt`, not instead of it: they are two different
    files and a patch can move either. The 1 Sep 2026 patch moved only this
    one -- rewriting the Labor Day promotion from double experience to "25%
    Bonus Experience and a FREE Petamorph Wand" -- and the diff reported ten
    added strings from the other file and not one word of it.
    """
    into, have = restore(snap, work)
    if DBSTR not in have:
        return None, f"snapshot {snap.name} does not keep {DBSTR}"
    out = {}
    with open(into / DBSTR, encoding="utf-8", errors="replace") as fh:
        for line in fh:
            parts = line.rstrip("\n").rstrip("\r").split("^")
            if len(parts) < 3 or not parts[0].isdigit() or not parts[1].isdigit():
                continue
            out[(int(parts[0]), int(parts[1]))] = parts[2]
    return out, None


def strings_of(snap, work):
    """A snapshot's string table as {id: text}.

    Nothing here interprets the text. A string is what it says, and that is
    what a reader wants compared.
    """
    into, have = restore(snap, work)
    if STRINGS not in have:
        return None, f"snapshot {snap.name} does not keep {STRINGS}"
    out = {}
    with open(into / STRINGS, encoding="utf-8", errors="replace") as fh:
        for line in fh:
            m = EQSTR.match(line)
            if not m:
                continue
            i = int(m.group("id"))
            # The second line is `0 <how many strings follow>`, which is not
            # one of them. Left out so that adding a string does not also
            # report id 0 changing from one count to the next.
            if i == 0:
                continue
            out[i] = m.group("text")
    return out, None


# The binaries a patch is often only about. Their bytes are kept from the
# 2 September evening patch onward; before that only their hashes were, so a
# diff reaching back past it says which snapshot cannot answer rather than
# reporting nothing changed.
BINARIES = ["eqgame.exe", "eqmain.dll", "EQGraphics.dll", "OptionsEditor.exe"]

# ...but the list above is what a snapshot is *expected* to keep, not what it
# does keep, and reading it as the latter threw away bytes that were on disk.
# `snapshot-client.py --all-binaries` keeps every top-level .exe and .dll --- 26
# rather than 4 --- and hammackj asked for it on 9 September precisely because
# the patch was expected to move the launcher and the Coherent UI layer, none
# of which is in the four. With this list hardcoded here, `LaunchPad.exe`,
# `cohtml`, `RenoirCore` and `MediaDecoders` would have been kept whole in both
# snapshots, shown as "changed" in the manifest, and had their strings read by
# nothing.
#
# So the diff asks each snapshot what it actually restored instead. The
# constant survives only to name what an old snapshot ought to have.
BINARY_SUFFIXES = (".exe", ".dll")


def is_binary(rel):
    return rel.lower().endswith(BINARY_SUFFIXES)

# Six is where a run of printable bytes stops being an accident. Below it the
# output is mostly fragments of pointers and the count swamps the signal.
LEAST = 6
_ASCII = re.compile(rb"[\x20-\x7e]{%d,}" % LEAST)
_WIDE = re.compile(rb"(?:[\x20-\x7e]\x00){%d,}" % LEAST)


def binary_strings(path):
    """Every printable run in a binary, both encodings, as a set.

    A PE carries narrow and wide literals and the readable ones -- the names
    of its own data tables, its commands, its windows -- are as often wide as
    not. `strings(1)` reads only one encoding at a time and is not installed
    everywhere; this is the same job in fifteen lines and gives two machines
    the same answer.

    What it cannot do is tell you what the *code* changed, and nothing here
    pretends to. A patch that alters a function and no literal shows as a
    file that moved with no strings to report, which is the same honest shape
    the spells section already has.
    """
    raw = pathlib.Path(path).read_bytes()
    out = {m.group().decode("ascii") for m in _ASCII.finditer(raw)}
    out |= {m.group().decode("utf-16-le") for m in _WIDE.finditer(raw)}
    return out


def binaries_of(snap, work):
    """{name: set(strings)} for every binary this snapshot kept whole.

    Driven by what `restore` unpacked rather than by a list here, so a
    snapshot taken with `--all-binaries` gets all 26 read and one taken
    without gets the 4 --- and neither needs this file edited to say so.
    """
    d, got = restore(snap, work)
    out = {}
    for rel in got:
        if not is_binary(rel):
            continue
        p = d / rel
        if p.exists():
            out[rel] = binary_strings(p)
    return out


def spells_of(snap, work, game):
    """Parse a snapshot's spell files with the site's own importer."""
    into, have = restore(snap, work)
    missing = [n for n in NEEDED if n not in have]
    if missing:
        return None, f"snapshot {snap.name} does not keep {', '.join(missing)}"
    out = work / f"{snap.name}.spells.json"
    r = subprocess.run(
        [sys.executable, str(HERE / "import-spells.py"), str(into),
         "--game", game, "-o", str(out)],
        capture_output=True, text=True)
    if r.returncode:
        return None, f"import-spells failed for {snap.name}: {r.stderr.strip()[:400]}"
    doc = json.loads(out.read_text(encoding="utf-8"))
    return {s["id"]: s for s in doc.get("spells", [])}, None


def files_report(old, new):
    a = {f["path"]: f for f in old["files"]}
    b = {f["path"]: f for f in new["files"]}
    added = sorted(set(b) - set(a))
    gone = sorted(set(a) - set(b))
    changed = sorted(p for p in set(a) & set(b) if a[p]["sha256"] != b[p]["sha256"])
    local = sorted(p for p in added + gone + changed if is_local(p))
    shipped = lambda rows: [p for p in rows if not is_local(p)]
    return shipped(added), shipped(gone), shipped(changed), local, a, b


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("old")
    ap.add_argument("new")
    ap.add_argument("--base", default="snapshots")
    ap.add_argument("--game", default="everquest-legends")
    ap.add_argument("--limit", type=int, default=60,
                    help="most changed spells to print in full (0 = all)")
    ap.add_argument("--spells-only", action="store_true")
    ap.add_argument("--files-only", action="store_true")
    ap.add_argument("--json", default="",
                    help="also write the whole diff here; - for stdout")
    args = ap.parse_args()

    # With `--json -` the machine-readable half is the payload of a pipe, so
    # the readable half has to get out of stdout's way. Swapping the stream
    # once here beats threading one through every print below.
    payload = sys.stdout
    if args.json == "-":
        sys.stdout = sys.stderr

    a_dir = resolve(args.old, args.base)
    b_dir = resolve(args.new, args.base)
    old, new = manifest(a_dir), manifest(b_dir)
    print(f"{old['label']} ({old['taken_at']})  ->  {new['label']} ({new['taken_at']})")

    added, gone, changed, local, amap, bmap = files_report(old, new)
    # The locally-written files are counted and not carried.
    #
    # hammackj, 26 Aug 2026: ignore them. They were listed at first on the
    # grounds that a file which moved is a fact, and that was true and not
    # useful -- `eqclient.ini` moving says somebody changed a video setting,
    # and the record exists to say what the *patch* did. Every row of it was
    # noise a reader had to step past.
    #
    # Still counted, and the count still printed here, so a run says how many
    # it set aside. Dropping them without saying so is how a filter becomes a
    # thing nobody remembers is running.
    report = {"old": old["label"], "new": new["label"],
              "files": {"added": added, "removed": gone, "changed": changed}}

    if not args.spells_only:
        print(f"\nFiles: {len(changed)} changed, {len(added)} added, "
              f"{len(gone)} removed, of {len(bmap)} shipped")
        for label, rows in (("changed", changed), ("added", added), ("removed", gone)):
            for p in rows[:40]:
                kept = (bmap.get(p) or amap.get(p) or {}).get("kept")
                mark = "" if kept else "   (bytes not kept)"
                print(f"  {label:8} {p}{mark}")
            if len(rows) > 40:
                print(f"  {label:8} ... and {len(rows) - 40} more")
        if local:
            print(f"  and {len(local)} written locally, not shipped, and not "
                  f"recorded: {short(', '.join(local), 200)}")

    if not args.files_only:
        # `NEEDED` is what the importer must be *handed*, which includes
        # `dbstr_us.txt` because that is where a spell's text lives. It is not
        # what makes a spell change. On 9 September only `dbstr_us.txt` moved
        # --- 44 database strings, all of them AA toggle wording, reported in
        # their own section below --- and this pointed at "the raw rows" of a
        # spell file that had not been touched. The warning is about the spell
        # tables, so it watches the spell tables.
        SPELL_TABLES = ("spells_us.txt", "spells_us_str.txt")
        spell_files_moved = [p for p in changed if p in SPELL_TABLES]
        with tempfile.TemporaryDirectory() as tmp:
            work = pathlib.Path(tmp)
            sa, err_a = spells_of(a_dir, work, args.game)
            sb, err_b = spells_of(b_dir, work, args.game)
            if err_a or err_b:
                print(f"\nSpells: not compared — {err_a or err_b}")
                report.setdefault("not_compared", {})["spells"] = err_a or err_b
            else:
                new_ids = sorted(set(sb) - set(sa))
                gone_ids = sorted(set(sa) - set(sb))
                diffs = []
                for i in sorted(set(sa) & set(sb)):
                    x, y = sa[i], sb[i]
                    fields = {}
                    # In the record's own field order, not a set's: a set
                    # iterates by string hash, which is seeded per process,
                    # so a re-run reordered the fields of a spell and a
                    # re-import rewrote the patch for nothing.
                    for k in list(y) + [k for k in x if k not in y]:
                        if k in SKIP_FIELDS:
                            continue
                        if x.get(k) != y.get(k):
                            fields[k] = [x.get(k), y.get(k)]
                    if fields:
                        diffs.append({"id": i, "name": y.get("name") or x.get("name"),
                                      "fields": fields})
                report["spells"] = {
                    "added": [{"id": i, "name": sb[i].get("name")} for i in new_ids],
                    "removed": [{"id": i, "name": sa[i].get("name")} for i in gone_ids],
                    "changed": diffs,
                }
                print(f"\nSpells: {len(diffs)} changed, {len(new_ids)} added, "
                      f"{len(gone_ids)} removed, of {len(sb)} in the file")
                if spell_files_moved and not diffs and not new_ids and not gone_ids:
                    print("  %s changed and nothing the parser reads did. "
                          "Something moved in a field eqldb does not know "
                          "about — worth a look at the raw rows."
                          % " and ".join(spell_files_moved))
                for i in new_ids[:args.limit or None]:
                    print(f"  + {sb[i].get('name')} ({i})")
                for i in gone_ids[:args.limit or None]:
                    print(f"  - {sa[i].get('name')} ({i})")
                shown = diffs if not args.limit else diffs[:args.limit]
                for d in shown:
                    print(f"  ~ {d['name']} ({d['id']})")
                    for k, (was, now) in sorted(d["fields"].items()):
                        print(f"      {k:18} {short(was)} -> {short(now)}")
                if args.limit and len(diffs) > args.limit:
                    print(f"  ... and {len(diffs) - args.limit} more changed spells")

            if not args.spells_only:
                sta, err_a = strings_of(a_dir, work)
                stb, err_b = strings_of(b_dir, work)
                if err_a or err_b:
                    print(f"\nStrings: not compared — {err_a or err_b}")
                    report.setdefault("not_compared", {})["strings"] = err_a or err_b
                else:
                    new_ids = sorted(set(stb) - set(sta))
                    gone_ids = sorted(set(sta) - set(stb))
                    moved = [{"id": i, "was": sta[i], "now": stb[i]}
                             for i in sorted(set(sta) & set(stb))
                             if sta[i] != stb[i]]
                    report["strings"] = {
                        "added": [{"id": i, "text": stb[i]} for i in new_ids],
                        "removed": [{"id": i, "text": sta[i]} for i in gone_ids],
                        "changed": moved,
                    }
                    print(f"\nStrings: {len(moved)} changed, {len(new_ids)} added, "
                          f"{len(gone_ids)} removed, of {len(stb)} in the file")
                    if STRINGS in changed and not (moved or new_ids or gone_ids):
                        print("  The string table changed and no string in it "
                              "did — ordering, whitespace, or the count line.")
                    for i in new_ids[:args.limit or None]:
                        print(f"  + {i}  {short(stb[i])}")
                    for i in gone_ids[:args.limit or None]:
                        print(f"  - {i}  {short(sta[i])}")
                    for d in (moved[:args.limit] if args.limit else moved):
                        print(f"  ~ {d['id']}  {short(d['was'])}")
                        print(f"        -> {short(d['now'])}")
                    if args.limit and len(moved) > args.limit:
                        print(f"  ... and {len(moved) - args.limit} more "
                              f"changed strings")

                da, err_a = dbstrings_of(a_dir, work)
                db, err_b = dbstrings_of(b_dir, work)
                if err_a or err_b:
                    print(f"\nDatabase strings: not compared — {err_a or err_b}")
                    report.setdefault("not_compared", {})["dbstrings"] = err_a or err_b
                else:
                    new_k = sorted(set(db) - set(da))
                    gone_k = sorted(set(da) - set(db))
                    moved_k = [{"id": i, "type": t, "was": da[(i, t)], "now": db[(i, t)]}
                               for (i, t) in sorted(set(da) & set(db))
                               if da[(i, t)] != db[(i, t)]]
                    report["dbstrings"] = {
                        "added": [{"id": i, "type": t, "text": db[(i, t)]}
                                  for (i, t) in new_k],
                        "removed": [{"id": i, "type": t, "text": da[(i, t)]}
                                    for (i, t) in gone_k],
                        "changed": moved_k,
                    }
                    print(f"\nDatabase strings: {len(moved_k)} changed, "
                          f"{len(new_k)} added, {len(gone_k)} removed, "
                          f"of {len(db)} in the file")
                    for (i, t) in new_k[:args.limit or None]:
                        print(f"  + {i}.{t}  {short(db[(i, t)])}")
                    for (i, t) in gone_k[:args.limit or None]:
                        print(f"  - {i}.{t}  {short(da[(i, t)])}")
                    for d in (moved_k[:args.limit] if args.limit else moved_k):
                        print(f"  ~ {d['id']}.{d['type']}  {short(d['was'])}")
                        print(f"        -> {short(d['now'])}")

                aa, err_a = achievements_of(a_dir, work)
                ab, err_b = achievements_of(b_dir, work)
                if err_a or err_b:
                    print(f"\nAchievements: not compared — {err_a or err_b}")
                    report.setdefault("not_compared", {})["achievements"] = err_a or err_b
                else:
                    new_a = sorted(set(ab) - set(aa))
                    gone_a = sorted(set(aa) - set(ab))
                    moved_a = []
                    for i in sorted(set(aa) & set(ab)):
                        was, now = aa[i], ab[i]
                        if was == now:
                            continue
                        fields = []
                        if was[0] != now[0]:
                            fields.append({"field": "name",
                                           "was": was[0], "now": now[0]})
                        if was[1] != now[1]:
                            fields.append({"field": "points",
                                           "was": str(was[1]), "now": str(now[1])})
                        # The requirements as a set, because their order in
                        # the file is not a fact about the achievement.
                        #
                        # Compared with the "(Optional) " marker stripped, so
                        # a requirement that only gained it reads as what it
                        # is rather than as a removal and an unrelated
                        # addition. 53 of them moved that way in one patch,
                        # and pairing them by text is the difference between
                        # a diff and 106 lines of noise.
                        def bare(t):
                            return t[len(OPTIONAL_MARK):].lstrip() \
                                if t.startswith(OPTIONAL_MARK) else t
                        was_by = {bare(t): t for t in was[2]}
                        now_by = {bare(t): t for t in now[2]}
                        for t in sorted(set(was_by) - set(now_by)):
                            fields.append({"field": "requirement removed",
                                           "was": was_by[t], "now": ""})
                        for t in sorted(set(now_by) - set(was_by)):
                            fields.append({"field": "requirement added",
                                           "was": "", "now": now_by[t]})
                        for t in sorted(set(was_by) & set(now_by)):
                            if was_by[t] == now_by[t]:
                                continue
                            became = now_by[t].startswith(OPTIONAL_MARK)
                            fields.append({
                                "field": "became optional" if became
                                         else "now required",
                                "was": t, "now": t,
                            })
                        if fields:
                            moved_a.append({"id": i, "name": now[0],
                                            "fields": fields})
                    report["achievements"] = {
                        "added": [{"id": i, "name": ab[i][0], "points": ab[i][1]}
                                  for i in new_a],
                        "removed": [{"id": i, "name": aa[i][0], "points": aa[i][1]}
                                    for i in gone_a],
                        "changed": moved_a,
                    }
                    print(f"\nAchievements: {len(moved_a)} changed, "
                          f"{len(new_a)} added, {len(gone_a)} removed, "
                          f"of {len(ab)} in the table")
                    for i in new_a[:args.limit or None]:
                        print(f"  + {i}  {ab[i][0]}")
                    for i in gone_a[:args.limit or None]:
                        print(f"  - {i}  {aa[i][0]}")
                    for d in (moved_a[:args.limit] if args.limit else moved_a):
                        print(f"  ~ {d['name']}")
                        for f in d["fields"]:
                            print(f"        {f['field']}: "
                                  f"{short(f['was'])} -> {short(f['now'])}")

                ba = binaries_of(a_dir, work)
                bb = binaries_of(b_dir, work)
                # Every binary that moved and that either snapshot kept, so
                # a file one side kept and the other did not still gets the
                # "nothing to compare" line rather than silence.
                moved_bins = sorted(n for n in changed
                                    if is_binary(n) and (n in ba or n in bb))
                skipped_bins = sorted(n for n in changed
                                      if is_binary(n) and n not in ba
                                      and n not in bb)
                if moved_bins:
                    print("\nBinaries:")
                    report["binaries"] = {}
                    for name in moved_bins:
                        if name not in ba or name not in bb:
                            which = a_dir.name if name not in ba else b_dir.name
                            print(f"  {name}: moved, and {which} kept only its "
                                  f"hash — nothing to compare")
                            report["binaries"][name] = {"compared": False}
                            continue
                        added = sorted(bb[name] - ba[name])
                        gone = sorted(ba[name] - bb[name])
                        report["binaries"][name] = {
                            "compared": True,
                            "added": added,
                            "removed": gone,
                        }
                        print(f"  {name}: {len(added)} string(s) added, "
                              f"{len(gone)} removed, of {len(bb[name])}")
                        if not added and not gone:
                            print("      the file changed and no readable "
                                  "string in it did — code, or data")
                        for t in added[:args.limit or None]:
                            print(f"      + {short(t)}")
                        for t in gone[:args.limit or None]:
                            print(f"      - {short(t)}")
                if skipped_bins:
                    print("\n  %d binary(s) moved that neither snapshot kept "
                          "whole, so only the hash says so:" % len(skipped_bins))
                    for n in skipped_bins:
                        print(f"      {n}")
                        report.setdefault("binaries", {})[n] = {"compared": False}

    # A section asked for and not compared is named in the report, and the
    # run fails (EQLDB-318). It printed "not compared" and exited 0 with the
    # section simply absent, and the importer read an absent spells section
    # as a patch that changed no spells -- replacing a row that had them.
    failed = report.get("not_compared") or {}
    if args.json == "-":
        payload.write(json.dumps(report, indent=1) + "\n")
    elif args.json:
        pathlib.Path(args.json).write_text(json.dumps(report, indent=1) + "\n",
                                           encoding="utf-8")
        print(f"\nwrote {args.json}")
    if failed:
        print(f"\nnot compared: {', '.join(sorted(failed))}", file=sys.stderr)
        return 1
    return 0


def short(v, n=68):
    s = "" if v is None else str(v)
    s = " ".join(s.split())
    return s if len(s) <= n else s[: n - 1] + "…"


if __name__ == "__main__":
    sys.exit(main())
