#!/usr/bin/env python3
"""The Gothic scene's woodland (0.0.4): the owner's painting and what moves on it.

Writes into themes/gothic/art/:
  gothic-6-forest.webp    the sky, the moon and the far woods (argument 1)
  gothic-6-trees-left.webp, gothic-6-trees-right.webp
                          the near trees, see-through round them (argument 2)
  gothic-5-fog-a/b/c.svg  one tile of each band of rolling fog
  gothic-5-eyes.svg       a pair of eyes in the dark

Everything follows the owner's motion mockups (gothic-woodland-motion-v7.html and v8,
12-09; v8 brings back the old theme's bats, scripts/gothic_bats.py),
which works in the painting's own units: 1670 across, 942 down.

Both pictures get a little more purple; the moon stays grey.

Usage: scripts/gothic_woods.py <background.png> <trees.png> [repository top]
Needs Pillow.
"""

import math
import os
import sys

from PIL import Image, ImageDraw, ImageEnhance, ImageFilter, ImageOps

W, H = 1670, 942


def fog_tile(sprite_w, sprite_h, tile_w):
    """One tile of a fog band: the owner's soft violet puff (eight overlapping
    glows), drawn sprite_w by sprite_h, wrapping round so tiles join."""
    box_h = round(sprite_h * 1.3)
    top = (box_h - sprite_h) / 2
    sx, sy = sprite_w / 320, sprite_h / 110
    blobs = []
    for shift in (0, -tile_w, tile_w):
        for i in range(8):
            x = 38 + i * 34
            y = 52 + 11 * math.sin(i * 1.46)
            r = 29 + 13 * math.sin(i * 0.71) ** 2
            cx, cy = shift + x * sx, top + y * sy
            rx, ry = r * sx, r * sy
            if cx + rx < 0 or cx - rx > tile_w:
                continue
            blobs.append(
                f'<ellipse cx="{cx:.1f}" cy="{cy:.1f}" rx="{rx:.1f}" ry="{ry:.1f}" fill="url(#p)"/>'
            )
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {tile_w} {box_h}" '
        f'preserveAspectRatio="none">'
        '<defs><radialGradient id="p">'
        '<stop offset="0" stop-color="#b79ade" stop-opacity=".33"/>'
        '<stop offset=".44" stop-color="#957ac0" stop-opacity=".17"/>'
        '<stop offset="1" stop-color="#6d5296" stop-opacity="0"/>'
        "</radialGradient></defs>" + "".join(blobs) + "</svg>\n"
    )


# The owner's watcher: two almond eyes, 22 across.
EYES = (
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="-12 -3 24 6">'
    '<path d="M-11 0q4-4 7 0q-4 3-7 0m15 0q3-4 7 0q-3 3-7 0"/>'
    "</svg>\n"
)


SIZE = (2560, 1440)


def purpler(picture, wash):
    """The picture with its colours a little stronger and a wash of purple."""
    washed = ImageOps.colorize(picture.convert("L"), "#07050c", "#ece0ff", mid="#6f4a9a")
    return Image.blend(ImageEnhance.Color(picture).enhance(1.25), washed, wash)


def forest(path):
    picture = Image.open(path).convert("RGB").resize(SIZE, Image.LANCZOS)
    moon = Image.new("L", SIZE, 0)
    x, y, radius = 0.2156 * SIZE[0], 0.2353 * SIZE[1], 0.0485 * SIZE[0]
    ImageDraw.Draw(moon).ellipse((x - radius, y - radius, x + radius, y + radius), fill=255)
    tinted = purpler(picture, 0.42)
    tinted.paste(picture, mask=moon.filter(ImageFilter.GaussianBlur(5)))
    return tinted


def trees(path):
    picture = Image.open(path).convert("RGBA").resize(SIZE, Image.LANCZOS)
    tinted = purpler(picture.convert("RGB"), 0.2)
    tinted.putalpha(picture.getchannel("A"))
    return tinted


def halves(picture):
    """The near trees on the left and on the right, each the whole picture's
    size, parted along the gap between their branches."""
    w, h = SIZE
    left = [(0, 0), (0.4, 0), (0.4, 0.14), (0.46, 0.14), (0.46, 0.216), (0.53, 0.216)]
    left += [(0.53, 1), (0, 1)]
    inside = Image.new("L", SIZE, 0)
    ImageDraw.Draw(inside).polygon([(x * w, y * h) for x, y in left], fill=255)
    nothing = Image.new("RGBA", SIZE, (0, 0, 0, 0))
    yield Image.composite(picture, nothing, inside)
    yield Image.composite(nothing, picture, inside)


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    top = sys.argv[3] if len(sys.argv) > 3 else os.path.join(os.path.dirname(__file__), "..")
    art = os.path.join(top, "themes", "gothic", "art")
    forest(sys.argv[1]).save(os.path.join(art, "gothic-6-forest.webp"), quality=82, method=6)
    for side, picture in zip(("left", "right"), halves(trees(sys.argv[2]))):
        picture.save(
            os.path.join(art, f"gothic-6-trees-{side}.webp"),
            quality=78,
            alpha_quality=88,
            method=6,
        )
    # the owner's three bands (y, height, puff width, puffs per pass), in 1670 units.
    for letter, (w, h, count) in zip("abc", [(700, 76, 5), (860, 120, 5), (1080, 164, 4)]):
        tile = round((2400 + w) / count)
        with open(os.path.join(art, f"gothic-5-fog-{letter}.svg"), "w") as out:
            out.write(fog_tile(w, h, tile))
        print(f"fog-{letter}: tile {tile} x {round(h * 1.3)}")
    for name, text in [("eyes", EYES)]:
        with open(os.path.join(art, f"gothic-5-{name}.svg"), "w") as out:
            out.write(text)


if __name__ == "__main__":
    main()
