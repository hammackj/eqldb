#!/usr/bin/env python3
"""Count what every zone places, so a patch can say which objects it moved.

A snapshot fingerprints a zone's archive and does not keep it: the zone
files are most of the client's 11 GB, and keeping them would make a snapshot
the size of the game. A changed fingerprint then says only that a zone
moved. Once the patch has overwritten the archive, nothing on disk can say
what was in it before.

So this reads the placements out of each zone while the files are still on
disk and writes a small summary beside the snapshot: per zone, how many
objects are placed and how many of each model. `--diff` compares two of
them.

# Two kinds of zone

  * **EQG zones** place objects in an `EQGZ` `.zon`. It is usually loose
    beside the `.eqg` and sometimes inside it; the loose one is read first,
    the way `render-model.py --zone` does. A model is the file it draws,
    `pine01.mod`.
  * **Classic zones** place actors in the `objects.wld` inside `<zone>.s3d`.
    A zone counts as classic only when `<zone>_obj.s3d` sits beside it,
    which is where the actors' meshes live. The model is the actor's name
    with `_ACTORDEF` dropped, `GPINE`.

A `.zon` that is not `EQGZ` is listed as unreadable with its magic, not
skipped, so a zone this cannot read still shows that it exists.

Every zone also carries the sha256 of the file its placements came from. Two
snapshots that agree on it agree on every placement, so the diff need not
compare the counts at all.

Usage:
    tools/zone-objects.py --game-dir "/path/to/EverQuest Legends" \\
        --out snapshots/everquest-legends/2026-11-04-pre-patch/zone-objects.json
    tools/zone-objects.py --diff A/zone-objects.json B/zone-objects.json \\
        --json assets/patch-media/<label>/zone-objects.json
"""
import argparse
import collections
import hashlib
import json
import pathlib
import struct
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import eqmodels  # noqa: E402


def member(path, want):
    """One entry of a PFS archive by name, or None, inflating only that entry.

    `eqmodels.archive` inflates every entry, which is the right thing for a
    renderer and 11 GB of zlib for a question about one file in each of
    1,469 archives. Same layout: the filename block is the entry with CRC
    `0x61580AC9`, and names pair with the other entries in offset order.
    """
    blob = open(path, "rb").read()
    if blob[4:8] != b"PFS ":
        return None
    dir_off = struct.unpack_from("<I", blob, 0)[0]
    n = struct.unpack_from("<I", blob, dir_off)[0]
    entries = [struct.unpack_from("<III", blob, dir_off + 4 + i * 12) for i in range(n)]
    names = None
    for crc, off, size in entries:
        if crc == eqmodels.FILENAME_CRC:
            table = eqmodels._inflate(blob, off, size)
            p, names = 4, []
            for _ in range(struct.unpack_from("<I", table, 0)[0]):
                ln = struct.unpack_from("<I", table, p)[0]
                names.append(table[p + 4 : p + 4 + ln - 1].decode("latin-1").lower())
                p += 4 + ln
            break
    if names is None:
        return None
    data = sorted((off, size) for crc, off, size in entries if crc != eqmodels.FILENAME_CRC)
    for (off, size), name in zip(data, names):
        if name == want.lower():
            return eqmodels._inflate(blob, off, size)
    return None


def counts(names):
    return dict(sorted(collections.Counter(names).items()))


def eqg_zone(zon_path, eqg_path):
    """One EQG zone, from its loose `.zon` or the copy inside its `.eqg`."""
    if zon_path.is_file():
        blob, source = zon_path.read_bytes(), zon_path.name
    else:
        blob = member(eqg_path, zon_path.name)
        if blob is None:
            return None
        source = f"{eqg_path.name}:{zon_path.name}"
    out = {"kind": "eqg", "source": source,
           "sha256": hashlib.sha256(blob).hexdigest()}
    try:
        placed = eqmodels.zon(blob)
    except (ValueError, struct.error) as e:
        out.update(unreadable=str(e), magic=blob[:4].decode("latin-1"))
        return out
    out.update(objects=len(placed), models=counts(o["model"].lower() for o in placed))
    return out


def classic_zone(s3d_path):
    blob = member(s3d_path, "objects.wld")
    out = {"kind": "classic", "source": f"{s3d_path.name}:objects.wld"}
    if blob is None:
        out.update(objects=0, models={}, sha256="")
        return out
    placed = eqmodels.actors(blob)
    out.update(
        sha256=hashlib.sha256(blob).hexdigest(),
        objects=len(placed),
        models=counts(a["actor"].upper().removesuffix("_ACTORDEF") for a in placed),
    )
    return out


def scan(game_dir):
    zones = {}
    files = {p.name.lower(): p for p in game_dir.iterdir() if p.is_file()}
    # EQG: every .zon, loose or named after an .eqg.
    stems = {n[:-4] for n in files if n.endswith(".zon")}
    stems |= {n[:-4] for n in files if n.endswith(".eqg")}
    for stem in sorted(stems):
        zon = files.get(f"{stem}.zon", game_dir / f"{stem}.zon")
        eqg = files.get(f"{stem}.eqg")
        if not zon.is_file() and eqg is None:
            continue
        try:
            z = eqg_zone(zon, eqg)
        except Exception as e:  # a broken archive is a fact, not a crash
            z = {"kind": "eqg", "source": stem, "unreadable": str(e)}
        if z is not None:
            zones[stem] = z
    # Classic: <zone>.s3d with <zone>_obj.s3d beside it.
    for name in sorted(files):
        if not name.endswith("_obj.s3d"):
            continue
        stem = name[: -len("_obj.s3d")]
        s3d = files.get(f"{stem}.s3d")
        if s3d is None or stem in zones:
            continue
        try:
            zones[stem] = classic_zone(s3d)
        except Exception as e:
            zones[stem] = {"kind": "classic", "source": s3d.name, "unreadable": str(e)}
    return zones


def diff(a_path, b_path):
    """Every zone whose placements moved, as the patch page reads it.

    `[{zone, what, before, after, models: [[model, before, after], ...]}]`,
    where `before`/`after` are object counts (None for a zone that was not
    there, or could not be read) and `models` lists only the models whose
    count moved. A zone whose file moved and whose counts did not is kept,
    with no models, because something in it still moved.
    """
    a = json.load(open(a_path))["zones"]
    b = json.load(open(b_path))["zones"]
    out = []
    for stem in sorted(set(a) | set(b)):
        za, zb = a.get(stem), b.get(stem)
        if za and zb and za.get("sha256") == zb.get("sha256"):
            continue
        ma = (za or {}).get("models", {})
        mb = (zb or {}).get("models", {})
        out.append({
            "zone": stem,
            "what": "added" if za is None else "removed" if zb is None else "changed",
            "before": (za or {}).get("objects"),
            "after": (zb or {}).get("objects"),
            "models": [[m, ma.get(m, 0), mb.get(m, 0)]
                       for m in sorted(set(ma) | set(mb)) if ma.get(m, 0) != mb.get(m, 0)],
        })
    return out


def show(zones):
    for z in zones:
        mark = {"added": "+", "removed": "-", "changed": "~"}[z["what"]]
        print(f"{mark} {z['zone']}: {z['before']} -> {z['after']} objects")
        for m, x, y in z["models"]:
            print(f"    {m:40} {x:6} -> {y}")
        if z["what"] == "changed" and not z["models"]:
            print("    same models and counts; placements moved")


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--game-dir")
    ap.add_argument("--out")
    ap.add_argument("--diff", nargs=2, metavar=("A", "B"))
    ap.add_argument("--json", metavar="OUT",
                    help="with --diff: also write the changes here, for the "
                         "patch page (assets/patch-media/<label>/zone-objects.json)")
    args = ap.parse_args()
    if args.diff:
        zones = diff(*args.diff)
        show(zones)
        if args.json:
            json.dump({"zones": zones}, open(args.json, "w"), indent=1)
        return
    if not args.game_dir or not args.out:
        sys.exit("zone-objects: --game-dir and --out, or --diff A B")
    zones = scan(pathlib.Path(args.game_dir))
    json.dump({"zones": zones}, open(args.out, "w"), indent=1, sort_keys=True)
    readable = [z for z in zones.values() if "unreadable" not in z]
    print(f"{len(zones)} zones, {len(zones) - len(readable)} unreadable, "
          f"{sum(z['objects'] for z in readable):,} objects placed -> {args.out}")


if __name__ == "__main__":
    main()
