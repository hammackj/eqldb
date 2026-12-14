#!/usr/bin/env python3
"""Animate a classic particle cloud (WLD fragment 0x34) as a looping GIF.

    tools/render-particles.py "$EQL/kunarkequip.s3d" IT234GLOW_PCD -o /tmp/it234

The client keeps an effect's settings, not its motion: where particles
spawn, how many live at once, how long each lasts, which way and how fast
they go, how big they are, their colour and the sprite they draw. This
spawns particles by those settings and draws them, so the result is a
simulation of the definition rather than a capture of the game.

# The fragment

After the name reference, 21 little-endian words, in the order the WLD
format documents them:

    0 unknown (4)          1 unknown (3)         2 movement: 1 sphere,
    3 flags                4 particles at once     2 plane, 3 stream, 4 none
    5-9 unknown            10 spawn radius (f)   11 spawn angle (f)
    12 lifespan, ms        13 velocity (f)       14-16 direction z, x, y (f)
    17 spawn rate          18 sprite scale (f)   19 colour, ARGB
    20 the blit sprite it draws, a fragment reference

Read against two definitions whose meaning is not in doubt: IT234's glow
before 8 Dec 2026 is one particle (4: 1) that lives 300,000 s (12) and does
not move (2: 4), white at a quarter alpha (19: 0x3fffffff); after, 40 green
ones (19: 0x403c9628) live 2.5 s each and leave a 0.37 sphere at 0.15.

# What is chosen here, not read

  * Velocity is taken per second, so a particle travels velocity x lifespan.
  * A particle fades in over the first fifth of its life and out over the
    last two fifths. The definition has no fade field; without one the
    cloud pops.
  * Blending is additive, as the client draws glows.
  * The direction is drawn as down the picture, since the carrier mesh is
    invisible and gives no frame to read it against.
"""
import argparse
import pathlib
import struct
import subprocess
import sys
import tempfile

import numpy as np

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import eqmodels  # noqa: E402

PCD = 0x34


def read_pcd(path, name):
    """The definition called `name`, and the texture its sprite draws."""
    files = eqmodels.archive(path)
    lower = {k.lower(): v for k, v in files.items()}
    for k, w in files.items():
        if not k.lower().endswith(".wld"):
            continue
        nm = eqmodels.names(w)
        frags = eqmodels.fragments(w)
        for t, o, s in frags:
            if t != PCD or nm(int.from_bytes(w[o:o + 4], "little", signed=True)) != name:
                continue
            u = struct.unpack_from("<21I", w, o + 4)
            f = struct.unpack_from("<21f", w, o + 4)
            d = dict(movement=u[2], count=u[4], radius=f[10], angle=f[11],
                     life_ms=u[12], velocity=f[13], direction=(f[15], f[16], f[14]),
                     rate=u[17], scale=f[18], argb=u[19], sprite_ref=u[20])
            d["texture"] = sprite_texture(w, nm, frags, d["sprite_ref"], lower)
            return d
    sys.exit(f"render-particles: no particle cloud {name} in {path}")


def sprite_texture(w, nm, frags, ref, lower):
    """Follow blit sprite -> simple sprite -> bitmap name to the file's bytes.

    A reference is 1-based. Each hop is the first reference in the fragment
    after its name, which is where the sprite fragments keep it.
    """
    seen = 0
    while ref and seen < 6:
        t, o, s = frags[ref - 1]
        if t == 0x03:  # bitmap name: count, then length-prefixed scrambled names
            raw = w[o + 4 + 4 + 2:o + 4 + 4 + 2 + struct.unpack_from("<H", w, o + 8)[0]]
            fname = eqmodels._unscramble(raw).split(b"\0")[0].decode("latin-1").lower()
            return lower.get(fname)
        if t == 0x26:  # blit sprite definition: flags, then the sprite
            ref = struct.unpack_from("<I", w, o + 8)[0]
        elif t == 0x04:  # simple sprite definition: flags, count, [current], frames...
            flags, n = struct.unpack_from("<II", w, o + 4)
            p = o + 12 + (4 if flags & 0x4 else 0) + (4 if flags & 0x8 else 0)
            ref = struct.unpack_from("<I", w, p)[0]
        elif t == 0x05:  # simple sprite reference
            ref = struct.unpack_from("<I", w, o + 4)[0]
        else:
            return None
        seen += 1
    return None


def sprite_rgba(raw, size):
    """The sprite as float RGBA in 0..1, square, `size` pixels."""
    with tempfile.TemporaryDirectory() as td:
        src = pathlib.Path(td, "s.dds")
        src.write_bytes(raw)
        out = subprocess.run(["magick", str(src), "-resize", f"{size}x{size}!",
                              "-depth", "8", "RGBA:-"], capture_output=True, check=True).stdout
    return np.frombuffer(out, np.uint8).reshape(size, size, 4).astype(np.float32) / 255.0


def simulate(d, frames, frame_ms, seed=8):
    """Positions, sizes and alphas per frame for a cloud in its steady state.

    Particles are given spawn times spread evenly over one lifespan and that
    pattern repeats, so the last frame leads into the first.
    """
    rng = np.random.default_rng(seed)
    n = max(d["count"], 1)
    life = max(d["life_ms"], frame_ms) / 1000.0
    loop = frames * frame_ms / 1000.0
    # Start points: uniform in the sphere for movement 1, a point otherwise.
    if d["movement"] == 1:
        v = rng.normal(size=(n, 3))
        v /= np.linalg.norm(v, axis=1, keepdims=True)
        start = v * (d["radius"] * rng.random(n) ** (1 / 3))[:, None]
    else:
        start = np.zeros((n, 3))
    phase = np.arange(n) / n * life
    out = []
    for i in range(frames):
        t = i * frame_ms / 1000.0
        age = (t * (life / loop) + phase) % life if loop else phase
        k = age / life
        pos = start.copy()
        pos[:, 1] -= d["velocity"] * age  # down the picture
        a = np.clip(np.minimum(k / 0.2, (1 - k) / 0.4), 0, 1)
        out.append((pos, a))
    return out


def draw(sim, d, sprite, size, pad=1.15):
    """Frames as uint8 RGB, additive, on the site's dark background."""
    tint = np.array([(d["argb"] >> 16) & 255, (d["argb"] >> 8) & 255, d["argb"] & 255],
                    np.float32) / 255.0
    base_alpha = ((d["argb"] >> 24) & 255) / 255.0
    allpos = np.concatenate([p for p, _ in sim])
    half = d["scale"] / 2
    lo = allpos[:, :2].min(0) - half
    hi = allpos[:, :2].max(0) + half
    span = (hi - lo).max() * pad
    mid = (lo + hi) / 2
    px = size / span
    sp = max(int(round(d["scale"] * px)), 2)
    spr = sprite if sprite.shape[0] == sp else None
    if spr is None:
        idx = (np.arange(sp) * sprite.shape[0] / sp).astype(int)
        spr = sprite[idx][:, idx]
    # The sprite's own brightness carries the shape; its colour is replaced
    # by the definition's, which is how the client tints a particle.
    lum = spr[..., :3].mean(-1) * spr[..., 3]
    bg = np.array([20, 22, 26], np.float32) / 255.0
    frames = []
    for pos, alpha in sim:
        acc = np.zeros((size, size, 3), np.float32)
        order = np.argsort(pos[:, 2])
        for j in order:
            cx = int((pos[j, 0] - mid[0]) * px + size / 2)
            cy = int((mid[1] - pos[j, 1]) * px + size / 2)
            x0, y0 = cx - sp // 2, cy - sp // 2
            xs, ys = max(x0, 0), max(y0, 0)
            xe, ye = min(x0 + sp, size), min(y0 + sp, size)
            if xs >= xe or ys >= ye:
                continue
            w = lum[ys - y0:ye - y0, xs - x0:xe - x0] * alpha[j] * base_alpha * 1.2
            acc[ys:ye, xs:xe] += w[..., None] * tint
        img = np.clip(bg + acc, 0, 1)
        frames.append((img * 255).astype(np.uint8))
    return frames


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("archive")
    ap.add_argument("pcd", help="the particle cloud's name, e.g. IT234GLOW_PCD")
    ap.add_argument("-o", "--out", required=True, help="output path without .gif")
    ap.add_argument("--size", type=int, default=480)
    ap.add_argument("--frames", type=int, default=50)
    ap.add_argument("--frame-ms", type=int, default=50)
    args = ap.parse_args()

    d = read_pcd(args.archive, args.pcd)
    if d["texture"] is None:
        sys.exit(f"render-particles: {args.pcd}'s sprite names no texture in the archive")
    print(f"render-particles: {args.pcd}: {d['count']} at once, {d['life_ms']} ms, "
          f"radius {d['radius']:.2f}, velocity {d['velocity']:.2f}, scale {d['scale']:.2f}, "
          f"colour #{d['argb']:08x}", file=sys.stderr)
    sprite = sprite_rgba(d["texture"], 128)
    frames = draw(simulate(d, args.frames, args.frame_ms), d, sprite, args.size)
    with tempfile.TemporaryDirectory() as td:
        names = []
        for i, f in enumerate(frames):
            p = pathlib.Path(td, f"f{i:04d}.rgb")
            p.write_bytes(f.tobytes())
            names.append(f"RGB:{p}")
        gif = f"{args.out}.gif"
        subprocess.run(["magick", "-size", f"{args.size}x{args.size}", "-depth", "8",
                        "-delay", str(max(round(args.frame_ms / 10), 2)), "-loop", "0",
                        *names, "-layers", "Optimize", gif], check=True)
    print(f"render-particles: {gif}", file=sys.stderr)


if __name__ == "__main__":
    main()
