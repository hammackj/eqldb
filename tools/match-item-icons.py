#!/usr/bin/env python3
"""Read each item's icon off its own tooltip screenshot.

An item names its icon with a number, and the number used to come from the
community item catalogue. `985e31e` removed that catalogue because its
*stats* were live EverQuest's rather than this game's, and the icon column
went with it — so every item page and every character profile has rendered
without an icon since.

Nothing replaced it because there is nothing to replace it with: no client
file this project reads maps an item to an icon, and an inventory dump gives
the game's item id, which is a different number.

# The screenshots already have the answer

The item window draws the icon, and 825 of those windows are on disk as crops
from the tooltip passes. The client's own icon sheets are on disk too, 13,644
icons across 380 atlases. So the mapping can be *observed* rather than
borrowed: cut the icon out of the screenshot, find which sheet icon it is.

That makes this the same kind of evidence as the tooltip readings beside it —
taken from this game, checkable against the pixels it came from — rather than
another game's catalogue believed because it agreed the first eighty-three
times.

# Why it is a search and not a crop

The icon is not at a fixed place. The item window is resized between capture
sessions and its layout moves with it: 400x395, 416x335, 640x800 and a dozen
other shapes are all in the set, and a fixed offset that scores 0.98 on one
scores 0.34 on another. The client also draws the icon larger than the sheet
stores it, so the size is unknown as well as the position.

So each screenshot is searched over position and scale, and the winner is the
sheet icon with the best correlation. Two stages, because the naive version is
three hours: a coarse pass at 10x10 over every offset, then a full 40x40
comparison of the handful of offsets that looked promising.

# What is compared

The sheet icons carry alpha and the screenshot does not, so the icon is
composited onto black — which is what the client does to draw it — and both
sides have their mean and spread divided out before comparison. That last part
matters: the window dims or brightens the icon depending on the item's state,
and a comparison that cares about absolute brightness reads a dimmed candle as
a different item.

**In colour, for the pass that decides.** The first version compared greyscale
throughout and was wrong in a way that looked right: it matched a Burned Out
Lightstone to a lit one and a brown Backpack to an orange bag, because the
client's art reuses a silhouette across a family and separates the members by
hue. Shape alone cannot tell those apart and scored them 0.88 and 0.92. The
coarse pass stays greyscale because it only has to shortlist positions.

# Two photographs that agree

A single crop is refused below `--min-score` or `--min-gap`, and that is right:
a wrong icon is worse than none. But an item photographed twice is two
independent readings, and two readings landing on the same icon is a
different kind of evidence from one reading landing on it confidently.

Barbarian Spiritist`s Hammer is the case that found this. Three crops, all
naming icon 581: the Exaltation at 0.907 and accepted, the +4 at 0.797 and
the base at 0.793, both refused for being a hair under 0.80. The item ended
up with no icon while a different item sharing its name stem had one.

So agreement is admitted separately: `--min-agree` crops of the same item,
folded across grade, naming one icon, each scoring at least `--agree-score`.
The score recorded is the *lowest* of them rather than an average or a sum —
corroboration says the reading is probably right, not that any one crop was
clearer than it was. The evidence names every crop, so it stays auditable.

47 items on file are in that state, several refused on the gap rather than the
score: Backpack at 0.919 and 0.921, Dagas at 0.913 across six crops.

**Agreement is about one item, so it may not be shared.** If two different
items are both admitted to one icon this way, the agreement is telling you
about the matcher rather than about either of them — and it does happen, on
cells with nothing distinctive in them. Icon 3802 is a spear on a flat orange
field, standard deviation 0.089, and ten corroborated items landed on it: a
mantle, a staff, a letter, a belt, a ring, an earring, a mask. Icon 10394 took
a ring, a necklace and a club.

So an icon claimed by more than one corroborated item admits none of them. A
confident match may still share an icon with a corroborated one — 160 spell
scrolls legitimately share 504 — because a confident match stands on its own
evidence.

# The confidence figure

A match is only worth having if it can be told from a near miss. The score is
correlation with the best rival subtracted: the candle scores 0.98 against a
0.87 runner-up, and the gap is what says it is that candle rather than any
tall thin object. Matches below `--min-score` or `--min-gap` are reported and
not emitted, because a wrong icon is worse than none — it is the site
asserting something about an item that nobody checked.

# The crops are rebuilt, not appended to

The capture side's `finalize_all.py` wipes the crop directory and writes it
again. A run started inside that window reads whatever has landed so far and
reports it as the whole set — 555 of 1,441 on one occasion — which is the
same silent-shrink shape as a daemon that was down when an export ran. So the
manifest is checked against the directory first, and a run that would read a
partial set stops before spending an hour on it.

# This file is not the whole answer, and --out overwrites

`assets/item-icons.json` accumulates three layers, in the order
`tools/refresh.sh` folds them: what this tool matched, then the icons a person
picked by eye, then the ones the client's own loot filter states. refresh.sh
never runs *this* tool -- it folds the other two into whatever is already
there. So the asset holds matches from every run this tool has ever had, and
writing to it directly replaces all of that with one run's worth.

On 2026-08-28 that was 1820 rows down to 706, and re-folding picks and the
filter came back to 1768 -- still 23 items short of where the file started,
because a crop set that has grown since the last run finds more icons claimed
by more than one item, and the contested rule refuses both claimants. Every
icon that run *gained* came from the loot filter step rather than from here.

So: match to a scratch file and merge, or be ready to fold picks and the
filter back and to check the coverage you end up with against the coverage you
had. `--out` pointing at the asset is only safe on a first build.

Usage:
    tools/match-item-icons.py [--crops DIR] [--out assets/item-icons.json]
                              [--min-score 0.80] [--min-gap 0.04] [--limit N]
"""

import argparse
import os
import multiprocessing
import collections
import json
import re
import pathlib
import subprocess
import sys
import time

import numpy as np

PX = 40


def item_name(label):
    """The item, as eqldb names it.

    The crops carry two kinds of parenthesis and only one of them is part of
    the name. `(Exaltation)` is a different item — the augment itself, which
    has its own tooltip and its own page. `(Augmented)` is a note about the
    copy that was photographed: it had something slotted at the time. Filing
    an icon under "Cloak of Flames +4 (Augmented)" keys it to an item that
    does not exist, so the note comes off and the item does not.
    """
    return re.sub(r"\s*\(Augmented\)\s*$", "", label.strip())


GRADE = re.compile(r"\s*\+\d+$")


def ungraded(label):
    """The item without its grade suffix, capitals kept.

    A grade is a copy of one item, not another item, so `Windhowl +4` and
    `Windhowl` are two photographs of the same thing — which is exactly what
    the agreement rule needs to know.
    """
    return GRADE.sub("", item_name(label)).strip()


def base(label):
    """The key two crops must share to count as photographs of one item.

    Grade off, tick folded, lower-cased. The tick matters: the client writes
    ``Barbarian Spiritist`s Hammer`` and one crop label spelled it with an
    apostrophe, which is enough to make two readings of one weapon look like
    readings of two.
    """
    return ungraded(label).replace("`", "'").lower()


def say(msg):
    print(f"match-item-icons: {msg}", file=sys.stderr)


def rgba(path):
    """A PNG as a height x width x 4 array."""
    out = subprocess.run(
        ["magick", str(path), "-depth", "8", "rgba:-"], capture_output=True
    ).stdout
    wh = subprocess.run(
        ["identify", "-format", "%w %h", str(path)], capture_output=True, text=True
    ).stdout.split()
    if len(wh) != 2:
        return None
    w, h = int(wh[0]), int(wh[1])
    if len(out) != w * h * 4:
        return None
    return np.frombuffer(out, dtype=np.uint8).reshape(h, w, 4)


def sheets(dirpath):
    """Every icon in the client's atlases, composited onto black in colour.

    Composited rather than masked because the client draws them that way and
    because it makes the comparison one matrix multiply instead of a loop over
    thirteen thousand different masks.

    Colour is kept. The first version compared greyscale and it was wrong in a
    way that looked right: shape alone matched a Burned Out Lightstone to a
    lit one and a brown Backpack to an orange bag, because the client's art
    reuses a silhouette across a whole family and distinguishes them by hue.
    """
    idx = json.load(open(dirpath / "index.json", encoding="utf-8"))
    first, per, percol = idx["first_icon"], idx["per_sheet"], idx["per_column"]
    tiles, nums = [], []
    for p in sorted(dirpath.glob("[0-9]*.png")):
        a = rgba(p)
        if a is None:
            continue
        n = int(p.stem)
        for slot in range(per):
            col, row = slot // percol, slot % percol
            x, y = col * PX, row * PX
            if y + PX > a.shape[0] or x + PX > a.shape[1]:
                continue
            t = a[y : y + PX, x : x + PX].astype(np.float32)
            tiles.append(t[:, :, :3] * (t[:, :, 3:4] / 255.0))
            nums.append(first + (n - 1) * per + slot)
    return np.stack(tiles), np.array(nums)


def normed(m):
    """Rows with their mean and spread divided out, for correlation."""
    f = m.reshape(len(m), -1).astype(np.float32)
    return (f - f.mean(1, keepdims=True)) / (f.std(1, keepdims=True) + 1e-6)


def resample(a, size):
    """Nearest-neighbour down to `size`. Good enough: the discrimination comes
    from shape and the sheets are the same resolution as the source art."""
    h, w = a.shape[:2]
    yi = (np.arange(size) * h // size).clip(0, h - 1)
    xi = (np.arange(size) * w // size).clip(0, w - 1)
    return a[yi][:, xi]


def best_icon(colour, fine, coarse, nums, coarse_px=10):
    """The sheet icon this window is showing, and how clear the call was."""
    h, w = colour.shape[:2]
    grey = colour.mean(axis=2)
    # The icon sits in the window's top-left, under the title bar. Bounded
    # generously rather than tightly: the layouts vary and a missed offset is
    # a lost item, while an extra offset is a millisecond.
    sizes = range(34, 54, 2)
    ys = range(44, min(78, h - 34), 2)
    xs = range(8, min(34, w - 34), 2)

    rough = []
    for s in sizes:
        for y in ys:
            for x in xs:
                if y + s > h or x + s > w:
                    continue
                t = resample(grey[y : y + s, x : x + s], coarse_px).reshape(-1)
                sd = t.std()
                if sd < 4:            # a flat patch of window, not an icon
                    continue
                tz = (t - t.mean()) / (sd + 1e-6)
                sc = coarse @ tz / len(tz)
                rough.append((float(sc.max()), x, y, s))
    if not rough:
        return None
    rough.sort(reverse=True)

    best = None
    for _, x, y, s in rough[:24]:
        # Colour for the decisive pass; the coarse one above stays grey
        # because it only has to shortlist positions.
        t = resample(colour[y : y + s, x : x + s], PX).reshape(-1)
        tz = (t - t.mean()) / (t.std() + 1e-6)
        sc = fine @ tz / len(tz)
        order = np.argsort(sc)[::-1]
        top, second = float(sc[order[0]]), float(sc[order[1]])
        if best is None or top > best[0]:
            best = (top, top - second, int(nums[order[0]]), x, y, s)
    return best


# Reading one crop does not depend on reading any other, and there are
# thousands of them against 13,644 sheet icons -- 3.2 seconds each, so nearly
# three hours in one process. The work is split across processes and the
# results are consumed *in the manifest's order*, so `found`, `weak` and every
# tie-break below see exactly the sequence they saw serially and the output is
# identical. --jobs 1 restores the single-process path if that is ever in
# doubt.
#
# The sheets are indexed once, before the pool is forked: at 13,644 icons the
# fine array is about 260MB, and a fork shares it copy-on-write rather than
# giving each worker its own. Nothing writes to it.
_POOL_STATE = {}


def _score_one(e):
    crops, fine, coarse, nums = (_POOL_STATE["crops"], _POOL_STATE["fine"],
                                 _POOL_STATE["coarse"], _POOL_STATE["nums"])
    p = crops / e["file"]
    if not p.exists():
        return e, None
    a = rgba(p)
    if a is None:
        return e, None
    return e, best_icon(a[:, :, :3].astype(np.float32), fine, coarse, nums)


def scored(entries, crops, fine, coarse, nums, jobs):
    """Yield (manifest entry, best_icon result) per crop, in manifest order."""
    _POOL_STATE.update(crops=crops, fine=fine, coarse=coarse, nums=nums)
    if jobs <= 1:
        for e in entries:
            yield _score_one(e)
        return
    ctx = multiprocessing.get_context("fork")
    with ctx.Pool(jobs) as pool:
        for got in pool.imap(_score_one, entries, chunksize=4):
            yield got


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("--crops", default=str(pathlib.Path.home() / "Pictures/eql-items/crops"))
    ap.add_argument("--manifest", default=None,
                    help="crop_manifest.json; defaults to the crops' parent")
    ap.add_argument("--sheets", default="assets/items")
    ap.add_argument("--out", default="assets/item-icons.json")
    ap.add_argument("--min-score", type=float, default=0.80)
    ap.add_argument("--min-gap", type=float, default=0.04)
    # See "Two photographs that agree".
    ap.add_argument("--min-agree", type=int, default=2,
                    help="how many crops of one item must name the same icon "
                         "for their agreement to stand in for a clear match")
    ap.add_argument("--agree-score", type=float, default=0.70,
                    help="the floor each of those crops must still clear")
    ap.add_argument("--allow-partial", action="store_true",
                    help="match anyway when crops named by the manifest are "
                         "missing from disk; see the header")
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--jobs", type=int, default=0,
                    help="processes to match in; 0 uses every core but two, "
                         "1 is the single-process path")
    args = ap.parse_args()

    crops = pathlib.Path(args.crops)
    man_path = pathlib.Path(args.manifest) if args.manifest else crops.parent / "crop_manifest.json"
    man = json.load(open(man_path, encoding="utf-8"))
    entries = man if isinstance(man, list) else man.get("crops", [])
    if args.limit:
        entries = entries[: args.limit]

    say(f"reading the client's sheets from {args.sheets}")
    tiles, nums = sheets(pathlib.Path(args.sheets))
    fine = normed(tiles)
    coarse = normed(np.stack([resample(t, 10).mean(axis=2) for t in tiles]))
    say(f"{len(nums)} icons indexed, {nums.min()}–{nums.max()}")

    # The crop directory is rebuilt destructively — the capture side wipes it
    # and writes it again — so a run started at the wrong moment reads a
    # fraction of it and reports a confident, small answer. That is the shape
    # of every silent-shrink bug this project has had, so it is checked before
    # an hour of work rather than noticed after.
    absent = [e["file"] for e in entries if not (crops / e["file"]).exists()]
    if absent:
        share = len(absent) / max(len(entries), 1)
        say(f"{len(absent)} of {len(entries)} crop(s) named by the manifest are "
            f"not on disk ({share:.0%})")
        if share > 0.02:
            say("    The crop directory looks mid-rebuild. It is wiped and "
                "regenerated rather than added to, so this run would match a "
                "part of it and say so as though it were the whole. Waiting "
                "for the count to stop moving and running again costs less "
                "than an hour of matching does.")
            if not args.allow_partial:
                say("    --allow-partial runs anyway, for a directory that is "
                    "genuinely incomplete rather than mid-rebuild.")
                return 1

    found, weak, missing = {}, [], 0
    t0 = time.time()
    jobs = args.jobs if args.jobs > 0 else max(1, (os.cpu_count() or 2) - 2)
    if jobs > 1:
        say(f"matching {len(entries)} crop(s) across {jobs} processes")
    for i, (e, got) in enumerate(scored(entries, crops, fine, coarse, nums, jobs), 1):
        if i % 50 == 0:
            say(f"{i}/{len(entries)}  {time.time()-t0:.0f}s")
        if not got:
            missing += 1
            continue
        score, gap, icon, x, y, s = got
        row = {
            "item": item_name(e.get("item", "")),
            "icon": icon,
            "score": round(score, 4),
            "gap": round(gap, 4),
            "crop": e["file"],
            "box": [x, y, s],
        }
        if score < args.min_score or gap < args.min_gap:
            weak.append(row)
            continue
        # One item can be photographed several times. The clearest call wins,
        # and a disagreement between two confident readings is worth saying.
        key = item_name(e.get("item", ""))
        if key in found and found[key]["icon"] != icon:
            if found[key]["score"] >= score:
                found[key].setdefault("also", []).append(row)
                continue
            row["also"] = found[key].get("also", []) + [found[key]]
        elif key in found and found[key]["score"] >= score:
            continue
        found[key] = row

    # Crops that were refused alone but agree with each other. See "Two
    # photographs that agree" — this reads only from `weak`, so nothing that
    # already matched is disturbed and no threshold is loosened.
    agreed = 0
    candidates = []
    by_item = {}
    for r in weak:
        by_item.setdefault(base(r["item"]), []).append(r)
    for key, rows in by_item.items():
        if key in {base(f["item"]) for f in found.values()}:
            continue
        votes = {}
        for r in rows:
            votes.setdefault(r["icon"], []).append(r)
        icon, group = max(votes.items(), key=lambda kv: len(kv[1]))
        if len(group) < args.min_agree:
            continue
        if min(r["score"] for r in group) < args.agree_score:
            continue
        # ...and clear of the runner-up by the same margin a single crop has
        # to clear. Agreement says two crops read the same sprite; it says
        # nothing about whether that sprite is distinguishable from the one
        # beside it. Shillelagh went in at a gap of 0.0059 and Dagas at
        # 0.0272, both under the 0.04 the single-crop path requires, and
        # Dagas landed on 4497 — a plain red square with no sprite on it,
        # so the page looked like the icon was missing rather than wrong.
        if min(r["gap"] for r in group) < args.min_gap:
            continue
        # The lowest of the agreeing readings, not an average: agreement says
        # the reading is probably right, not that any one crop was clearer
        # than it was.
        worst = min(group, key=lambda r: r["score"])
        candidates.append({
            "item": ungraded(worst["item"]),
            "icon": icon,
            "score": worst["score"],
            "gap": worst["gap"],
            "crop": ", ".join(sorted(r["crop"] for r in group)),
            "box": worst["box"],
            "agreed": len(group),
        })
    for c in candidates:
        found[c["item"]] = c
        agreed += 1

    # An icon that two unrelated items both claim tells you about the
    # matcher, not about either item.
    #
    # This used to build `contested` from `candidates` alone and apply it to
    # `candidates` alone -- so it guarded the weaker path and left the
    # stronger one open, and the stronger one produces most of the output.
    # Four items matched icon 3994 outright, every one clearing both
    # thresholds: Efreeti Magi Staff at 0.8603, Rod of the Protecting Winds
    # at 0.8590, and two staves at 0.8516. Raising the thresholds would not
    # have caught any of them, because the signal is contestedness and not
    # confidence. Found by SCREENSHOT_PROCESSING from six wrong icons
    # hammackj reported on the site.
    #
    # Two kinds of sharing are real and must survive it:
    #
    #   * An item and its own Exaltation or graded copy are one item. The
    #     game draws them the same because they *are* the same thing --
    #     Barbarian Spiritist`s Hammer and its Exaltation share icon 581.
    #     Collapsed before counting.
    #   * A sprite the game reuses across a whole class of item. Every spell
    #     scroll is icon 504: 158 of them, and no matcher failure produces
    #     158 consistent false positives on one icon.
    #
    # The second is told from confusion by how many claim it, and the data
    # is not close: after collapsing, the scroll icon has 158 and the next
    # largest group has 4. Anything between 5 and 50 draws the same line, so
    # the exact number is not load-bearing.
    GENERIC_AT = 10

    def one_item(label):
        """Grade and Exaltation off, so a thing is not two things."""
        s = re.sub(r"\s*\(Exaltation\)\s*$", "", label, flags=re.I)
        return base(s)

    claims = collections.defaultdict(set)
    where = collections.defaultdict(list)
    for key, f in found.items():
        claims[f["icon"]].add(one_item(f["item"]))
        where[f["icon"]].append(key)
    contested = {i: where[i] for i, names in claims.items()
                 if 1 < len(names) < GENERIC_AT}
    generic = {i: where[i] for i, names in claims.items()
               if len(names) >= GENERIC_AT}
    if contested:
        dropped = 0
        for icon in sorted(contested):
            for k in contested[icon]:
                del found[k]
                dropped += 1
        say(f"{len(contested)} icon(s) were claimed by more than one item and "
            f"admitted for none of them -- {dropped} item(s) dropped:")
        for icon in sorted(contested):
            names = sorted(contested[icon])
            say(f"    {icon}: {', '.join(names[:5])}"
                + (f" and {len(names) - 5} more" if len(names) > 5 else ""))
    if generic:
        say(f"{len(generic)} icon(s) are shared by {GENERIC_AT} or more items and "
            f"kept as art the game reuses rather than a match to doubt:")
        for icon in sorted(generic):
            say(f"    {icon}: {len(generic[icon])} items")

    weak = [r for r in weak if base(r["item"]) not in
            {base(f["item"]) for f in found.values() if f.get("agreed")}]

    say(f"{len(found)} item(s) matched ({agreed} by agreement between crops), "
        f"{len(weak)} too weak to call, {missing} crop(s) unreadable — "
        f"{time.time()-t0:.0f}s")
    disagreed = [r for r in found.values() if r.get("also")]
    if disagreed:
        say(f"{len(disagreed)} item(s) had two confident readings that disagree:")
        for r in disagreed[:10]:
            others = ", ".join(f"{a['icon']} ({a['score']})" for a in r["also"])
            say(f"    {r['item']}: kept {r['icon']} ({r['score']}), also read {others}")

    out = {
        "note": "Item icon numbers read off the client's own item window. Each "
                "was matched against the client's icon sheets by correlation; "
                "`score` is that correlation and `gap` is how far clear of the "
                "runner-up it was. Produced by tools/match-item-icons.py.",
        "min_score": args.min_score,
        "min_gap": args.min_gap,
        "items": sorted(found.values(), key=lambda r: r["item"].lower()),
        "unmatched": sorted(weak, key=lambda r: -r["score"]),
    }
    with open(args.out, "w", encoding="utf-8") as fh:
        json.dump(out, fh, indent=1, ensure_ascii=False)
        fh.write("\n")
    say(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
