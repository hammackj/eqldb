#!/usr/bin/env python3
"""Say what a patch did to each file it shipped, for the patch page's Files table.

`tools/diff-client.py` lists the files a patch moved and reads four of them
properly: the spells, the two string tables and the binaries. The page's Files
table only said "changed" beside each one, which tells a reader where a patch
went but not what it did there. This writes one or more short sentences per
file, from the diff and from the two snapshots' copies of the file:

    spells_us.txt          2 spells added, 4 changed
    Resources/ZoneNames.txt  zone 84 renamed Firiona Vie -> Tomar's Terrorfields;
                             zone 888 added: Permafrost Keep
    eqgame.exe             built Nov 10 2026 07:55:19 (was Nov 4 2026 05:03:08)

Every file gets its size before and after. A file whose bytes neither snapshot
kept gets only that, which is all anybody can say about it.

Usage:
    tools/diff-client.py A B --json - | tools/patch-files.py - \\
        --out assets/patch-media/B/files.json
"""
import argparse
import json
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
DATE = re.compile(r"^[A-Z][a-z]{2} +\d{1,2} \d{4}$")
TIME = re.compile(r"^\d\d:\d\d:\d\d$")
# The Authenticode countersignature's UTCTime, YYMMDDhhmmssZ, which every
# signed binary carries whether or not it embeds __DATE__.
SIGNED = re.compile(r"^(\d\d)(\d\d)(\d\d)(\d\d)(\d\d)\d\dZ")


def plural(n, one, many=None):
    return f"{n:,} {one if n == 1 else (many or one + 's')}"


def counts(added, changed, removed, one, many=None):
    """'2 spells added, 4 changed', leaving out the zeroes."""
    parts = [f"{n:,} {w}" for n, w in ((added, "added"), (changed, "changed"),
                                       (removed, "removed")) if n]
    if not parts:
        return None
    first, rest = parts[0].split(" ", 1), parts[1:]
    total = added if added else changed if changed else removed
    noun = one if total == 1 else (many or one + "s")
    return ", ".join([f"{first[0]} {noun} {first[1]}"] + rest)


def names(items, most=4):
    shown = [str(x) for x in items[:most]]
    more = len(items) - len(shown)
    return ", ".join(shown) + (f" and {more} more" if more > 0 else "")


class Snap:
    def __init__(self, root):
        self.root = root
        self.files = {f["path"]: f for f in json.load(open(root / "manifest.json"))["files"]}

    def text(self, rel):
        f = self.files.get(rel)
        p = self.root / (rel + ".zst")
        if not f or not f.get("kept") or not p.is_file():
            return None
        raw = subprocess.run(["zstd", "-dcq", str(p)], capture_output=True, check=True).stdout
        return raw.decode("utf-8", "replace").replace("\r\n", "\n")


def rows(text, key_cols=1):
    """Caret rows keyed on their first `key_cols` fields; comments skipped."""
    out = {}
    for line in text.split("\n"):
        if not line or line.startswith("#"):
            continue
        f = line.split("^")
        out[tuple(f[:key_cols])] = f
    return out


def dbstr_type(text, kind):
    out = {}
    for line in text.split("\n"):
        f = line.split("^")
        if len(f) >= 3 and f[1] == str(kind):
            out[f[0]] = f[2]
    return out


def zone_names(old, new):
    a, b = rows(old), rows(new)
    said = []
    for k in sorted(b.keys() - a.keys(), key=lambda k: int(k[0])):
        said.append(f"zone {k[0]} added: {b[k][1]}")
    for k in sorted(a.keys() & b.keys(), key=lambda k: int(k[0])):
        if a[k][1] != b[k][1]:
            said.append(f"zone {k[0]} renamed {a[k][1]} → {b[k][1]}")
        elif a[k] != b[k]:
            said.append(f"zone {k[0]} ({b[k][1]}) changed")
    for k in sorted(a.keys() - b.keys(), key=lambda k: int(k[0])):
        said.append(f"zone {k[0]} removed: {a[k][1]}")
    return said


def faction_files(rel, old, new, faction):
    """The three Faction tables, in faction names rather than ids."""
    name = lambda fid: f"{faction.get(fid) or 'faction ' + fid} ({fid})"
    if rel.endswith("FactionBaseData.txt"):
        a, b = rows(old), rows(new)
        said = []
        if b.keys() - a.keys():
            ids = sorted((k[0] for k in b.keys() - a.keys()), key=int)
            said.append(f"{plural(len(ids), 'faction')} added: " + names([name(i) for i in ids], 8))
        moved = sorted((k[0] for k in a.keys() & b.keys() if a[k] != b[k]), key=int)
        if moved:
            said.append(f"{plural(len(moved), 'faction')}' limits changed: " + names([name(i) for i in moved]))
        if a.keys() - b.keys():
            ids = sorted((k[0] for k in a.keys() - b.keys()), key=int)
            said.append(f"{plural(len(ids), 'faction')} removed: " + names([name(i) for i in ids]))
        return said
    if rel.endswith("FactionAssociations.txt"):
        a, b = rows(old, 2), rows(new, 2)
        said = []
        for verb, keys in (("added", b.keys() - a.keys()), ("removed", a.keys() - b.keys()),
                           ("changed", {k for k in a.keys() & b.keys() if a[k] != b[k]})):
            if not keys:
                continue
            by = {}
            for k in keys:
                by.setdefault(k[0], 0)
                by[k[0]] += 1
            said.append(f"{plural(len(keys), 'starting-standing modifier')} {verb}, for "
                        + names([name(f) for f in sorted(by, key=int)]))
        return said
    if rel.endswith("FactionWindowCategoryAssociations.txt"):
        a, b = rows(old, 2), rows(new, 2)
        said = []
        for verb, keys in (("filed in the faction window", b.keys() - a.keys()),
                           ("taken out of the faction window", a.keys() - b.keys())):
            if keys:
                said.append(f"{plural(len(keys), 'faction')} {verb}: "
                            + names([name(k[1]) for k in sorted(keys, key=lambda k: int(k[1]))], 8))
        return said
    return None


def spell_messages(old, new, spell_name):
    a, b = rows(old), rows(new)
    given, reworded, cleared = [], [], []
    for k in sorted(a.keys() | b.keys(), key=lambda k: int(k[0]) if k[0].isdigit() else -1):
        was, now = a.get(k), b.get(k)
        if was == now:
            continue
        had = was is not None and any(x for x in was[1:])
        has = now is not None and any(x for x in now[1:])
        if not had and not has:
            continue  # a blank row added or dropped says nothing
        n = spell_name.get(int(k[0]), f"spell {k[0]}") if k[0].isdigit() else k[0]
        (given if has and not had else cleared if had and not has else reworded).append(n)
    said = []
    if given:
        said.append(f"messages written for {names(given)}")
    if reworded:
        said.append(f"messages reworded for {names(reworded)}")
    if cleared:
        said.append(f"messages cleared for {names(cleared)}")
    return said


# A string a person wrote: two words of three letters or more. What a binary
# diff mostly finds is compiler names (`.?AV<lambda_...>`), build paths and
# byte runs that happen to be printable; on 10 Nov 2026 about 40 of
# eqgame.exe's 202 new strings were text, and one of them was "You must own
# Rulers of Kunark to Reincarnate."
WORDS = re.compile(r"[A-Za-z]{3,}[ ,.:'-]+[A-Za-z]{3,}")


TAG = re.compile(r"<[^>]*>")


def readable(xs):
    """The strings a person wrote, with the spell window's <BR>/<PRE> taken
    out so a line reads as text and is judged as text."""
    out = set()
    for x in xs:
        if x.startswith((".?A", "C:\\", "c:\\")):
            continue
        t = " ".join(TAG.sub(" ", x).split())
        bare = t.replace("%s", "").replace("%i", "").replace("%u", "")
        if WORDS.search(t) and sum(c.isalpha() or c == " " for c in bare) >= 0.75 * len(bare):
            out.add(t)
    return sorted(out, key=str.lower)


def binary(rel, info, old_label, new_label):
    said = []
    added, removed = info.get("added", []), info.get("removed", [])
    stamp = lambda xs: " ".join(x for x in (next((s for s in xs if DATE.match(s)), None),
                                            next((s for s in xs if TIME.match(s)), None)) if x)
    now, was = " ".join(stamp(added).split()), " ".join(stamp(removed).split())
    def signed(xs, label):
        # A signed binary carries several UTCTimes: the certificate's validity
        # either side and the countersignature. The signing is the latest one
        # not after the snapshot was taken; 2026-08-05 00:00 is a certificate.
        day = label[2:4] + label[5:7] + label[8:10]
        stamps = sorted(m[0] for m in map(SIGNED.match, xs) if m and m[0][:6] <= day)
        if not stamps:
            return ""
        t = stamps[-1]
        return f"20{t[0:2]}-{t[2:4]}-{t[4:6]} {t[6:8]}:{t[8:10]} UTC"
    if now:
        said.append(f"built {now}" + (f" (was {was})" if was else ""))
    elif signed(added, new_label):
        was = signed(removed, old_label)
        said.append(f"signed {signed(added, new_label)}" + (f" (was {was})" if was else ""))
    if added or removed:
        said.append(", ".join(x for x in (f"{len(added):,} strings added" if added else "",
                                         f"{len(removed):,} removed" if removed else "") if x))
    return said


# A lookahead, so a control nested inside a window is found as well as the
# window: the window's own match swallows its children otherwise, and nine
# new Player Window controls read as "PlayerWindow changed".
CONTROL = re.compile(r'(?=<(\w+) item="([^"]+)">(.*?)</\1>)', re.S)


def ui_controls(old, new):
    """A UI file in the controls it names: `item="PW_Reincarnate"`."""
    a = {m[2]: (m[1], m[3]) for m in CONTROL.finditer(old)}
    b = {m[2]: (m[1], m[3]) for m in CONTROL.finditer(new)}
    if not a and not b:
        return None
    said = []
    for verb, keys in (("added", sorted(b.keys() - a.keys())),
                       ("changed", sorted(k for k in a.keys() & b.keys() if a[k] != b[k])),
                       ("removed", sorted(a.keys() - b.keys()))):
        if keys:
            said.append(f"{plural(len(keys), 'control')} {verb}: " + names(keys, 6))
    return said


def generic(old, new):
    """Any other kept text file: rows added, changed and removed."""
    a, b = rows(old), rows(new)
    # A table keyed on its first field has rows; anything else, lines.
    unit = "row" if "^" in new else "line"
    return [c for c in [counts(len(b.keys() - a.keys()),
                               sum(1 for k in a.keys() & b.keys() if a[k] != b[k]),
                               len(a.keys() - b.keys()), unit)] if c]


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("diff", help="diff-client.py's --json output, or - for stdin")
    ap.add_argument("--snapshots", default=str(ROOT / "snapshots/everquest-legends"))
    ap.add_argument("--out", required=True)
    args = ap.parse_args()

    d = json.load(sys.stdin if args.diff == "-" else open(args.diff))
    snaps = pathlib.Path(args.snapshots)
    old, new = Snap(snaps / d["old"]), Snap(snaps / d["new"])

    sp, st, db = d.get("spells", {}), d.get("strings", {}), d.get("dbstrings", {})
    spell_name = {s["id"]: s["name"] for k in ("added", "changed", "removed")
                  for s in sp.get(k, [])}
    dbstr_new = new.text("dbstr_us.txt") or ""
    dbstr_old = old.text("dbstr_us.txt") or ""
    faction = {**dbstr_type(dbstr_old, 45), **dbstr_type(dbstr_new, 45)}

    out = []
    # A copy of the game under `client/`, file for file, is one row. The
    # 17 Nov 2026 patch shipped 11,828 files there, 11,822 identical to the
    # top-level file of the same name; listed one by one they made the patch
    # page 1.7 MB and buried the 18 files that changed. The ones that differ
    # from their twin keep their own rows.
    def mirrored(rel):
        if not rel.startswith("client/") or rel in old.files:
            return False
        twin = new.files.get(rel[len("client/"):])
        return twin is not None and twin.get("sha256") == new.files[rel].get("sha256")
    mirrors = [r for r in d["files"].get("added", []) if mirrored(r)]
    if mirrors:
        out.append({
            "path": "client/",
            "text_added": [],
            "text_removed": [],
            "change": "added",
            "size_before": None,
            "size_after": sum(new.files[r]["size"] for r in mirrors),
            "said": [f"{len(mirrors):,} files, each identical to the game file of the same name"],
        })
    skip = set(mirrors)
    for change in ("changed", "added", "removed"):
        for rel in d["files"].get(change, []):
            if rel in skip:
                continue
            was, now = old.files.get(rel), new.files.get(rel)
            said = None
            if rel == "spells_us.txt":
                said = [counts(len(sp.get("added", [])), len(sp.get("changed", [])),
                               len(sp.get("removed", [])), "spell")]
            elif rel == "eqstr_us.txt":
                said = [counts(len(st.get("added", [])), len(st.get("changed", [])),
                               len(st.get("removed", [])), "string")]
            elif rel == "dbstr_us.txt":
                said = [counts(len(db.get("added", [])), len(db.get("changed", [])),
                               len(db.get("removed", [])), "database string")]
            elif rel in d.get("binaries", {}):
                said = binary(rel, d["binaries"][rel], d["old"], d["new"])
            else:
                a, b = old.text(rel), new.text(rel)
                if a is not None and b is not None:
                    if rel == "Resources/ZoneNames.txt":
                        said = zone_names(a, b)
                    elif rel == "spells_us_str.txt":
                        said = spell_messages(a, b, spell_name)
                    elif rel.startswith("Resources/Faction/"):
                        said = faction_files(rel, a, b, faction)
                    elif rel.lower().endswith(".xml"):
                        said = ui_controls(a, b)
                    if said is None:
                        said = generic(a, b)
            text = d.get("binaries", {}).get(rel, {})
            out.append({
                "path": rel,
                "text_added": readable(text.get("added", [])),
                "text_removed": readable(text.get("removed", [])),
                "change": change,
                "size_before": was["size"] if was else None,
                "size_after": now["size"] if now else None,
                "said": [s for s in (said or []) if s],
            })

    path = pathlib.Path(args.out)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps({"old": d["old"], "new": d["new"], "files": out},
                               indent=1, ensure_ascii=False) + "\n")
    told = sum(1 for f in out if f["said"])
    print(f"patch-files: {len(out)} file(s), {told} described -> {path}", file=sys.stderr)


if __name__ == "__main__":
    main()
