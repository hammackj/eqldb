#!/usr/bin/env python3
"""Render the creature each familiar and pet illusion uses, for its spell page.

Writes `assets/spell-models/<spell id>.png`, which the spell page shows when
the file is there. The pictures come from `tools/render-model.py`, drawn
from the installed client's own model files, with a transparent background
so they sit on whichever palette the reader has chosen.

# Where the model comes from

A pet illusion names its model outright: SPA 58, race and texture set --
Pet Illusion: Icebone Skeleton is race 802 set 2. The familiar with the same
name only names a pet, which the server defines, so it is given its
illusion's picture. Each row below carries the race and set its illusion
says, and they are **checked against the spell file before anything is
drawn**: a row pointing at the wrong spell, or a set typed wrong, stops the
run rather than putting the wrong creature on a page.

`racedata.txt` turns the race into the model tag (802 is OSK), and the
archive is where that tag lives. The set picks textures: Mummy is the zombie
model's set 1, the wrapped one, and not `zof`, which is the female zombie.

Usage:
    tools/render-spell-models.py                 every row, from eqldb.json's game_dir
    tools/render-spell-models.py --game-dir DIR
    tools/render-spell-models.py --spells build/spells.everquest-legends.json
"""

import argparse
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent

# (name, spell ids, illusion id, race, set, archive, extra render-model args)
MODELS = [
    ("Vampire Bat", [74101, 74102], 74102, 34, 1, "bat_chr.s3d", []),
    ("Spectre", [74103, 74112], 74112, 85, 0, "spe_chr.s3d", []),
    ("Zombie", [21957, 74104], 74104, 70, 0, "zom_chr.s3d", []),
    ("Mummy", [74105, 74106], 74106, 70, 1, "zom_chr.s3d", []),
    ("Skeleton", [47431, 74114], 74114, 802, 0, "osk_chr.s3d", []),
    ("Darkbone Skeleton", [74107, 74108], 74108, 802, 1, "osk_chr.s3d", []),
    ("Icebone Skeleton", [74109, 74110], 74110, 802, 2, "osk_chr.s3d", []),
    # Face-on, a cube is a green square.
    ("Gelatinous Cube", [48394, 74111], 74111, 31, 0, "cub_chr.s3d",
     ["--yaw", "125", "--pitch", "-25"]),
    ("Undead Froglok", [21509, 74113], 74113, 27, 1, "globalfroglok_chr.s3d",
     ["--model", "FRG"]),
    ("Werewolf", [74115, 74116], 74116, 14, 0, "wer_chr.s3d", []),
]

SIZE = 480


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--game-dir", default="")
    ap.add_argument("--spells", default=str(ROOT / "build/spells.everquest-legends.json"))
    ap.add_argument("-o", "--out", default=str(ROOT / "assets/spell-models"))
    args = ap.parse_args()

    game = pathlib.Path(args.game_dir or json.load(open(ROOT / "eqldb.json"))["game_dir"])
    spells = {s["id"]: s for s in json.load(open(args.spells))["spells"]}

    wrong = []
    for name, ids, illusion, race, tset, _archive, _extra in MODELS:
        s = spells.get(illusion)
        said = [(e["base"], e["base2"]) for e in (s or {}).get("effects", []) if e["spa"] == 58]
        if not s or said != [(race, tset)]:
            wrong.append(f"{name}: spell {illusion} says {said or 'nothing'}, the row says {(race, tset)}")
        for i in ids:
            if i not in spells:
                wrong.append(f"{name}: no spell {i}")
    if wrong:
        sys.exit("render-spell-models: refusing to draw:\n  " + "\n  ".join(wrong))

    out = pathlib.Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    written = 0
    with tempfile.TemporaryDirectory() as td:
        for name, ids, _illusion, _race, tset, archive, extra in MODELS:
            prefix = pathlib.Path(td) / str(ids[0])
            r = subprocess.run(
                [sys.executable, str(HERE / "render-model.py"), str(game / archive),
                 "--texture", str(tset), "--transparent", "--size", "720", "720",
                 "-o", str(prefix), *extra],
                capture_output=True, text=True)
            made = sorted(pathlib.Path(td).glob(f"{ids[0]}-*.png"))
            if r.returncode or len(made) != 1:
                sys.exit(f"render-spell-models: {name}: render-model said\n{r.stderr}")
            # Trimmed to the creature and set in a square, so a bat with its
            # wings up and a squat werewolf fill the frame the same way.
            #
            # Written once, stripped, and copied to the other ids. A patch
            # page puts spells on one tile when their pictures are the same
            # bytes, and ImageMagick stamps each PNG with the second it was
            # written: two writes of one render that straddled a second gave
            # the Mummy two tiles.
            first = out / f"{ids[0]}.png"
            subprocess.run(
                ["magick", str(made[0]), "-trim", "+repage",
                 "-resize", f"{SIZE - 32}x{SIZE - 32}", "-background", "none",
                 "-gravity", "center", "-extent", f"{SIZE}x{SIZE}", "-strip",
                 str(first)],
                check=True)
            for i in ids[1:]:
                shutil.copyfile(first, out / f"{i}.png")
            written += len(ids)
            print(f"  {name}: {', '.join(map(str, ids))}", file=sys.stderr)
    print(f"render-spell-models: {written} picture(s) in {out}", file=sys.stderr)


if __name__ == "__main__":
    main()
