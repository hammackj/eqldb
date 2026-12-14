#!/usr/bin/env python3
"""Render what a patch added to the client's art, for its patch page.

Writes `assets/patch-media/<label>/`: one PNG a subject and a `media.json`
listing them in groups, which the patch page shows below the announcement
when the directory is there. The pictures come from `tools/render-model.py`,
drawn from the installed client's own files.

# What goes in

Only what the diff says moved, and only what moved visibly. The table below
is per patch and written by hand from the member-by-member diff of the
changed archives, because "the archive changed" overstates it: the 22 Oct
2026 patch rewrote 2,349 house items in `house_items00`-`09`, and every one
of them is the same mesh shifted by a constant -- a new pivot, not a new
look. Four are new, and those four are here.

The client on disk has to be the patched one. A subject the archive does not
have stops the run rather than drawing nothing under a caption.

Zones are drawn opaque at 1920x1080, for a video frame; everything else is
transparent and square, so it sits on the reader's palette like the spell
pictures do.

Usage:
    tools/render-patch-media.py                       every patch in the table
    tools/render-patch-media.py 2026-10-22-post-patch
    tools/render-patch-media.py --game-dir DIR
"""

import argparse
import concurrent.futures
import json
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent

# Per patch label: (group, [(slug, title, note, archive, render-model args)]).
# A group whose title starts "Zone" is drawn wide.
# A zone whose roof hides it is cut at a height and seen from higher up, as
# Veksar was on 1 Dec; otherwise it draws as a closed box.
ZONE_VIEW = {"veksar": ["--ceiling", "60", "--pitch", "-50"]}

PATCHES = {
    "2026-10-22-post-patch": [
        ("Zones", [
            ("nektropos", "Nektropos", "new", "nektropos.eqg",
             ["--zone", "--ceiling", "30", "--pitch", "-50", "--yaw", "30"]),
            ("nektrunder", "Nektrunder", "new", "nektrunder.eqg",
             ["--zone", "--ceiling", "12", "--pitch", "-50", "--yaw", "30"]),
            ("lakenerius", "Lake Nerius", "rebuilt", "lakenerius.eqg",
             ["--zone", "--pitch", "-40", "--yaw", "30"]),
            ("nektulos", "Nektulos", "21 regions resized", "nektulos.s3d",
             ["--zone", "--pitch", "-40", "--yaw", "30"]),
        ]),
        ("Creatures", [
            ("hdm", "Half Dark Elf", "male", "globalhdm_chr.s3d", []),
            ("hdf", "Half Dark Elf", "female", "globalhdf_chr.s3d", []),
            ("gde", "Dark Elf Ghost", "male", "gde_chr.s3d", []),
            ("deg", "Dark Elf Ghost", "female", "deg_chr.s3d", []),
            ("cmm", "Crate Mimic", "new", "cmm_chr.s3d", []),
            ("gol07", "Golem", "texture set 7", "gol_chr.s3d", ["--texture", "7"]),
            ("ngm02", "Dark Elf (NGM)", "texture set 2", "ngm_chr.s3d", ["--texture", "2"]),
        ]),
        ("Robe 11", [
            ("robe11-hum", "Human", "robe 11", "global_chr.s3d",
             ["--model", "HUM", "--robe", "--robe-set", "11"]),
            ("robe11-elf", "Wood Elf", "robe 11", "global_chr.s3d",
             ["--model", "ELF", "--robe", "--robe-set", "11"]),
            ("robe11-ikm", "Iksar", "robe 11", "global4_chr.s3d",
             ["--model", "IKM", "--robe", "--robe-set", "11"]),
            ("robe11-frm", "Froglok", "robe 11", "globalfroglok_chr.s3d",
             ["--model", "FRM", "--robe", "--robe-set", "11"]),
            ("robe11-kef", "Kerran", "robe 11", "globalkef_chr.s3d",
             ["--model", "KEF", "--robe", "--robe-set", "11"]),
        ]),
        # The weapons lie along x: yaw 90 looked straight down the shaft
        # and made two staffs read as wands.
        ("Weapons", [
            (f"it309{n}", f"IT309{n}", "weapon model", "gequip2026.s3d",
             ["--mesh", f"IT309{n}_DMSPRITEDEF", "--yaw", "25", "--pitch", "20"])
            for n in (25, 26, 27, 28, 29)
        ] + [
            (f"it309{n}-anim", f"IT309{n}", "animated", "gequip2026.s3d",
             ["--mesh", f"IT309{n}_DMSPRITEDEF", "--animate", "--close",
              "--yaw", "30", "--pitch", "25"])
            for n in (28, 29)
        ] + [
            (f"it309{n}-orbit", f"IT309{n}", "turning", "gequip2026.s3d",
             ["--mesh", f"IT309{n}_DMSPRITEDEF", "--animate", "--orbit", "10",
              "--pitch", "20"])
            for n in (28, 29)
        ]),
        ("Weapons from every side", [
            (f"it309{n}-angles", f"IT309{n}", "eight views", "gequip2026.s3d",
             ["--mesh", f"IT309{n}_DMSPRITEDEF", "--turntable", "8", "--pitch", "20"])
            for n in (25, 26, 27, 28, 29)
        ]),
        ("House items", [
            (m, m, "new", a, ["-m", f"{m}.mod", "--pitch", "-20", "--yaw", "35"])
            for m, a in (("it374829", "house_items04.eqg"), ("it374830", "house_items04.eqg"),
                         ("it374831", "house_items04.eqg"), ("it374832", "house_items07.eqg"))
        ]),
    ],
    # Rulers of Kunark. Cabilis is one zone now, rebuilt as an EQG; Veksar is
    # walled and roofed by its water, so it is cut away at 60. The armor sets
    # ship as textures alone (globalNN_amr.s3d), drawn on the stock bodies,
    # one sheet a set with every race the set covers.
    # IT234 is left out: a translucent dome on `it154trans`, an effect rather
    # than something carried.
    "2026-12-01-post-patch": [
        ("Zones", [
            ("cabilis", "Cabilis", "rebuilt, east and west as one", "cabeast.eqg",
             ["--zone", "--pitch", "-40", "--yaw", "30"]),
            ("chardokb", "Chardok B", "new", "chardokb.s3d",
             ["--zone", "--pitch", "-40", "--yaw", "30"]),
            ("veksar", "Veksar", "new", "veksar.s3d",
             ["--zone", "--ceiling", "60", "--pitch", "-50", "--yaw", "30"]),
            ("permafrosteql", "Permafrost Keep", "new", "permafrosteql.s3d",
             ["--zone", "--pitch", "-40", "--yaw", "30"]),
        ]),
        ("Creatures", [
            ("ike", "Iksar Empress", "new", "ike_chr.s3d", []),
            ("mep", "Man-Eating Plant", "new", "mep_chr.s3d", []),
            ("bwd", "Dragon (BWD)", "new, Swamp of No Hope", "swampofnohope_chr2.s3d",
             ["--model", "BWD"]),
            ("gdr", "Dragon (GDR)", "new, Swamp of No Hope", "swampofnohope_chr2.s3d",
             ["--model", "GDR"]),
            ("lyc", "Drolvarg", "re-textured", "lyc_chr.s3d", []),
        ]),
        ("Kunark armor", [
            (f"armor{n}", f"Armor set {n}", "every race that has it; men above, women below",
             f"global{n}_amr.s3d", ["--lineup", str(n)])
            for n in range(17, 24)
        ]),
        ("Weapons", [
            ("it231", "IT231", "new", "kunarkequip.s3d",
             ["--model", "IT231", "--yaw", "25", "--pitch", "20"]),
        ] + [
            (m, m.upper(), "new", "kunarkequip2026.eqg",
             ["-m", f"{m}.mod", "--yaw", "25", "--pitch", "20"])
            for m in ("it232", "it233", "it235")
        ]),
    ],
    # Rulers of Kunark's launch. Placements moved only in Cabilis (118 -> 235);
    # the other three zones moved region meshes in place: 3,211 of
    # Overthere's, 159 of Field of Bone's, 4 of Lavastorm's.
    "2026-12-08-post-patch": [
        ("Zones", [
            ("cabilis", "Cabilis", "furnished: 156 new models, placements 118 to 235",
             "cabeast.eqg", ["--zone", "--pitch", "-40", "--yaw", "30"]),
            ("overthere", "The Overthere", "reshaped", "overthere.s3d",
             ["--zone", "--pitch", "-40", "--yaw", "30"]),
            ("fieldofbone", "The Field of Bone", "reshaped in part", "fieldofbone.s3d",
             ["--zone", "--pitch", "-40", "--yaw", "30"]),
            ("lavastorm", "Lavastorm Mountains", "four regions edited", "lavastorm.s3d",
             ["--zone", "--pitch", "-40", "--yaw", "30"]),
        ] + [
            # The launch: every zone the expansion has, by the game's own list --
            # the 27 `<Zone> Traveler` achievements under Rulers of Kunark, less
            # Cabilis, The Overthere and Field of Bone, listed first. One
            # section with the zones the patch changed, not two (hammackj).
            # Tomar's Terrorfields is zone 84 in ZoneNames.txt, which is
            # Firiona Vie's archive.
            (z, name, "", f"{z}.s3d", ["--zone", *ZONE_VIEW.get(z, ["--pitch", "-40"]), "--yaw", "30"])
            for z, name in (
                ("firiona", "Tomar's Terrorfields"),
                ("lakeofillomen", "Lake of Ill Omen"),
                ("swampofnohope", "The Swamp of No Hope"),
                ("warslikswood", "The Warsliks Woods"),
                ("emeraldjungle", "The Emerald Jungle"),
                ("burningwood", "The Burning Wood"),
                ("dreadlands", "The Dreadlands"),
                ("frontiermtns", "Frontier Mountains"),
                ("skyfire", "The Skyfire Mountains"),
                ("timorous", "Timorous Deep"),
                ("trakanon", "Trakanon's Teeth"),
                ("kaesora", "Kaesora"),
                ("kurn", "Kurn's Tower"),
                ("citymist", "The City of Mist"),
                ("dalnir", "The Crypt of Dalnir"),
                ("nurga", "The Mines of Nurga"),
                ("droga", "The Temple of Droga"),
                ("charasis", "The Howling Stones"),
                ("sebilis", "The Ruins of Sebilis"),
                ("karnor", "Karnor's Castle"),
                ("chardok", "Chardok"),
                ("chardokb", "Chardok: The Halls of Betrayal"),
                ("veksar", "Veksar"),
                ("veeshan", "Veeshan's Peak"),
            )
        ]),
        ("Creatures", [
            ("ike", "Iksar Empress", "re-textured", "ike_chr.s3d", []),
            # Not new art: gar_chr dates from May. cabeast_chr.txt lists it
            # from 8 Dec, so Cabilis has a gargoyle it did not have.
            ("gar", "Gargoyle", "now in Cabilis", "gar_chr.s3d", []),
        ]),
        # it236 and it238 are left out: byte-identical 239-byte files holding
        # one triangle, a placeholder rather than a weapon.
        ("Weapons", [
            (m, m.upper(), "new", "kunarkequip2026.eqg",
             ["-m", f"{m}.mod", "--yaw", "25", "--pitch", "20"])
            for m in ("it237", "it239")
        ]),
        # IT234's glow was one white sprite that never moved; from 8 Dec it is
        # 40 green particles (0x403c9628) that live 2.5 s and leave a 0.37
        # sphere. The carrier mesh is invisible, so the effect is the subject.
        ("Weapon effects", [
            ("it234-glow", "IT234 glow", "now a green mist, was one white sprite",
             "kunarkequip.s3d", ["--particles", "IT234GLOW_PCD"]),
        ]),
    ],
}

# Archives whose textures stay off a patch page although nothing draws them:
# image-diff reads this beside the table above. kunarkequip.s3d's 8 Dec change
# is one texture, GENZ00, and no new model (hammackj, 8 Dec).
TEXTURES_WITHHELD = {
    "2026-12-08-post-patch": ["kunarkequip.s3d"],
}

SQUARE = 720
WIDE = (1920, 1080)
# Groups drawn full width, besides the zones.
WIDE_GROUPS = {"Kunark armor"}

sys.path.insert(0, str(HERE))
import eqmodels  # noqa: E402

# The playable bodies an armor set can be drawn on, by the race code its
# textures start with: `hum` in `humch1701.bmp`. Order is the page's.
RACES = [("hu", "Human"), ("ba", "Barbarian"), ("er", "Erudite"), ("el", "Wood Elf"),
         ("hi", "High Elf"), ("da", "Dark Elf"), ("ha", "Half Elf"), ("dw", "Dwarf"),
         ("tr", "Troll"), ("og", "Ogre"), ("ho", "Halfling"), ("gn", "Gnome"),
         ("ik", "Iksar")]
BODIES = ("global_chr.s3d", "global4_chr.s3d")


def lineup(game, td, slug, n):
    """Armor set `n` on every body whose textures it ships, as one sheet."""
    have = {k[:3] for k in eqmodels.archive(game / f"global{n}_amr.s3d")
            if k.lower().endswith(".bmp")}
    where = {}
    for arc in BODIES:
        files = eqmodels.archive(game / arc)
        for k, raw in files.items():
            if k.lower().endswith(".wld"):
                for sk in eqmodels.skeletons(raw):
                    where.setdefault(sk["tag"].lower(), arc)
    rows = []
    for sex in ("m", "f"):
        row = []
        for code, race in RACES:
            tag = code + sex
            if tag not in have:
                continue
            if tag not in where:
                raise RuntimeError(f"{slug}: set {n} has {tag} textures and no body for them")
            prefix = pathlib.Path(td) / f"{slug}-{tag}"
            r = subprocess.run(
                [sys.executable, str(HERE / "render-model.py"), str(game / where[tag]),
                 "--model", tag.upper(), "--texture", str(n),
                 "--textures-from", str(game / f"global{n}_amr.s3d"),
                 "--size", "500", "500", "--transparent", "-o", str(prefix)],
                capture_output=True, text=True)
            made = sorted(pathlib.Path(td).glob(f"{slug}-{tag}-*.png"))
            if r.returncode or len(made) != 1:
                raise RuntimeError(f"{slug}: {tag} made {len(made)} picture(s)\n{r.stderr}")
            row.append(made[0])
        rows.append(row)
    cols = max(len(r) for r in rows)
    out = pathlib.Path(td) / f"{slug}.final.png"
    cells = []
    for row in rows:
        for p in row + [None] * (cols - len(row)):
            cells.append(str(p) if p else "xc:none")
    subprocess.run(["magick", "montage", *cells, "-trim", "-tile", f"{cols}x",
                    "-geometry", "140x300+6+10", "-background", "none", "-depth", "8", "-strip",
                    str(out)], check=True)
    return out.read_bytes(), "png"


def render(game, td, slug, archive, extra, wide):
    """One subject, finished, as `(bytes, extension)`.

    A still is trimmed, framed and stripped PNG. An animation is the GIF
    render-model wrote, as it wrote it: its camera is already fixed across
    the frames, and trimming each frame on its own would undo that.
    """
    if extra[:1] == ["--lineup"]:
        return lineup(game, td, slug, int(extra[1]))
    if extra[:1] == ["--particles"]:
        # A particle cloud, animated from its definition by render-particles.
        prefix = pathlib.Path(td) / slug
        r = subprocess.run(
            [sys.executable, str(HERE / "render-particles.py"), str(game / archive), extra[1],
             "-o", str(prefix), "--size", "400"],
            capture_output=True, text=True)
        gif = prefix.with_suffix(".gif")
        if r.returncode or not gif.is_file():
            raise RuntimeError(f"{slug}: render-particles made nothing\n{r.stderr}")
        return gif.read_bytes(), "gif"
    extra = [x.replace("{game}", str(game)) for x in extra]
    prefix = pathlib.Path(td) / slug
    size = WIDE if wide else (SQUARE, SQUARE)
    if "--animate" in extra:
        r = subprocess.run(
            [sys.executable, str(HERE / "render-model.py"), str(game / archive),
             "--size", str(size[0]), str(size[1]), "-o", str(prefix), *extra],
            capture_output=True, text=True)
        made = sorted(pathlib.Path(td).glob(f"{slug}-*.gif"))
        if r.returncode or len(made) != 1:
            raise RuntimeError(f"{slug}: render-model made {len(made)} animation(s)\n{r.stderr}")
        return made[0].read_bytes(), "gif"
    if "--turntable" in extra:
        # One sheet of the views, each trimmed to the same square, four a
        # row: a strip of eight is too long to read on a page.
        r = subprocess.run(
            [sys.executable, str(HERE / "render-model.py"), str(game / archive),
             "--size", "600", "600", "-o", str(prefix), "--transparent", *extra],
            capture_output=True, text=True)
        made = sorted(pathlib.Path(td).glob(f"{slug}-*.png"))
        if r.returncode or not made:
            raise RuntimeError(f"{slug}: render-model made no views\n{r.stderr}")
        out = pathlib.Path(td) / f"{slug}.final.png"
        subprocess.run(["magick", "montage", *map(str, made), "-trim", "-tile", "4x",
                        "-geometry", "360x360+8+8", "-background", "none", "-strip",
                        str(out)], check=True)
        return out.read_bytes(), "png"
    r = subprocess.run(
        [sys.executable, str(HERE / "render-model.py"), str(game / archive),
         "--size", str(size[0]), str(size[1]), "-o", str(prefix), *extra,
         *([] if wide else ["--transparent"])],
        capture_output=True, text=True)
    made = sorted(pathlib.Path(td).glob(f"{slug}-*.png"))
    if r.returncode or len(made) != 1:
        raise RuntimeError(f"{slug}: render-model made {len(made)} picture(s)\n{r.stderr}")
    out = pathlib.Path(td) / f"{slug}.final.png"
    if wide:
        # The textures are dark and the camera frames a sphere round the
        # whole zone, so a frame is mostly empty and mostly black. Trimmed to
        # what was drawn, lifted, and set back in 16:9.
        # Lifted last, so the padding is lifted with the background it
        # matches; lifted first, the zone sat on a lighter rectangle.
        cmd = ["magick", str(made[0]), "-fuzz", "2%", "-trim", "+repage",
               "-resize", f"{size[0] - 80}x{size[1] - 80}",
               "-background", "#14161a", "-gravity", "center",
               "-extent", f"{size[0]}x{size[1]}", "-level", "0%,78%"]
    else:
        cmd = ["magick", str(made[0]), "-trim", "+repage",
               "-resize", f"{SQUARE - 40}x{SQUARE - 40}", "-background", "none",
               "-gravity", "center", "-extent", f"{SQUARE}x{SQUARE}"]
    subprocess.run(cmd + ["-strip", str(out)], check=True)
    return out.read_bytes(), "png"


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("labels", nargs="*", help="patch labels (default: every one in the table)")
    ap.add_argument("--game-dir", default="")
    ap.add_argument("-o", "--out", default=str(ROOT / "assets/patch-media"))
    args = ap.parse_args()

    game = pathlib.Path(args.game_dir or json.load(open(ROOT / "eqldb.json"))["game_dir"])
    labels = args.labels or list(PATCHES)
    unknown = [lb for lb in labels if lb not in PATCHES]
    if unknown:
        sys.exit(f"render-patch-media: no table for {', '.join(unknown)}")
    missing = sorted({a for lb in labels for _g, items in PATCHES[lb] for *_x, a, _e in items
                      if not (game / a).exists()})
    if missing:
        sys.exit(f"render-patch-media: not in {game}: {', '.join(missing)}")

    for label in labels:
        out = pathlib.Path(args.out) / label
        out.mkdir(parents=True, exist_ok=True)
        groups = []
        with tempfile.TemporaryDirectory() as td, \
                concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
            jobs = {}
            for group, items in PATCHES[label]:
                wide = group.startswith("Zone") or group in WIDE_GROUPS
                for slug, _t, _n, archive, extra in items:
                    jobs[slug] = pool.submit(render, game, td, slug, archive, extra, wide)
            failed = []
            for group, items in PATCHES[label]:
                entries = []
                for slug, title, note, _a, _e in items:
                    try:
                        data, ext = jobs[slug].result()
                    except Exception as e:  # noqa: BLE001 -- reported, then the run stops
                        failed.append(str(e))
                        continue
                    (out / f"{slug}.{ext}").write_bytes(data)
                    entries.append({"file": f"{slug}.{ext}", "title": title, "note": note})
                groups.append({"title": group,
                               "wide": group.startswith("Zone") or group in WIDE_GROUPS,
                               "items": entries})
            if failed:
                sys.exit("render-patch-media: refusing to write media.json:\n  "
                         + "\n  ".join(failed))
        # `image-diff.py` writes its texture groups into the same file and
        # replaces only its own; this does the same from the other side, so a
        # rerun of either keeps the other's. Renders go first on the page.
        path = out / "media.json"
        old = json.load(open(path))["groups"] if path.is_file() else []
        kept = [g for g in old if g.get("source") == "image-diff"]
        path.write_text(json.dumps({"groups": groups + kept}, indent=1) + "\n")
        n = sum(len(g["items"]) for g in groups)
        print(f"render-patch-media: {label}: {n} picture(s) in {out}", file=sys.stderr)


if __name__ == "__main__":
    main()
