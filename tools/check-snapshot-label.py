#!/usr/bin/env python3
"""Snapshot one label twice, the second time without a kept file, and read it.

EQLDB-316: snapshot-client.py rewrote a label in place and left the first
run's copy of a file the second run no longer had; diff-client.py walked the
directory and restored it, so a patch diff parsed a file the current manifest
recorded as gone. This requires the stale copy removed, a file another tool
put beside the snapshot (prepatch.py's zone-objects.json) left alone, and the
reader to restore exactly what the manifest kept.

A scratch game directory and snapshot root, deleted afterwards. Needs zstd.
"""
import importlib.util
import pathlib
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent


def main() -> int:
    if not shutil.which("zstd"):
        print("    snapshot label: zstd not installed, not checked")
        return 0
    with tempfile.TemporaryDirectory(prefix="eqldb-snap-check-") as t:
        t = pathlib.Path(t)
        game, out = t / "game", t / "snaps"
        game.mkdir()
        (game / "eqhost.txt").write_text("[LoginServer]\nHost=eql-livl01.example:5998\n")
        (game / "spells_us.txt").write_text("1^Old Spell^\n")
        (game / "dbstr_us.txt").write_text("1^1^x\n")

        def snap():
            subprocess.run([sys.executable, str(ROOT / "tools/snapshot-client.py"),
                            "--game-dir", str(game), "--out", str(out), "--label", "L"],
                           check=True, capture_output=True, text=True)

        snap()
        label = out / "everquest-legends" / "L"
        (label / "zone-objects.json").write_text("{}")
        (game / "spells_us.txt").unlink()
        snap()

        bad = []
        if (label / "spells_us.txt.zst").exists():
            bad.append("the first run's spells_us.txt.zst is still in the snapshot")
        if not (label / "zone-objects.json").exists():
            bad.append("zone-objects.json, which prepatch.py wrote, was removed")

        spec = importlib.util.spec_from_file_location("dc", ROOT / "tools/diff-client.py")
        dc = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(dc)
        # Put the stale copy back, as an older snapshot-client would have left
        # it: the reader must not restore it either.
        shutil.copy(game / "dbstr_us.txt", label / "spells_us.txt")
        into = t / "into"
        got = dc.unpack(label, into)
        if sorted(got) != ["dbstr_us.txt"] or (into / "spells_us.txt").exists():
            bad.append(f"unpack restored {sorted(got)}, not only what the manifest kept")

    if bad:
        for b in bad:
            print(f"snapshot label: {b}", file=sys.stderr)
        return 1
    print("    snapshot label: a retaken label holds and restores only what its manifest kept")
    return 0


if __name__ == "__main__":
    sys.exit(main())
