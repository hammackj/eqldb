#!/usr/bin/env python3
"""Get the "before" side of the next patch onto disk, while it still exists.

A patch overwrites the install in place, and three things about the old
client can only be read before it does:

  1. **The snapshot** (`tools/snapshot-client.py`): the text tables and
     binaries whole, a sha256 of everything else.
  2. **Zone object counts** (`tools/zone-objects.py`): snapshots keep no zone
     archives, so what each zone placed is counted now or never.
  3. **The images** (`tools/image-diff.py` reads them after): every loose
     image and every `.s3d`/`.eqg`/`.zon` the manifest lists, copied to
     `$EQL_PREPATCH_DIR/<label>/` (default `~/eql-prepatch`, or
     `--copy-root`). About 5 GB.

This does whichever of them is missing for `<label>`, and checks the copy
against the snapshot's manifest file by file. A mismatch means the install is
not the client that snapshot describes -- the patcher has run since -- and the
run stops: a "before" taken from the patched client would diff as no change.

The usual baseline is the last patch's post-patch snapshot, which already
has its zone counts. Between patches the install does not move, so preparing
is the image copy alone:

    tools/prepatch.py 2026-11-04-post-patch

A label with no snapshot gets one, with `--all-binaries`, which is how the
recent ones were taken.

Only one copy is kept (hammackj, 9 Dec): once the new one checks out, every
older label's copy under the copy root -- a directory holding a
prepatch.json, so nothing else there is touched -- is deleted. Pass
`--keep-old` to keep them.
"""
import argparse
import hashlib
import os
import json
import pathlib
import re
import shutil
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
COPY_ROOT = pathlib.Path(os.path.expanduser(
    os.environ.get("EQL_PREPATCH_DIR", "~/eql-prepatch")))
COPIED = re.compile(r"\.(dds|tga|bmp|png|jpg|jpeg|gif|s3d|eqg|zon)$", re.I)


def run(*cmd):
    print("+", " ".join(str(c) for c in cmd), file=sys.stderr)
    subprocess.run([str(c) for c in cmd], check=True)


def copy_hashed(src, dst):
    """Copy `src` to `dst`, returning the sha256 of the bytes written."""
    h = hashlib.sha256()
    dst.parent.mkdir(parents=True, exist_ok=True)
    with open(src, "rb") as i, open(dst, "wb") as o:
        for chunk in iter(lambda: i.read(1 << 20), b""):
            h.update(chunk)
            o.write(chunk)
    shutil.copystat(src, dst)
    return h.hexdigest()


def file_hash(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("label", help="the snapshot to prepare from, e.g. 2026-11-04-post-patch")
    ap.add_argument("--game-dir", default="")
    ap.add_argument("--game", default="everquest-legends")
    ap.add_argument("--copy-root", default=str(COPY_ROOT))
    ap.add_argument("--keep-old", action="store_true",
                    help="keep the copies of older labels (default: delete them)")
    args = ap.parse_args()

    game = pathlib.Path(args.game_dir or json.load(open(ROOT / "eqldb.json"))["game_dir"])
    snap = ROOT / "snapshots" / args.game / args.label
    copy = pathlib.Path(args.copy_root) / args.label

    if not (snap / "manifest.json").is_file():
        run(sys.executable, HERE / "snapshot-client.py", "--game-dir", game,
            "--out", ROOT / "snapshots", "--game", args.game, "--label", args.label,
            "--all-binaries")
    if not (snap / "zone-objects.json").is_file():
        run(sys.executable, HERE / "zone-objects.py", "--game-dir", game,
            "--out", snap / "zone-objects.json")

    manifest = json.load(open(snap / "manifest.json"))
    want = {f["path"]: f["sha256"] for f in manifest["files"] if COPIED.search(f["path"])}

    copied = kept = 0
    moved, missing = [], []
    for rel, digest in sorted(want.items()):
        src, dst = game / rel, copy / rel
        if not src.is_file():
            missing.append(rel)
            continue
        if dst.is_file() and file_hash(dst) == digest:
            # A rerun after an interruption, or a day later: the copy is
            # good, but the install may have been patched since it was made.
            if file_hash(src) != digest:
                moved.append(rel)
            else:
                kept += 1
            continue
        if copy_hashed(src, dst) != digest:
            moved.append(rel)
        else:
            copied += 1
    extra = [str(p.relative_to(copy)) for p in copy.rglob("*")
             if p.is_file() and str(p.relative_to(copy)) not in {*want, "prepatch.json"}
             ] if copy.is_dir() else []

    if moved or missing:
        sys.exit(f"prepatch: the install is not {args.label}: {len(moved)} file(s) differ "
                 f"({moved[:5]}), {len(missing)} gone ({missing[:5]}). The patcher has run "
                 "since; snapshot under a new label instead.")
    if extra:
        sys.exit(f"prepatch: {copy} holds {len(extra)} file(s) the manifest does not "
                 f"({extra[:5]}); clear it first")

    (copy / "prepatch.json").write_text(json.dumps({
        "label": args.label, "files": len(want),
        "bytes": sum(f["size"] for f in manifest["files"] if f["path"] in want),
    }, indent=1) + "\n")
    if not args.keep_old:
        for old in sorted(pathlib.Path(args.copy_root).iterdir()):
            if old != copy and old.is_dir() and (old / "prepatch.json").is_file():
                shutil.rmtree(old)
                print(f"prepatch: deleted the older copy {old}", file=sys.stderr)
    print(f"prepatch: {args.label} ready -- snapshot, zone objects, and {len(want):,} images "
          f"and archives in {copy} ({copied:,} copied, {kept:,} already there), every one "
          "matching the manifest", file=sys.stderr)
    print(f"""
After the patch, with <post> the new label (e.g. 2026-11-11-post-patch):

  tools/snapshot-client.py --game-dir "$GAME" --label <post> --all-binaries
  tools/zone-objects.py --game-dir "$GAME" --out snapshots/{args.game}/<post>/zone-objects.json
  tools/diff-client.py {args.label} <post>
  tools/diff-client.py {args.label} <post> --json - | tools/import-patches.py -
  tools/diff-client.py {args.label} <post> --json - | \\
      tools/patch-files.py - --out assets/patch-media/<post>/files.json
  tools/zone-objects.py --diff snapshots/{args.game}/{args.label}/zone-objects.json \\
      snapshots/{args.game}/<post>/zone-objects.json \\
      --json assets/patch-media/<post>/zone-objects.json
  tools/image-diff.py --old {copy} --new "$GAME" \\
      --pre snapshots/{args.game}/{args.label} --post snapshots/{args.game}/<post> \\
      --out assets/patch-media/<post>
  tools/import-artes.py && tools/import-reincarnation.py
  the client tables worker.sh loads from build/, or it reloads the old ones.
  --game is eqldb.json's token, `eql`, as refresh.sh passes it: the deployed
  tables carry it, and "EverQuest Legends" would relabel every row (17 Nov):
  tools/import-spells.py "$GAME" --game eql -o build/spells.{args.game}.json
  tools/extract-spell-icons.py "$GAME" -o assets/spells/{args.game}
  tools/import-achievements-client.py --resources "$GAME/Resources" \\
      --game eql -o build/achievements-client.{args.game}.json
  tools/import-faction-client.py --resources "$GAME/Resources" --dbstr "$GAME/dbstr_us.txt" \\
      --game eql -o build/faction-client.{args.game}.json
  then commit, deploy/deploy.sh, deploy/worker.sh --client build
  and last, once the patch page ships: tools/prepatch.py <post>, which
  copies the patched images and deletes this copy""", file=sys.stderr)


if __name__ == "__main__":
    main()
