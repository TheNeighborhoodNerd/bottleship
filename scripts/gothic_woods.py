#!/usr/bin/env python3
"""The Gothic scene's woodland (0.0.3): the owner's painting and what moves on it.

Writes into themes/gothic/art/:
  gothic-5-woods.webp     the painting, from the owner's own file (argument 1)
  gothic-5-fog-a/b/c.svg  one tile of each band of rolling fog
  gothic-5-eyes.svg       a pair of eyes in the dark

Everything follows the owner's motion mockups (gothic-woodland-motion-v7.html and v8,
12-09; v8 brings back the old theme's bats, scripts/gothic_bats.py),
which works in the painting's own units: 1670 across, 942 down.

Usage: scripts/gothic_woods.py <painting.jpg or .png> [repository top]
Needs Pillow.
"""

import math
import os
import sys

from PIL import Image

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
        '<stop offset="0" stop-color="#b77ee4" stop-opacity=".33"/>'
        '<stop offset=".44" stop-color="#9d68d5" stop-opacity=".17"/>'
        '<stop offset="1" stop-color="#7b4cad" stop-opacity="0"/>'
        "</radialGradient></defs>" + "".join(blobs) + "</svg>\n"
    )


# The owner's watcher: two almond eyes, 22 across.
EYES = (
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="-12 -3 24 6">'
    '<path d="M-11 0q4-4 7 0q-4 3-7 0m15 0q3-4 7 0q-3 3-7 0"/>'
    "</svg>\n"
)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    top = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(__file__), "..")
    art = os.path.join(top, "themes", "gothic", "art")
    picture = Image.open(sys.argv[1]).convert("RGB")
    picture.save(os.path.join(art, "gothic-5-woods.webp"), quality=80, method=6)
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
