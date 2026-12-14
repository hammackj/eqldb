#!/usr/bin/env python3
"""Say which images a patch changed, and keep a before and after of each.

A snapshot fingerprints every image the client ships and keeps none of them:
the loose ones alone are 550 MB, and the textures inside the zone and model
archives are most of the 11 GB install. So the fingerprints can say that
`Spells63.tga` moved and cannot show what it looked like before.

The before side has to be copied out ahead of the patch, which is the step
this depends on:

    rsync every loose image and every .s3d/.eqg/.zon to
    $EQL_PREPATCH_DIR/<label>/ before the patcher runs (tools/prepatch.py)

and this compares that copy with the patched install, at two resolutions.

  * **Loose images**: every image file whose sha256 differs between the two
    snapshots' manifests. A file shipped in several skins is reported once
    per distinct (before, after) pair, with every path that carried it.
  * **Textures inside archives**: every `.s3d`/`.eqg` whose fingerprint
    moved is opened on both sides and compared entry by entry. An image entry
    that was added, removed or changed is listed.

Each changed image is written as PNG, before and after, to `--out` (the
patch's `assets/patch-media/<label>/`), beside an `images.json` that names
them, and its groups are merged into that directory's `media.json` so the
patch page shows them. An added image has no before and a removed one no
after. A sheet is written as its changed icons, each cut out at 3x.

# Icon sheets

A spell or item icon sheet is a 6x6 grid of 40x40 icons, and a change to one
is a change to some of its icons, which is what a reader wants named. The
cells are compared and reported as icon numbers. The two families number
differently, and the arithmetic is the one `extract-spell-icons.py` and
`extract-item-icons.py` verified against the client:

  * `SpellsNN.tga` and `gemiconsNN.tga` fill left to right from 0:
    icon = (NN - 1) * 36 + row * 6 + column.
  * `dragitemNN.dds` fills top to bottom from 500:
    icon = 500 + (NN - 1) * 36 + column * 6 + row.

A cell that was empty before is `added`; one that is empty after is
`removed`; otherwise `changed`. Empty means fully transparent or all black,
which is how the client leaves an unused slot.

Decoding goes through ImageMagick, as `render-model.py` does: the client's
DDS are BC-compressed and nothing else here reads them.

Usage:
    tools/image-diff.py --old ~/eql-prepatch/2026-11-04-pre-patch \\
        --new "/path/to/EverQuest Legends" \\
        --pre snapshots/everquest-legends/2026-11-04-pre-patch \\
        --post snapshots/everquest-legends/2026-11-04-post-patch \\
        --out assets/patch-media/2026-11-04-post-patch
"""
import argparse
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile

import numpy as np

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import eqmodels  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent

IMAGE_EXT = (".dds", ".tga", ".bmp", ".png", ".jpg", ".jpeg", ".gif")
ARCHIVE_EXT = (".s3d", ".eqg")
ICON, PER_ROW = 40, 6
SHEETS = [
    (re.compile(r"^spells(\d+)\.tga$", re.I), "spell", 0, "rows"),
    (re.compile(r"^gemicons(\d+)\.tga$", re.I), "gem", 0, "rows"),
    (re.compile(r"^dragitem(\d+)\.dds$", re.I), "item", 500, "columns"),
]


# A zone's own archives: the zone, its objects and its lights, by the zone's
# short name. `_chr` archives are its creatures and stay.
ZONE_ARCHIVE = re.compile(r"^(?!.*_chr)([a-z0-9]+?)(?:_2)?(?:_obj\d*|_lit)?\.(?:s3d|eqg)$")

# Texture-only armor sets: `global17_amr.s3d` is set 17 for every race.
ARMOR_SET = re.compile(r"^global\d+_amr\.s3d$")


def rendered_archives(label):
    """The archives `render-patch-media.py` draws for this patch, lower-cased,
    and the ones its `TEXTURES_WITHHELD` keeps off the page undrawn.

    Read from its table rather than repeated here, so a subject added there
    takes its textures off the page without a second edit.
    """
    import importlib.util
    spec = importlib.util.spec_from_file_location(
        "render_patch_media", pathlib.Path(__file__).with_name("render-patch-media.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    drawn = {a.lower() for _g, items in mod.PATCHES.get(label, [])
             for *_x, a, _e in items}
    return drawn | {a.lower() for a in getattr(mod, "TEXTURES_WITHHELD", {}).get(label, ())}


def manifest(snapshot):
    return {e["path"]: e["sha256"]
            for e in json.load(open(pathlib.Path(snapshot) / "manifest.json"))["files"]}


def decode(raw, name):
    """`raw` as an RGBA array, or None when ImageMagick cannot read it.

    A `.bmp` inside an archive is sometimes a DDS (see `render-model.texture`),
    so the bytes go to ImageMagick unnamed and it decides.
    """
    with tempfile.TemporaryDirectory() as td:
        src = os.path.join(td, "in" + pathlib.Path(name).suffix.lower())
        if raw[:4] == b"DDS ":
            src = os.path.join(td, "in.dds")
        open(src, "wb").write(raw)
        try:
            size = subprocess.run(["magick", "identify", "-format", "%w %h\n", src],
                                  check=True, capture_output=True, text=True).stdout
            w, h = map(int, size.split("\n")[0].split())
            px = subprocess.run(["magick", src + "[0]", "-depth", "8", "rgba:-"],
                                check=True, capture_output=True).stdout
        except (subprocess.CalledProcessError, FileNotFoundError, ValueError):
            return None
    return np.frombuffer(px, np.uint8)[: w * h * 4].reshape(h, w, 4)


def write_png(rgba, path):
    path.parent.mkdir(parents=True, exist_ok=True)
    h, w, _ = rgba.shape
    # -strip drops the time chunks, so a rerun over the same picture writes
    # the same bytes and git sees no change.
    subprocess.run(["magick", "-size", f"{w}x{h}", "-depth", "8", "rgba:-", "-strip",
                    str(path)],
                   input=rgba.tobytes(), check=True)


def empty(cell):
    return (cell[:, :, 3] == 0).all() or (cell[:, :, :3] == 0).all()


def icon_cells(name, before, after):
    """Which icons of a sheet moved, or None when `name` is not a sheet."""
    for pat, family, base, order in SHEETS:
        m = pat.match(name)
        if m:
            break
    else:
        return None
    sheet = int(m.group(1))
    out = []
    for slot in range(PER_ROW * PER_ROW):
        r, c = (slot // PER_ROW, slot % PER_ROW) if order == "rows" else \
               (slot % PER_ROW, slot // PER_ROW)
        box = (slice(r * ICON, (r + 1) * ICON), slice(c * ICON, (c + 1) * ICON))
        a = before[box] if before is not None else None
        b = after[box] if after is not None else None
        if a is not None and b is not None and np.array_equal(a, b):
            continue
        ea = a is None or empty(a)
        eb = b is None or empty(b)
        if ea and eb:
            continue
        what = "added" if ea else "removed" if eb else "changed"
        out.append({"icon": base + (sheet - 1) * PER_ROW * PER_ROW + slot,
                    "sheet": sheet, "row": r, "column": c, "what": what})
    return {"family": family, "cells": out}


def slug(s):
    """A file stem the patch page will serve: lowercase, digits and hyphens.

    `media_name` in eqldb-web refuses anything else, and refuses it by
    leaving the picture off the page rather than by failing, so a name with
    a dot in it would simply not be there.
    """
    return re.sub(r"-+", "-", re.sub(r"[^a-z0-9]+", "-", s.lower())).strip("-")[:64].strip("-")


def write_cell(img, cell, path):
    """One icon cut out of its sheet, at 3x with hard pixel edges."""
    r, c = cell["row"], cell["column"]
    box = img[r * ICON:(r + 1) * ICON, c * ICON:(c + 1) * ICON]
    big = box.repeat(3, axis=0).repeat(3, axis=1)
    write_png(np.ascontiguousarray(big), path)


def record(out_dir, key, name, old_raw, new_raw):
    """Decode both sides, write the PNGs, and describe the change.

    A sheet is written as its icons, not as itself: a reader wants the five
    new icons, not a 256x256 grid with five of its cells different.
    """
    before = decode(old_raw, name) if old_raw is not None else None
    after = decode(new_raw, name) if new_raw is not None else None
    entry = {"what": "added" if old_raw is None else "removed" if new_raw is None else "changed"}
    if (old_raw is not None and before is None) or (new_raw is not None and after is None):
        entry["undecodable"] = True
    cells = icon_cells(pathlib.Path(name).name, before, after)
    if cells is not None:
        for cell in cells["cells"]:
            stem = f"{cells['family']}-icon-{cell['icon']}"
            for side, img in (("before", before), ("after", after)):
                if img is None or cell["what"] == ("added" if side == "before" else "removed"):
                    continue
                r, c = cell["row"], cell["column"]
                px = np.ascontiguousarray(img[r * ICON:(r + 1) * ICON, c * ICON:(c + 1) * ICON])
                # The skins do not always agree on an icon's pixels -- on
                # 4 Nov default_modern drew all five new ones differently --
                # so the name carries a short hash of them, and two skins
                # share a file exactly when they share the picture.
                h = hashlib.sha256(px.tobytes()).hexdigest()[:8]
                f = f"{stem}-{side}-{h}.png" if cell["what"] == "changed" else f"{stem}-{h}.png"
                write_cell(img, cell, out_dir / f)
                cell[side] = f
        entry["icons"] = cells
        return entry
    for side, img in (("before", before), ("after", after)):
        if img is not None:
            f = f"{slug(key)}-{side}.png" if entry["what"] == "changed" else f"{slug(key)}.png"
            write_png(img, out_dir / f)
            entry[side] = f
            entry[f"{side}_size"] = [img.shape[1], img.shape[0]]
    return entry


SKINS = re.compile(r"^(uifiles/[^/]+|Textures/[^/]+)/", re.I)


def icon_names(path):
    """{spell icon: what it is}, for the icons `assets/artes.json` places.

    The hotbar buttons of the stances, invocations and artes use spell icons
    that no spell does, so without this a new one is only a number.
    """
    try:
        entries = json.load(open(path))["entries"]
    except (OSError, ValueError, KeyError):
        return {}
    out = {}
    for e in entries:
        if e.get("icon") is not None:
            name = e["name"]
            out[e["icon"]] = name if name.lower().endswith(e["kind"]) else f"{name} {e['kind']}"
    return out


def groups(report, names=None):
    """The patch page's media groups for what this found.

    Icons first, one group a family, then one group a source of textures.
    An icon that changed in only some skins says which, because a skin is
    the reader's choice and the others will not see it.
    """
    out = []
    every_skin = {p for e in report["loose"] if "icons" in e for p in e["paths"]}
    icons = {}
    for e in report["loose"]:
        fam = e.get("icons", {}).get("family")
        for cell in e.get("icons", {}).get("cells", []):
            key = (cell["icon"], cell["what"], cell.get("before"), cell.get("after"))
            icons.setdefault(fam, {}).setdefault(key, [cell, set()])[1].update(e["paths"])
    for fam, cells in icons.items():
        items = []
        for (_icon, what, _b, _a), (cell, paths) in sorted(cells.items(), key=lambda kv: kv[0][:2]):
            skins = sorted({(SKINS.match(p).group(1) if SKINS.match(p) else p).split("/")[-1]
                            for p in paths})
            only = "" if paths >= every_skin else " (" + ", ".join(skins) + ")"
            title = f"Icon {cell['icon']}"
            if fam == "spell" and cell["icon"] in (names or {}):
                title += f": {names[cell['icon']]}"
            if what == "changed":
                items.append({"file": cell["before"], "title": title, "note": "before" + only})
                items.append({"file": cell["after"], "title": title, "note": "after" + only})
            else:
                items.append({"file": cell.get("after") or cell.get("before"), "title": title,
                              "note": ("new" if what == "added" else "removed") + only})
        out.append({"title": f"New and changed {fam} icons", "source": "image-diff", "items": items})

    def items_for(e, title):
        if e["what"] == "changed":
            return [{"file": e["before"], "title": title, "note": "before"},
                    {"file": e["after"], "title": title, "note": "after"}]
        f = e.get("after") or e.get("before")
        return [{"file": f, "title": title, "note": "new" if e["what"] == "added" else "removed"}] if f else []

    loose = [i for e in report["loose"] if "icons" not in e
             for i in items_for(e, pathlib.Path(e["paths"][0]).name)]
    if loose:
        out.append({"title": "Images", "source": "image-diff", "items": loose})
    by_archive = {}
    for e in report["textures"]:
        by_archive.setdefault(e["archive"], []).extend(items_for(e, e["name"]))
    for rel, items in by_archive.items():
        if items:
            out.append({"title": f"Textures in {rel}", "source": "image-diff", "items": items})
    return out


def write_media(out_dir, new_groups):
    """Merge into `media.json`, replacing only the groups this wrote before.

    `render-patch-media.py` writes the same file for the model renders, and a
    rerun of either must not take the other's groups away.
    """
    path = out_dir / "media.json"
    old = json.load(open(path))["groups"] if path.is_file() else []
    kept = [g for g in old if g.get("source") != "image-diff"]
    json.dump({"groups": kept + new_groups}, open(path, "w"), indent=1)


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--old", help="the pre-patch copy")
    ap.add_argument("--new", help="the patched install")
    ap.add_argument("--pre", help="pre-patch snapshot directory")
    ap.add_argument("--post", help="post-patch snapshot directory")
    ap.add_argument("--out", required=True,
                    help="the patch's media directory, assets/patch-media/<label>")
    ap.add_argument("--artes", default=str(ROOT / "assets/artes.json"),
                    help="names the spell icons the stance buttons use")
    ap.add_argument("--regroup", action="store_true",
                    help="rebuild media.json from the images.json already in --out, "
                         "without the pre-patch copy")
    args = ap.parse_args()
    out_dir = pathlib.Path(args.out)
    names = icon_names(args.artes)
    if args.regroup:
        write_media(out_dir, groups(json.load(open(out_dir / "images.json")), names))
        print(f"-> {out_dir}/media.json")
        return
    if not (args.old and args.new and args.pre and args.post):
        ap.error("--old, --new, --pre and --post, or --regroup")
    old, new = pathlib.Path(args.old), pathlib.Path(args.new)
    out_dir.mkdir(parents=True, exist_ok=True)
    pre, post = manifest(args.pre), manifest(args.post)
    moved = sorted(p for p in set(pre) | set(post) if pre.get(p) != post.get(p))
    # The 17 Nov 2026 patch shipped a second copy of the whole game under
    # `client/`: 11,828 files, every archive byte-identical to the one at the
    # top level, and the game still runs from the top level. A file there that
    # matches its top-level twin in the same snapshot is a mirror, not new art,
    # and reading the mirror would report 2,262 unchanged archives as added.
    mirrors = [p for p in moved if p.startswith("client/") and p not in pre
               and post.get(p) == post.get(p[len("client/"):])]
    if mirrors:
        print(f"image-diff: {len(mirrors)} file(s) under client/ match their "
              f"top-level twin and are skipped", file=sys.stderr)
        skip = set(mirrors)
        moved = [p for p in moved if p not in skip]

    loose, textures, armor, zone_skipped, render_skipped = {}, [], [], [], []
    rendered = rendered_archives(out_dir.name)
    zfile = pathlib.Path(args.post) / "zone-objects.json"
    zones = set(json.load(open(zfile))["zones"]) if zfile.is_file() else set()
    for rel in moved:
        low = rel.lower()
        if not low.endswith(IMAGE_EXT + ARCHIVE_EXT):
            continue
        if low in rendered:
            # Drawn whole by render-patch-media; its textures again would
            # only repeat the picture and weigh down the page (hammackj,
            # 1 Dec 2026).
            render_skipped.append(rel)
            continue
        zm = ZONE_ARCHIVE.match(low)
        if zm and zm[1] in zones:
            # A zone's textures are its floors and walls, hundreds a zone;
            # the page shows the zone rendered instead (hammackj, 1 Dec 2026).
            zone_skipped.append(rel)
            continue
        if ARMOR_SET.match(low):
            # An armor set is ~290 flat body-part textures a race, which say
            # little on a page; render-patch-media draws the set on each race
            # instead (hammackj, 1 Dec 2026).
            armor.append(rel)
            continue
        o, n = old / rel, new / rel
        if rel in pre and not o.is_file():
            sys.exit(f"image-diff: {rel} changed but {o} is not in the pre-patch copy")
        if low.endswith(IMAGE_EXT):
            # One entry per distinct (before, after): the skins share files.
            loose.setdefault((pre.get(rel), post.get(rel)), []).append(rel)
            continue
        a = {k.lower(): v for k, v in eqmodels.archive(o).items()} if rel in pre else {}
        b = {k.lower(): v for k, v in eqmodels.archive(n).items()} if rel in post else {}
        for name in sorted(set(a) | set(b)):
            if name.endswith(IMAGE_EXT) and a.get(name) != b.get(name):
                textures.append((rel, name, a.get(name), b.get(name)))

    report = {"loose": [], "textures": []}
    for paths in sorted(loose.values()):
        rel = paths[0]
        o = (old / rel).read_bytes() if rel in pre else None
        n = (new / rel).read_bytes() if rel in post else None
        e = record(out_dir, rel, rel, o, n)
        e["paths"] = paths
        report["loose"].append(e)
    for rel, name, o, n in textures:
        e = record(out_dir, f"{pathlib.Path(rel).stem}-{name}", name, o, n)
        e.update(archive=rel, name=name)
        report["textures"].append(e)

    json.dump(report, open(out_dir / "images.json", "w"), indent=1)
    write_media(out_dir, groups(report, names))
    for e in report["loose"]:
        print(f"{e['what']:8} {', '.join(e['paths'])}")
        for c in e.get("icons", {}).get("cells", []):
            print(f"           {e['icons']['family']} icon {c['icon']}: {c['what']}")
    by_archive = {}
    for e in report["textures"]:
        by_archive.setdefault(e["archive"], []).append(e)
    for rel, es in by_archive.items():
        counts = {w: sum(e["what"] == w for e in es) for w in ("added", "changed", "removed")}
        print(f"{rel}: " + ", ".join(f"{v} {k}" for k, v in counts.items() if v))
        for e in es:
            print(f"           {e['what']:8} {e['name']}" + ("  (undecodable)" if e.get("undecodable") else ""))
    if render_skipped:
        print(f"{len(render_skipped)} archive(s) rendered by render-patch-media.py, "
              f"textures not drawn: {', '.join(render_skipped)}")
    if zone_skipped:
        print(f"{len(zone_skipped)} zone archive(s) not drawn as textures: "
              f"{', '.join(zone_skipped)}")
    if armor:
        print(f"{len(armor)} armor-set archive(s) not drawn as textures, rendered on the "
              f"races by render-patch-media.py instead: {', '.join(armor)}")
    print(f"-> {out_dir}/images.json, media.json")


if __name__ == "__main__":
    main()
