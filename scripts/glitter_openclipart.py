#!/usr/bin/env python3
"""Brings Rainbow Vomit's butterflies and mirror ball into
themes/glitter/art/ (#478, v2).

The user, 2026-12-06: "from now on I prefer human made art. If you can
find assets online and get those use them." These replace the butterflies
and the ball that were drawn in code. All from OpenClipart, public domain
(CC0 1.0); see THIRD-PARTY-NOTICES.md:

  "Prismatic Butterfly Remix" by GDJ, after Philip Barrington's
      "Butterfly Yellow Red" (267004): the big butterfly.
  "Prismatic Butterfly 7" and its variations 2 and 4, and "Prismatic
      Butterfly 4" variations 3 and 4, all by GDJ (238090, 238091, 238093,
      238079, 238080): one butterfly in five colourings, for the swarms.
  "Disco Ball" by eeyrsja (19522): the mirror ball.

The drawings are detailed (each is 140 to 400 KB as vectors), so each is
drawn once, here, at the size the page shows it (twice over, for sharp
screens), and kept as a WebP picture inside its SVG. Nothing in a
drawing changes; nothing is fetched by the page.

  glitter-3-wing.svg          the big butterfly's right half (its left is
                              the same, mirrored, in scene.css), split
                              down the middle of its body.
  glitter-3-swarm-a.svg .. d  four sheets of butterflies, each a strip of
                              12 frames (480 x 360 a frame), laid out and
                              flapping as the earlier drawn ones did: each butterfly
                              beats at its own pace, its wings closing in
                              to its body and opening again.
  glitter-3-ball.svg          the mirror ball, cropped to its round.

Needs rsvg-convert (librsvg) and Pillow. Run from the repository's top:
  python3 -I scripts/glitter_openclipart.py DIR
where DIR holds the downloads as oc<id>.svg.
"""
import base64
import io
import math
import random
import subprocess
import sys
from pathlib import Path

from PIL import Image

ART = Path(__file__).resolve().parent.parent / "themes" / "glitter" / "art"
SRC = Path(sys.argv[1])
HERO = 267004
SET = [238090, 238091, 238093, 238079, 238080]


def render(oc, height):
    png = subprocess.run(["rsvg-convert", "-h", str(height * 3), str(SRC / f"oc{oc}.svg")],
                         check=True, capture_output=True).stdout
    im = Image.open(io.BytesIO(png)).convert("RGBA")
    return im.crop(im.split()[3].getbbox())


def right_half(oc, height):
    """The butterfly's right half, `height` pixels tall (drawn large and
    scaled down, for clean edges)."""
    im = render(oc, height)
    half = im.crop((im.width // 2, 0, im.width, im.height))
    w = round(half.width * height / half.height)
    return half.resize((w, height), Image.LANCZOS)


def webp(im, quality):
    out = io.BytesIO()
    im.save(out, "WEBP", quality=quality, method=6)
    return "data:image/webp;base64," + base64.b64encode(out.getvalue()).decode()


def check(name, text):
    lower = text.lower()
    for banned in ("<script", "<animate", "<foreignobject", "href=\"http", "@import", "@keyframes"):
        assert banned not in lower, (name, banned)
    assert len(text.encode()) <= 64 * 1024, (name, len(text.encode()))


def wing():
    im = right_half(HERO, 320)
    text = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {im.width} {im.height}">'
            f'<image href="{webp(im, 86)}" width="{im.width}" height="{im.height}"/></svg>\n')
    return text, im.width / im.height


FRAMES, FW, FH = 12, 480, 360
WING_H = 166  # a wing's height at scale 1, as the drawn ones were


def num(v):
    return f"{v:.1f}".rstrip("0").rstrip(".")


def swarm(rng, count, smin, smax, quality):
    flies, tries = [], 0
    while len(flies) < count and tries < 500:
        tries += 1
        s = rng.uniform(smin, smax)
        x, y = rng.uniform(60, FW - 60), rng.uniform(60, FH - 60)
        if all(math.hypot(x - f["x"], y - f["y"]) > 120 * max(s, f["s"]) + 40 for f in flies):
            flies.append({"x": x, "y": y, "s": s, "p": rng.randrange(len(SET)),
                          "r": rng.uniform(-35, 35), "rate": rng.choice([1, 2, 2, 3]),
                          "phase": rng.random()})
    # Each colouring once, as big as its biggest butterfly needs (twice
    # over for sharp screens).
    defs = []
    for p in sorted({f["p"] for f in flies}):
        biggest = max(f["s"] for f in flies if f["p"] == p)
        px = max(24, round(WING_H * biggest * 2))
        im = right_half(SET[p], px)
        w = WING_H * im.width / im.height
        defs.append(f'<image id="w{p}" href="{webp(im, quality)}" x="0" y="{num(-WING_H / 2)}" '
                    f'width="{num(w)}" height="{WING_H}"/>')
    body = []
    for k in range(FRAMES):
        for f in flies:
            ph = 2 * math.pi * (f["rate"] * k / FRAMES + f["phase"])
            open_ = 0.22 + 0.78 * abs(math.cos(ph))
            bob = 7 * math.sin(ph)
            body.append(
                f'<g transform="translate({num(k * FW + f["x"])} {num(f["y"] + bob)}) rotate({num(f["r"])}) scale({f["s"]:.2f})">'
                f'<use href="#w{f["p"]}" transform="scale({open_:.2f} 1)"/>'
                f'<use href="#w{f["p"]}" transform="scale(-{open_:.2f} 1)"/></g>')
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {FW * FRAMES} {FH}">'
            f'<defs>{"".join(defs)}</defs>{"".join(body)}</svg>\n')


def ball():
    im = render(19522, 300)
    side = min(im.size)
    im = im.crop(((im.width - side) // 2, (im.height - side) // 2,
                  (im.width + side) // 2, (im.height + side) // 2)).resize((300, 300), Image.LANCZOS)
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 300">'
            f'<image href="{webp(im, 84)}" width="300" height="300"/></svg>\n')


def main():
    files = {}
    files["glitter-3-wing.svg"], aspect = wing()
    # The same layouts (seeds, counts, sizes) as the drawn swarms.
    for name, seed, count, smin, smax in (("a", 3, 3, .3, .42), ("b", 5, 4, .2, .3), ("c", 8, 4, .16, .24),
                                          ("d", 13, 5, .1, .16)):
        files[f"glitter-3-swarm-{name}.svg"] = swarm(random.Random(seed), count, smin, smax, 80)
    files["glitter-3-ball.svg"] = ball()
    for name, text in files.items():
        check(name, text)
        (ART / name).write_text(text, encoding="utf-8")
        print(name, len(text.encode()))
    print(f"wing: width / height = {aspect:.4f}")


main()
