#!/usr/bin/env python3
"""Keep a copy of the client's data files, so a patch can be diffed afterwards.

The client's own tables are the best source eqldb has — the spell file, the
string table, the faction and achievement tables. They are also overwritten
in place on patch day, and once that happens the previous version is gone.
Nothing else on disk remembers it: the database holds what was *parsed*, which
is a lossy reading of the file and cannot answer "what did this row say last
week".

So this takes a dated copy before the patch lands, and `tools/diff-client.py`
compares two of them afterwards.

# What is kept, and what is only fingerprinted

Keeping all 718 files under `Resources` costs 10 MB a snapshot, which is a lot
of repository for tables nothing here reads. Keeping only what eqldb parses
would mean a patch could change something we do not read yet and leave no
trace that it happened.

Both, then, at different resolutions:

  * **Bytes** for the files eqldb parses — `spells_us.txt`, `dbstr_us.txt`,
    `spells_us_str.txt`, `eqstr_us.txt` and the Achievements and Faction
    tables. 3.0 MB compressed, and a real before-and-after.

    `eqstr_us.txt` was fingerprinted and not kept until the evening patch on
    25 Aug 2026 moved it. It is the client's own spelling of every skill and
    `tools/import-skills.py` reads it, so that patch changed something eqldb
    publishes and left nothing to compare it against. A file the project
    parses belongs on this list even when it is small enough to overlook.

    `racedata.txt` is the exception to "the files eqldb parses": nothing here
    reads it. It is kept because the 15 September 2026 patch moved it and the
    snapshots could say nothing more than that, and because at 158 KB the
    argument for fingerprinting it rather than keeping it was never about
    cost. See the note on the list itself.
  * **Bytes** for the four binaries a patch is most likely to be, and often
    only, about: `eqgame.exe`, `eqmain.dll`, `EQGraphics.dll` and
    `OptionsEditor.exe`. 7.4 MB compressed, which more than doubles a
    snapshot, and it is spent on purpose: the 2 September evening patch moved
    those four and nothing else, and with only their hashes there was nothing
    to say about it beyond "they moved".

    `diff-client.py` reads their strings rather than their code, and the
    strings alone would have cost 0.22 MB. The bytes are kept anyway so that
    a question nobody thought to ask on patch day can still be asked, which
    is the same reason the data files are kept whole.

    `--all-binaries` widens that to every top-level `.exe` and `.dll` --- 26
    rather than 4, for about 14.6 MB more. Most of the extra 22 are static
    redistributables (`vcruntime140`, `msvcp140`, `d3dcompiler_47`, the five
    `v8*`) that a game patch has no reason to touch, and keeping them is
    mostly insurance. Four of them are not: `LaunchPad.exe`, `cohtml`,
    `RenoirCore` and `MediaDecoders` are the launcher and the Coherent UI
    layer, and the client's own UI is drawn by them. Worth the flag on a
    patch that is expected to change the UI, and hammackj asked for it on
    9 September for exactly that reason: *"I want to hold the old versions
    of all the files and binaries."*

  * **A sha256** for every other file the client ships, in the manifest. That
    is a few bytes each and it answers "did this change" for all 718, which is
    what tells you where to look next time.

The split is recorded per file in the manifest, so a later reader can tell the
difference between "unchanged" and "not kept".

# Compressed, and committed

zstd-19 takes the three big text files from 53 MB to 2.9. They are
caret-delimited numbers, which is close to the best case for a compressor, and
at that size a snapshot per patch is an ordinary thing for a repository to
carry. Being in git is the point: a snapshot nobody else can fetch is a
snapshot that only helps the machine it was taken on.

Usage:
    tools/snapshot-client.py --game-dir "/path/to/EverQuest Legends"
    tools/snapshot-client.py --game-dir ... --label pre-patch-2026-08-18
    tools/snapshot-client.py --game-dir ... --all-binaries
"""

import argparse
import datetime
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

# Files whose bytes are kept. Everything else in the client is fingerprinted
# and not stored -- see the header.
KEPT = [
    "spells_us.txt",
    "spells_us_str.txt",
    "dbstr_us.txt",
    "eqstr_us.txt",
    # The race table: which model, which sounds, and how tall, for all 982
    # races the client can draw. 158 KB of caret-delimited numbers, so it
    # costs about as much as noticing it does.
    #
    # Kept from 15 September 2026, and the patch that day is why. It moved
    # this file and the snapshots could say only that -- fingerprint before,
    # different fingerprint after, and no way to ask what in it changed.
    # Comparing Legends against a month-old live EverQuest install instead
    # turned up the Vah Shir being renamed Kerran and re-modelled, and race
    # 993 being retagged off a model Legends does not ship. Neither is
    # something the manifest could have said, and neither can be dated to a
    # patch now, because there is no earlier copy to date it against.
    #
    # Nothing in eqldb parses this. That is not an argument against keeping
    # it -- it is the same argument the header already makes for the 718
    # fingerprinted files, one resolution up: a patch can change something we
    # do not read yet, and the cheap time to start being able to read it is
    # before the change rather than after.
    "racedata.txt",
    # The zone list: id, display name, two numbers. 20 KB. The 10 Nov 2026
    # patch renamed zone 84 Firiona Vie to Tomar's Terrorfields and added 888
    # Permafrost Keep, and the snapshot could only say the file moved; the
    # 4 Nov copy was rebuilt afterwards from the new file and checked against
    # that snapshot's sha256.
    "Resources/ZoneNames.txt",
    # Collections, new on 1 December 2026: books, chapters, pages, and the
    # items that fill them, by item id. 19 KB in all. Kept from the day they
    # shipped so the next patch that moves them can say what moved.
    "Resources/CollectionBooks.txt",
    "Resources/CollectionChapters.txt",
    "Resources/CollectionPages.txt",
    "Resources/CollectionItemPages.txt",
    "Resources/CollectionItems.txt",
    # The launcher's own strings. 19 KB; the same patch rewrote it.
    "eqlsstr_us.txt",
    # The four the 2 September evening patch moved, and nothing else with
    # them. There was nothing to compare them against -- the same hole
    # `eqstr_us.txt` fell through on 25 August, one layer down.
    #
    # 7.4 MB a snapshot against the 3.0 MB everything else takes, and kept
    # whole rather than as their strings, which would have been 0.22 MB. The
    # strings are what a diff reads and `diff-client.py` still pulls them
    # out -- but it pulls them out of these, so a question nobody thought to
    # ask at snapshot time can still be asked later. That is the whole reason
    # the data files are kept whole too.
    "eqgame.exe",
    "eqmain.dll",
    "EQGraphics.dll",
    "OptionsEditor.exe",
]
KEPT_TREES = [
    "Resources/Achievements",
    "Resources/Faction",
]
# Fingerprinted but never stored: the checksums the client ships beside every
# file. They change whenever their file does and say nothing on their own.
SKIP = (":crc",)

# Directories that are not the patch. Everything the client ships is
# fingerprinted; these are what the machine put there afterwards --- the
# player's screenshots and their archive, the client's own logs, per-character
# settings, the browser cache the Coherent layer keeps, and the git repo the
# screenshot pipeline versions its indexes in. Hashing them would add 15,000
# rows that change every session and answer nothing about a patch.
#
# `LaunchPad.libs` is not one tree but two things: the launcher's own shipped
# DLLs, which a patch does move, and beside them the Chromium profile it runs
# on --- cache, cookies, code cache, leveldb, and eleven log files. The
# 9 September patch changed 68 files and 30 of them were that profile, which
# buries the 38 that shipped. So the skip is by path prefix rather than by top
# directory: the launcher's binaries stay, its browser state goes.
SKIP_PREFIXES = (
    "Screenshots/", "Logs/", "userdata/", "GPUCache/", ".git/",
    "old_GPUCache_",
    "LaunchPad.libs/LaunchPad.Cache/", "LaunchPad.libs/Logs/",
)


def is_local_tree(rel):
    # A subfolder of `maps/` is a player's map set, never the client's: see
    # LOCAL in diff-client.py, which skips the same files in older snapshots.
    if rel.startswith("maps/") and rel.count("/") > 1:
        return True
    return rel.startswith(SKIP_PREFIXES)


# Kept whole though they are not in `KEPT`: the UI definitions, which are text,
# small, and the thing a UI patch changes.
#
# The 9 September patch moved `EQUI_PlayerWindow*.xml` in all three skins ---
# 21 files, each about 1,800 bytes bigger --- and that was the patch's visible
# change. The manifest could say they moved and nothing could say what in them
# did, because their bytes were not kept. 534 files and 14 MB raw, which zstd
# takes to well under a megabyte; the textures beside them in `uifiles/` are
# 400 MB and stay fingerprinted only.
KEPT_GLOBS = ["uifiles/*/*.xml", "uifiles/*/*.ini"]


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def zstd(src, dst):
    """Compress src to dst. Falls back to a plain copy if zstd is missing."""
    try:
        subprocess.run(["zstd", "-19", "-T0", "-q", "-f", "-o", str(dst), str(src)],
                       check=True)
        return True
    except (FileNotFoundError, subprocess.CalledProcessError):
        shutil.copy2(src, dst.with_suffix(dst.suffix.replace(".zst", "")))
        return False


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--game-dir", required=True)
    ap.add_argument("--out", default="snapshots")
    ap.add_argument("--game", default="everquest-legends")
    ap.add_argument("--label", default="",
                    help="what this snapshot is, e.g. pre-patch-2026-08-18. "
                         "Defaults to today's date.")
    ap.add_argument("--taken-at", default="",
                    help="ISO date to stamp; defaults to today")
    ap.add_argument("--all-binaries", action="store_true",
                    help="keep every top-level .exe and .dll whole, not just "
                         "the four the client patches usually move. ~14.6 MB "
                         "more per snapshot; see the header.")
    args = ap.parse_args()

    game_dir = pathlib.Path(args.game_dir)
    if not game_dir.is_dir():
        sys.exit(f"no game directory at {game_dir}")
    # The patcher fetches whatever the login server's build is, so a client
    # pointed at the test server holds test files under the same names. On
    # 22 Oct 2026 the live bottle had been on `tstl01` for weeks, and a
    # snapshot of it would have been diffed as though it were a live patch.
    # Every snapshot before then names `livl01`.
    host = game_dir / "eqhost.txt"
    login = re.search(r"^Host=(\S+)", host.read_text(errors="replace"), re.M) \
        if host.is_file() else None
    if not login or "-livl" not in login.group(1):
        sys.exit(f"refusing: {host} names "
                 f"{login.group(1) if login else 'no login server'}, not live")

    taken = args.taken_at or datetime.date.today().isoformat()
    label = args.label or taken
    root = pathlib.Path(args.out) / args.game / label
    root.mkdir(parents=True, exist_ok=True)

    kept_names = set(KEPT)
    if args.all_binaries:
        kept_names |= {
            p.name for p in game_dir.iterdir()
            if p.is_file() and p.suffix.lower() in (".exe", ".dll")
        }
    for tree in KEPT_TREES:
        d = game_dir / tree
        if d.is_dir():
            for p in sorted(d.rglob("*")):
                if p.is_file() and not p.name.endswith(SKIP):
                    kept_names.add(str(p.relative_to(game_dir)))
    for pat in KEPT_GLOBS:
        for p in sorted(game_dir.glob(pat)):
            if p.is_file() and not p.name.endswith(SKIP):
                kept_names.add(str(p.relative_to(game_dir)))

    files, stored, bytes_raw, bytes_out = [], 0, 0, 0
    for p in sorted(game_dir.rglob("*")):
        if not p.is_file() or p.name.endswith(SKIP):
            continue
        rel = str(p.relative_to(game_dir))
        # Everything the client ships, minus the trees the machine wrote.
        #
        # This was "only the top level and Resources", on the grounds that the
        # zone .txt files are geometry and there are thousands of them. True of
        # the geometry and false of everything else that rule excluded: 3,488
        # files of `uifiles/` --- which is the client's UI, in three skins ---
        # along with `sounds/`, `maps/`, `SpellEffects/`, `Textures/`,
        # `LaunchPad.libs/` and six smaller trees. About 11,300 shipped files
        # and 2.2 GB that a patch could rewrite whole while a diff of two
        # snapshots reported nothing changed.
        #
        # It cost nothing to find out and would have cost the 9 September patch
        # its UI changes: that snapshot was taken with `--all-binaries`
        # precisely because the UI was expected to move, and the UI is not a
        # binary --- it is `uifiles/`, which was invisible here.
        #
        # A sha256 is 64 bytes. 11,300 more rows is ~1.4 MB of manifest, which
        # git stores compressed and which answers "did this change" for the
        # whole client rather than a fifth of it.
        if is_local_tree(rel):
            continue
        try:
            digest, size = sha256(p), p.stat().st_size
        except OSError as e:
            print(f"  unreadable, skipped: {rel} ({e})", file=sys.stderr)
            continue
        row = {"path": rel, "size": size, "sha256": digest, "kept": False}
        bytes_raw += size
        if rel in kept_names:
            dst = root / (rel + ".zst")
            dst.parent.mkdir(parents=True, exist_ok=True)
            zstd(p, dst)
            row["kept"] = True
            stored += 1
            bytes_out += dst.stat().st_size if dst.exists() else 0
        files.append(row)

    manifest = {
        "note": (
            "A copy of the client's data files, taken before a patch "
            "overwrote them. `kept` says whether this snapshot holds the "
            "file's bytes or only its hash: the files eqldb parses are kept "
            "in full, and everything else is fingerprinted so a later "
            "comparison can still say whether it changed."
        ),
        "game": args.game,
        "label": label,
        "taken_at": taken,
        "game_dir_name": game_dir.name,
        "all_binaries": bool(args.all_binaries),
        "files": files,
    }
    # A label taken twice is written over in place. Anything the earlier run
    # kept and this one did not is removed, so the directory holds exactly
    # what this manifest lists (EQLDB-316); left behind, an old spell file sat
    # beside a manifest recording it gone, and the differ restored it.
    #
    # Only `.zst` files: the directory also holds what other tools put there
    # beside a snapshot -- prepatch.py's zone-objects.json -- and those are
    # not this script's to remove. `diff-client.py` restores from the
    # manifest, so nothing unlisted reaches it either way.
    held = {r["path"] for r in files if r["kept"]}
    for p in sorted(root.rglob("*.zst")):
        if not p.is_file():
            continue
        rel = str(p.relative_to(root))
        if rel.removesuffix(".zst") not in held:
            p.unlink()
            print(f"  removed {rel}, kept by an earlier run of {label} and not this one")
    (root / "manifest.json").write_text(
        json.dumps(manifest, indent=1) + "\n", encoding="utf-8")

    print(f"snapshot {label} -> {root}")
    print(f"  {len(files)} file(s) fingerprinted, {stored} kept in full")
    print(f"  {bytes_raw/1e6:.1f} MB seen, {bytes_out/1e6:.1f} MB written")
    return 0


if __name__ == "__main__":
    sys.exit(main())
