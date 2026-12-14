#!/usr/bin/env python3
"""Fold a client diff into `assets/patches.json`, which only ever grows.

`tools/snapshot-client.py` keeps a dated copy of the client's data files and
`tools/diff-client.py` says what moved between two of them. Both are for a
person at a terminal on patch day. This turns that into something the site can
show: what changed, when, and — for a spell — what it used to be.

# Why an asset rather than a derivation

A diff is only computable while both snapshots exist, and a snapshot is 2.9 MB
of compressed client files. Keeping every one forever to answer "what did this
spell used to cost" is the expensive way round. The *answer* is a few hundred
bytes a patch, so it is written down once and committed, and the snapshots can
be pruned without losing the history.

That also makes the history checkable: the asset says a spell's Shadowknight
level went from 8 to 5 on the 18th, and the two snapshots that established it
are named in the row.

# What a change is worth saying

The raw diff is field-by-field on the parser's own struct, and most of it is
not readable — `effects` is a list of slots with `spa`, `calc` and `base2` in
it. Each field is therefore rendered into a sentence at import, while both
sides are still in hand, rather than at display time:

    classes    Shadowknight 8 -> 5
    effects    slot 1: max 12 -> 16

Anything with no renderer falls back to naming the field and saying it moved,
which is honest and still tells a reader where to look.

Usage:
    tools/import-patches.py DIFF.json [DIFF.json ...] [-o assets/patches.json]
    tools/diff-client.py A B --json - | tools/import-patches.py -
"""

import argparse
import json
import pathlib
import sys


def say(msg):
    print(f"import-patches: {msg}", file=sys.stderr)


def describe_classes(a, b):
    """Per class, so a reader sees which one moved."""
    a, b = a or {}, b or {}
    out = []
    for cls in sorted(set(a) | set(b)):
        x, y = a.get(cls), b.get(cls)
        if x == y:
            continue
        if x is None:
            out.append(f"{cls} may now cast it at {y}")
        elif y is None:
            out.append(f"{cls} can no longer cast it")
        else:
            out.append(f"{cls} {x} → {y}")
    return out


def describe_effects(a, b):
    """Slot by slot, naming only the numbers that moved.

    The slots are positional and stay put across a patch in practice, so they
    are compared pairwise. A slot appearing or disappearing is said outright
    rather than reported as every field changing at once.
    """
    a, b = a or [], b or []
    out = []
    for i in range(max(len(a), len(b))):
        x = a[i] if i < len(a) else None
        y = b[i] if i < len(b) else None
        if x == y:
            continue
        slot = (y or x).get("slot", i + 1)
        if x is None:
            out.append(f"slot {slot} added")
            continue
        if y is None:
            out.append(f"slot {slot} removed")
            continue
        for k in sorted(set(x) | set(y)):
            if x.get(k) != y.get(k):
                out.append(f"slot {slot}: {k} {x.get(k)} → {y.get(k)}")
    return out


def describe_plain(a, b):
    return [f"{a} → {b}"]


RENDER = {"classes": describe_classes, "effects": describe_effects}


def describe(field, a, b):
    lines = RENDER.get(field, describe_plain)(a, b)
    # A renderer that finds nothing to say about two values it was told differ
    # would silently drop the change. Better to name the field.
    return lines or ["changed"]


SNAPSHOTS = pathlib.Path(__file__).resolve().parent.parent / "snapshots/everquest-legends"


def fold_mirrors(added, label):
    """`added`, with a copy of the game under `client/` as one entry.

    The 17 Nov 2026 patch shipped 11,828 files under `client/`, 11,822 of them
    identical to the top-level file of the same name, and the patch page drew
    a table row for each. A file there that matches its top-level twin in the
    post-patch snapshot becomes the single entry `client/`; one that differs
    keeps its own. Without the snapshot nothing can be told apart, so the list
    is left as it is.
    """
    try:
        files = json.load(open(SNAPSHOTS / label / "manifest.json"))["files"]
    except (OSError, ValueError, KeyError):
        return added
    sha = {f["path"]: f.get("sha256") for f in files}
    def mirror(rel):
        twin = rel[len("client/"):]
        return rel.startswith("client/") and twin in sha and sha[twin] == sha.get(rel)
    kept = [r for r in added if not mirror(r)]
    if len(kept) == len(added):
        return added
    return ["client/"] + kept


def fold(patches, diff):
    """One diff as a patch row, replacing any row for the same pair.

    A row is replaced wholesale, so anything a diff cannot know is carried
    across by hand. There are two such fields, and both are typed by a person:
    `name`, what the game called this patch, and `notes`, what the game said
    it was. Re-running the import from the same two snapshots must not blank
    either --- a diff can say a hundred spells moved and never say why, and
    the announcement is the only part of a patch page a reader can act on.
    """
    kept = next((p for p in patches if p["label"] == diff.get("new")), {})
    # An announcement usually arrives before the diff does, and it arrives on a
    # row of its own. `import-patch-notes.py` places notes by *date*, and adds a
    # row labelled by the bare date when the snapshot has not been taken yet ---
    # which on patch day it has not, because the patch has not been applied.
    #
    # On 9 September that produced two rows for one patch: `2026-09-09` holding
    # the announcement and an empty diff, and `2026-09-09-post-patch` holding
    # 34 changed files and no name. The site would have shown both.
    #
    # So a diff adopts the announcement-only row for its date: same date, a
    # label that is the bare date rather than a snapshot name, and no diff of
    # its own. The last clause is what keeps this safe on a day with two
    # patches --- 25 August has `-post-patch` and `-post-patch-2`, and neither
    # is adoptable because both carry a `previous`.
    if not kept:
        kept = next((p for p in patches
                     if p.get("date") == "-".join(diff.get("new", "").split("-")[:3])
                     and p.get("label") == p.get("date")
                     and not p.get("previous")), {})
    adopted = kept.get("label", "")
    old, new = diff.get("old", ""), diff.get("new", "")
    # A comparison that failed is not a comparison that found nothing
    # (EQLDB-318). Refused whole: half a patch row is worse than the row
    # already there.
    if diff.get("not_compared"):
        sys.exit(f"refusing {new}: the differ could not compare "
                 + "; ".join(f"{k} ({v})" for k, v in sorted(diff["not_compared"].items())))
    s = diff.get("spells") or {}
    row = {
        "label": new,
        # Filled by --name, and only ever added: a later import from a diff
        # that carries no name leaves the one already written alone.
        "name": kept.get("name", ""),
        # Filled by `tools/import-patch-notes.py`, and carried for the same
        # reason. This one is a page's worth of prose rather than a phrase,
        # so losing it is not a blank a reader would notice as missing --- the
        # page would simply stop having an announcement and look like a patch
        # that never got one.
        "notes": kept.get("notes", ""),
        # And where it came from. Not read by the site --- see the note on
        # `notes` in store.rs about what a page carries --- but the asset is
        # where this project keeps provenance, and a paragraph nobody can
        # trace is a paragraph nobody can check.
        "notes_source": kept.get("notes_source", ""),
        # The label is dated by convention — `2026-08-18-post-patch` — and the
        # date is what a reader sorts and reads by, so it is lifted out rather
        # than parsed again by everything downstream.
        "date": "-".join(new.split("-")[:3]),
        "previous": old,
        "files_changed": len((diff.get("files") or {}).get("changed") or []),
        "files_added": len((diff.get("files") or {}).get("added") or []),
        "files_removed": len((diff.get("files") or {}).get("removed") or []),
        # `files_local` is gone. The differ no longer carries the locally
        # written files at all -- see its header -- and a count of something
        # the row cannot name was the least useful half of it.
        
        # And the names, because a count cannot answer the question anybody
        # actually has, which is *which* file. The counts above are kept
        # beside them rather than derived: a row written before this stood
        # has a count and no names, and a reader can tell the difference
        # between "nothing moved" and "nobody wrote down what did".
        "files": {
            "changed": (diff.get("files") or {}).get("changed") or [],
            "added": fold_mirrors((diff.get("files") or {}).get("added") or [],
                                  diff.get("new", "")),
            "removed": (diff.get("files") or {}).get("removed") or [],
        },
        "spells_added": s.get("added") or [],
        "spells_removed": s.get("removed") or [],
        "spells_changed": [
            {
                "id": c["id"],
                "name": c.get("name") or "",
                "changes": [
                    {"field": f, "said": line}
                    for f, (a, b) in (c.get("fields") or {}).items()
                    for line in describe(f, a, b)
                ],
            }
            for c in (s.get("changed") or [])
        ],
    }
    # The string table, carried through for the same reason as everything
    # else here: it is only comparable while both snapshots exist. Nothing
    # renders these yet, and a row that predates `eqstr_us.txt` being kept
    # has no `strings` at all, so the key is written only when there is one.
    # The database strings are a second file and a second question: a patch
    # can move either, and the 1 Sep 2026 one moved only this. Carried under
    # its own keys so a reader can tell which file a line came from.
    # What the achievement table did. The 1 Sep 2026 patch withdrew four and
    # turned 53 requirements optional, and none of it reached the page: the
    # patch said "four Resources/Achievements files changed" and stopped.
    ac = diff.get("achievements")
    if ac:
        row["achievements_added"] = ac.get("added") or []
        row["achievements_removed"] = ac.get("removed") or []
        row["achievements_changed"] = ac.get("changed") or []

    ds = diff.get("dbstrings")
    if ds:
        row["dbstrings_added"] = ds.get("added") or []
        row["dbstrings_removed"] = ds.get("removed") or []
        row["dbstrings_changed"] = ds.get("changed") or []

    st = diff.get("strings")
    if st:
        row["strings_added"] = st.get("added") or []
        row["strings_removed"] = st.get("removed") or []
        row["strings_changed"] = st.get("changed") or []
    # A section the diff does not carry at all -- `--files-only`, or a run
    # that predates the section -- says nothing about it, so whatever the row
    # being replaced held is kept rather than emptied.
    for sec in ("spells", "achievements", "dbstrings", "strings"):
        if sec not in diff:
            for k, v in kept.items():
                if k.startswith(sec + "_"):
                    row[k] = v
    drop = {row["label"]} | ({adopted} if adopted else set())
    patches = [p for p in patches if p.get("label") not in drop]
    patches.append(row)
    patches.sort(key=lambda p: (p.get("date") or "", p.get("label") or ""))
    return patches


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("inputs", nargs="+", help="diff JSON, or - for stdin")
    ap.add_argument("-o", "--out", default="assets/patches.json")
    ap.add_argument("--name", default="",
                    help="what the game called this patch, e.g. "
                         "'Hotfix 09/02/2026'. Only with a single diff: it "
                         "names one patch and there would be no way to say "
                         "which of several it meant")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    if args.name and len(args.inputs) != 1:
        sys.exit("--name names one patch; pass one diff at a time")

    out = pathlib.Path(args.out)
    doc = json.loads(out.read_text(encoding="utf-8")) if out.exists() else {}
    patches = doc.get("patches") or []
    before = len(patches)

    for src in args.inputs:
        text = sys.stdin.read() if src == "-" else pathlib.Path(src).read_text("utf-8")
        try:
            diff = json.loads(text)
        except json.JSONDecodeError as e:
            say(f"{src}: not JSON ({e}) — skipped")
            continue
        if not diff.get("new"):
            say(f"{src}: no `new` snapshot named — skipped")
            continue
        patches = fold(patches, diff)
        if args.name:
            for row in patches:
                if row["label"] == diff["new"]:
                    row["name"] = args.name
        # By label, not `patches[-1]`: the rows are sorted by date, so folding
        # a patch older than one already held puts it somewhere in the middle
        # and the last row is somebody else's.
        s = next(r for r in patches if r["label"] == diff["new"])
        say(f"{s['label']}: {len(s['spells_added'])} spell(s) added, "
            f"{len(s['spells_changed'])} changed, {len(s['spells_removed'])} removed, "
            f"{s['files_changed']} file(s) shipped")
        if "strings_changed" in s:
            say(f"{s['label']}: {len(s['strings_added'])} string(s) added, "
                f"{len(s['strings_changed'])} changed, "
                f"{len(s['strings_removed'])} removed")
        if "achievements_changed" in s:
            say(f"{s['label']}: {len(s['achievements_added'])} achievement(s) "
                f"added, {len(s['achievements_changed'])} changed, "
                f"{len(s['achievements_removed'])} removed")
        if "dbstrings_changed" in s:
            say(f"{s['label']}: {len(s['dbstrings_added'])} database string(s) "
                f"added, {len(s['dbstrings_changed'])} changed, "
                f"{len(s['dbstrings_removed'])} removed")

    doc["note"] = (
        "What each patch changed, as established by comparing two client "
        "snapshots. Written down rather than recomputed: a diff is only "
        "possible while both snapshots exist, and the answer is a few hundred "
        "bytes where a snapshot is megabytes. Each row names the two it came "
        "from. Nothing here is ever removed — a patch that happened stays "
        "happened."
    )
    doc["patches"] = patches
    say(f"{before} patch(es) held, {len(patches)} now")
    if args.dry_run:
        say("dry run; nothing written")
        return 0
    out.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    say(f"wrote {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
