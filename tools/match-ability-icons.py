#!/usr/bin/env python3
"""Read each ability's icon off its own Actions-window tooltip screenshot.

The abilities page has never had an icon. `assets/abilities.json` carries 43
abilities with names, classes, reuse and description, and no art, because
nothing in the client maps an ability to an icon number: `extract-ability-text`
recovers the tooltip *strings* from `eqgame.exe` and stops there.

The screenshots have the answer, the same way they had it for items. The
Actions window draws the ability's icon on its tooltip, and 44 of those windows
are on disk as crops from the ability pass, each already named for the ability
it shows. So the mapping can be observed: cut the icon out, find which sheet
icon it is.

# Why the tooltip's icon and not the Button column's

The window lists every ability with its art in a Button column, which looks
like the easier source and is not: those buttons have the ability's *name
printed across them*. Matching art with text baked into it is how the item
matcher first read a burned-out lightstone as a lit one. The tooltip draws the
same art clean.

# Finding it in the crop

Two steps, because neither alone works. Searching the crop for its most
colourful square finds the Button column, which is the thing to avoid. So the
search is anchored on the tooltip's title -- the ability name, in the same
green an item window uses for a usable item, and the only green text below the
column headers -- and then looks in a small window left of and below it, with
tooltip panel required on the icon's left and above. That last test is what
stops the window sliding onto the title text, which scores well on colour.

# What is compared

Nothing new: `sheets`, `normed` and `resample` are imported from
`match-item-icons.py` rather than reimplemented, so an ability icon and an item
icon are decided by the same arithmetic on the same atlases -- composited onto
black, mean and spread divided out, colour for the pass that decides.

# The skin has to be the one the player is running

Ability art is in the **spells** atlases, not the item ones, and specifically in
their first seven sheets -- and those are among the nine of sixty-three that
differ between the `default` and `default_modern` skins. `eqclient.ini` says
`UISkin=default_modern`, so that is what the screenshots show.

Matched against `default`, which is what `extract-spell-icons.py` takes by
default and what `assets/spells/` holds, the abilities whose art sits on an
identical sheet score 0.99 and the rest score 0.6-0.8 and are refused. Against
`default_modern` the same abilities go to 0.97-0.98: Mend 0.696 -> 0.983,
Disband 0.618 -> 0.982, Melee 0.623 -> 0.969, each landing on a low icon number
on one of the sheets that differ. That is the whole of the difference, and it is
why this points at `assets/spells-modern/` rather than `assets/spells/`.

Worth knowing beyond this tool: the site's **spell** icons are extracted from
`default` too, so any spell whose icon is on sheets 1-7, 18 or 63 is being shown
in a skin the player is not using. Not changed here -- flagged.
"""
import argparse, importlib.util, json, os, pathlib, re, sys

import numpy as np

HERE = pathlib.Path(__file__).resolve().parent


def _item_matcher():
    """Import the item matcher despite the hyphens in its filename."""
    spec = importlib.util.spec_from_file_location(
        "match_item_icons", HERE / "match-item-icons.py")
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


M = _item_matcher()
PX = M.PX
SIDE, PAD, HDR = 36, 7, 100


def spell_family(dirpath):
    """Icons from a spells/gems atlas family, composited onto black.

    A different grid convention from the item sheets and worth stating rather
    than assuming: items number from 500 and fill each sheet column-major,
    these number from 0 and fill row-major. Same 6x6 of 40x40 either way.
    """
    tiles, nums = [], []
    for p in sorted(pathlib.Path(dirpath).glob("[0-9]*.png")):
        a = M.rgba(p)
        if a is None:
            continue
        n = int(p.stem)
        for slot in range(36):
            y, x = (slot // 6) * PX, (slot % 6) * PX
            if y + PX > a.shape[0] or x + PX > a.shape[1]:
                continue
            t = a[y:y + PX, x:x + PX].astype(np.float32)
            tiles.append(t[:, :, :3] * (t[:, :, 3:4] / 255.0))
            nums.append((n - 1) * 36 + slot)
    return np.stack(tiles), np.array(nums)


def _dark(a):
    mx, mn = a.max(2), a.min(2)
    return (mx < 52) & ((mx - mn) < 18)


def _bands(mask, min_px):
    per = mask.sum(1)
    out, y, H = [], 0, len(per)
    while y < H:
        if per[y] >= min_px:
            y0 = y
            while y < H and per[y] >= min_px:
                y += 1
            out.append((y0, y - 1))
        y += 1
    return out


def _xruns(mask, y0, y1, gap=14, min_w=10):
    xs = np.where(mask[y0:y1 + 1].any(0))[0]
    if len(xs) == 0:
        return []
    out, s, prev = [], xs[0], xs[0]
    for x in xs[1:]:
        if x - prev > gap:
            if prev - s >= min_w:
                out.append((int(s), int(prev)))
            s = x
        prev = x
    if prev - s >= min_w:
        out.append((int(s), int(prev)))
    return out


def title(a):
    """Top-left of the tooltip's ability name, or None."""
    r, g, b = a[:, :, 0], a[:, :, 1], a[:, :, 2]
    green = (g > 140) & (r < 120) & (b < 120)
    green[:HDR, :] = False
    for y0, y1 in _bands(green, min_px=5):
        xr = _xruns(green, y0, y1)
        if xr:
            return xr[0][0], y0
    return None


def icon_box(a):
    t = title(a)
    if t is None:
        return None
    tx, ty = t
    best = None
    for y in range(max(PAD, ty - 14), ty + 20):
        for x in range(max(PAD, tx - 72), tx - 26):
            blk = a[y:y + SIDE, x:x + SIDE]
            if blk.shape[:2] != (SIDE, SIDE):
                continue
            if _dark(a[y:y + SIDE, x - PAD:x]).mean() < 0.9:
                continue
            if _dark(a[y - PAD:y, x:x + SIDE]).mean() < 0.9:
                continue
            c = SIDE // 4
            if _dark(blk[c:SIDE - c, c:SIDE - c]).mean() > 0.55:
                continue
            score = float(blk.reshape(-1, 3).std(0).mean())
            if best is None or score > best[0]:
                best = (score, x, y)
    return None if best is None else (best[1], best[2])


def best_icon(colour, x0, y0, fine, nums):
    """The sheet icon this tooltip is showing, and how clear the call was.

    The position is known to a pixel or two, so only the scale is really
    searched: the client draws the icon a little smaller than the sheet stores
    it and the exact figure is not worth assuming.
    """
    best = None
    # icon_box puts the search within a few pixels, and the sweep from there
    # is what turns a 0.74 into a 0.99: the client draws the icon a little
    # larger than the sheet stores it and a two-pixel misalignment costs more
    # than the difference between two different icons. Affordable here only
    # because the spells family is 2,268 icons rather than the items' 13,644.
    for s in range(30, 45):
        for dy in range(-4, 5):
            for dx in range(-4, 5):
                y, x = y0 + dy, x0 + dx
                if y < 0 or x < 0 or y + s > colour.shape[0] or x + s > colour.shape[1]:
                    continue
                t = M.resample(colour[y:y + s, x:x + s], PX).reshape(-1)
                sd = t.std()
                if sd < 4:
                    continue
                tz = (t - t.mean()) / (sd + 1e-6)
                sc = fine @ tz / len(tz)
                order = np.argsort(sc)[::-1]
                # The runner-up is the runner-up, whatever it looks like.
                #
                # This was once written to skip a runner-up drawing the same
                # art as the winner, on the theory that `default_modern`
                # duplicates icons and `--min-gap` was reading a duplicate as
                # an ambiguity. Measured: the atlas has 2,268 slots and 2,258
                # distinct pictures, six groups over sixteen slots, and *none*
                # of them is any ability's icon. The four small gaps it was
                # meant to recover are not duplicates at all --
                #
                #   empower   2253 vs  846   sheet-to-sheet 0.996
                #   inversion 2257 vs  495                 0.980
                #   who         93 vs   88                 0.976
                #   bash        98 vs  607                 0.824
                #
                # -- and no threshold separates them, because `who`'s
                # runner-up is the same eye in a different colour at 0.976,
                # between `inversion`'s genuine variant and `bash`'s entirely
                # different picture. A rule cannot tell those apart. Looking
                # can, and did: all four winners are right.
                top, second = float(sc[order[0]]), float(sc[order[1]])
                if best is None or top > best[0]:
                    best = (top, top - second, int(nums[order[0]]), x, y, s)
    return best


def main():
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--crops", default=str(pathlib.Path.home() /
                                           "Pictures/eql-items/ability_crops"))
    ap.add_argument("--sheets",
                    default="assets/spells-modern/spells",
                    help="icon family to match against")
    ap.add_argument("--out", default="assets/ability-icons.json")
    ap.add_argument("--min-score", type=float, default=0.80)
    ap.add_argument("--min-gap", type=float, default=0.04)
    ap.add_argument("--limit", type=int, default=0)
    args = ap.parse_args()

    sheets = pathlib.Path(args.sheets)
    tiles, nums = (M.sheets(sheets) if (sheets / 'index.json').exists()
                   else spell_family(sheets))
    fine = M.normed(tiles)
    print(f"{len(tiles)} sheet icons from {sheets}")

    crops = sorted(pathlib.Path(args.crops).glob("eql_ability_*.png"))
    if args.limit:
        crops = crops[:args.limit]

    picked, refused, nofind = {}, [], []
    for p in crops:
        name = p.stem[len("eql_ability_"):]
        a = M.rgba(p)
        if a is None:
            continue
        colour = a[:, :, :3].astype(np.float32)
        box = icon_box(colour.astype(int))
        if box is None:
            nofind.append(name)
            continue
        r = best_icon(colour, box[0], box[1], fine, nums)
        if r is None:
            nofind.append(name)
            continue
        score, gap, icon, x, y, s = r
        rec = {"icon": icon, "score": round(score, 4), "gap": round(gap, 4),
               "crop": p.name, "box": [x, y, s]}
        if score < args.min_score or gap < args.min_gap:
            refused.append((name, rec))
            continue
        # Two crops of one ability are two readings; they must agree.
        if name.rstrip("_23456789") in picked and picked[name.rstrip("_23456789")]["icon"] != icon:
            print(f"  DISAGREE {name}: {icon} against "
                  f"{picked[name.rstrip('_23456789')]['icon']}")
        picked.setdefault(name.rstrip("_23456789"), rec)

    out = {"note": ("Ability icon numbers read off the Actions window's own tooltips, "
                    "one crop per ability, matched against the client's dragitem sheets "
                    "by the same comparison match-item-icons.py uses. `score` is the "
                    "correlation with the winning sheet icon and `gap` how far clear of "
                    "the runner-up it finished."),
            "source": "tools/match-ability-icons.py",
            "sheets": str(sheets),
            "abilities": picked,
            "refused": {n: r for n, r in refused}}
    pathlib.Path(args.out).write_text(json.dumps(out, indent=1) + "\n")
    print(f"\nmatched {len(picked)} | refused {len(refused)} | icon not found {len(nofind)}")
    if refused:
        print("  refused:", ", ".join(f"{n} ({r['score']:.2f}/{r['gap']:.3f})"
                                      for n, r in refused))
    if nofind:
        print("  no icon located:", ", ".join(nofind))
    print(f"wrote {args.out}")


if __name__ == "__main__":
    sys.exit(main())
