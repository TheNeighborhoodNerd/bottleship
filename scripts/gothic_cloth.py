#!/usr/bin/env python3
"""Draw the Gothic theme's torn cloth (#260, #267): strips, used as masks.

    python3 -I scripts/gothic_cloth.py themes/gothic/art

hem (torn along the foot), top, left and right, and four small ones (nick).
Each repeats with no seam, and
its whole edge is cloth, so a strip can hang from a box or lie along the
window. The same seed gives the same files. Standard library only.
"""

import math
import random
import sys
from pathlib import Path

NOTE = (
    "<!-- A mask, drawn by scripts/gothic_cloth.py. Only its shape counts; the\n"
    "       colour comes from the theme's colour set (themes/gothic/scene.css). -->"
)


def wander(rng, length, waves):
    """A smooth line round a loop: sums of whole waves, about -1 to 1."""
    parts = [(n, rng.uniform(0, math.tau), rng.uniform(0.5, 1)) for n in waves]
    total = sum(weight for _, _, weight in parts)
    return lambda x: sum(
        weight * math.sin(math.tau * n * x / length + phase) for n, phase, weight in parts
    ) / total


def profile(rng, length, depth, rips, fray):
    """How far the cloth reaches at each step along its edge (2 px a step)."""
    step = 2
    count = length // step
    slow = wander(rng, length, (2, 3, 5))
    mid = wander(rng, length, (9, 14, 23))
    reach = [depth * (0.60 + 0.12 * slow(i * step) + 0.10 * mid(i * step)) for i in range(count)]
    # Between two rips the cloth hangs as a flap, cut on its own slant.
    cuts = []
    at = rng.uniform(8, 30)
    while at < length - 14:
        cuts.append(at)
        at += rng.choice((rng.uniform(9, 18), rng.uniform(18, 40), rng.uniform(40, 80))) * 100 / rips
    for number, cut in enumerate(cuts):
        end = cuts[number + 1] if number + 1 < len(cuts) else cuts[0] + length
        slant = rng.uniform(-0.5, 0.5) * depth
        drop = rng.uniform(-0.2, 0.2) * depth
        for i in range(count):
            x = i * step
            x = x if x >= cut else x + length
            if cut <= x < end:
                reach[i] += drop + slant * ((x - cut) / (end - cut) - 0.5)
    # The rips: narrow, deep, steeper on one side than on the other.
    for cut in cuts:
        left, right = rng.uniform(1.5, 4), rng.uniform(3, 9)
        if rng.random() < 0.5:
            left, right = right, left
        bottom = depth * rng.choice((0.14, 0.2, 0.3, 0.42))
        for i in range(count):
            away = (i * step - cut + length / 2) % length - length / 2
            part = -away / left if away < 0 else away / right
            if part < 1:
                reach[i] = min(reach[i], bottom + (reach[i] - bottom) * part**0.7)
    reach = [value + rng.uniform(-fray, fray) for value in reach]
    return [max(depth * 0.1, min(depth * 0.9, value)) for value in reach], step


def cloth(rng, length, depth, rips, fray, thread, holes):
    """(outline, loose threads, holes) with the edge along x, torn towards +y."""
    reach, step = profile(rng, length, depth, rips, fray)
    outline = [(i * step, value) for i, value in enumerate(reach)] + [(length, reach[0])]
    threads = []
    for i, value in enumerate(reach):
        # The fray: short ends of thread nearly everywhere, a long one now and then.
        if rng.random() < 0.55:
            x = i * step + rng.uniform(0, step)
            threads.append((x, value - 1, x + rng.uniform(-0.6, 0.6), min(depth, value + rng.uniform(0.6, thread * 0.4))))
        if rng.random() < 0.07:
            x = i * step + rng.uniform(0, step)
            threads.append((x, value - 1, x + rng.uniform(-3, 3), min(depth, value + rng.uniform(thread * 0.6, thread))))
    gaps = []
    for _ in range(holes):
        for _try in range(60):
            x = rng.uniform(10, length - 10)
            wide, tall = rng.uniform(1.6, 4.2), rng.uniform(1.4, 3.4)
            near = [reach[int(x + d) // step % len(reach)] for d in (-5, -2, 0, 2, 5)]
            y = min(near) - tall - rng.uniform(1.5, 4)
            if y - tall > 2 and all(abs(x - other[0]) > 14 for other in gaps):
                gaps.append((x, y, wide, tall))
                break
    return outline, threads, gaps


def num(value):
    return f"{value:.1f}".rstrip("0").rstrip(".") or "0"


def svg(length, depth, parts, side, gap):
    """`side` says which way the torn edge points. `gap` draws what is torn
    away instead of the cloth, to be taken out of a whole box."""
    outline, threads, gaps = parts

    def spot(x, y):
        x, y = {
            "foot": (x, y),
            "top": (x, depth - y),
            "right": (y, x),
            "left": (depth - y, x),
        }[side]
        return f"{num(x)} {num(y)}"

    body = f"M{spot(0, 0)}L" + " ".join(spot(x, y) for x, y in outline) + f" {spot(length, 0)}Z"
    for x, y, wide, tall in gaps:
        ring = [
            (x + wide * math.cos(turn) * scale, y + tall * math.sin(turn) * scale)
            for turn, scale in ((math.tau * k / 7, 1 if k % 2 else 0.72) for k in range(7))
        ]
        body += "M" + "L".join(spot(px, py) for px, py in ring) + "Z"
    ends = "".join(f"M{spot(a, b)}L{spot(c, d)}" for a, b, c, d in threads)
    # One thread still crosses each hole.
    cross = "".join(f"M{spot(x - wide, y - tall * 0.3)}L{spot(x + wide, y + tall * 0.4)}" for x, y, wide, tall in gaps)
    wide, tall = (length, depth) if side in ("foot", "top") else (depth, length)
    start = f'<svg xmlns="http://www.w3.org/2000/svg" width="{wide}" height="{tall}" viewBox="0 0 {wide} {tall}" preserveAspectRatio="none">\n  {NOTE}\n'
    shapes = (
        f'  <path fill-rule="evenodd" d="{body}"/>\n'
        f'  <path fill="none" stroke="#000" stroke-opacity="0.75" stroke-width="0.7" d="{ends}{cross}"/>\n'
    )
    if not gap:
        return f"{start}{shapes}</svg>\n"
    room = f'x="-2" y="-2" width="{wide + 4}" height="{tall + 4}"'
    return (
        f'{start}  <mask id="m" maskUnits="userSpaceOnUse" {room}>\n  <rect {room} fill="#fff"/>\n{shapes}  </mask>\n'
        f'  <rect width="{wide}" height="{tall}" mask="url(#m)"/>\n</svg>\n'
    )


def main():
    out = Path(sys.argv[1])
    strips = {
        # name: (seed, length, depth, rips, fray, longest thread, holes, side)
        "hem": (1818, 960, 32, 100, 1.1, 13, 20, "foot"),
        "top": (1847, 960, 18, 85, 0.9, 5, 6, "top"),
        "left": (1890, 720, 16, 80, 0.9, 5, 4, "left"),
        "right": (1897, 720, 16, 80, 0.9, 5, 4, "right"),
        # For buttons, fields and other small things.
        "nick-foot": (1816, 360, 7, 85, 0.7, 2.5, 0, "foot"),
        "nick-top": (1831, 360, 7, 70, 0.7, 2, 0, "top"),
        "nick-left": (1843, 240, 7, 75, 0.7, 2, 0, "left"),
        "nick-right": (1845, 240, 7, 75, 0.7, 2, 0, "right"),
    }
    for name, (seed, length, depth, rips, fray, thread, holes, side) in strips.items():
        parts = cloth(random.Random(seed), length, depth, rips, fray, thread, holes)
        # The cloth itself (the frame, the top bar, the menu), and what is torn
        # away from it (boxes and controls).
        files = [] if name.startswith("nick") else [(name, False)]
        files.append((name if name.startswith("nick") else f"gap-{name}", True))
        for file, gap in files:
            text = svg(length, depth, parts, side, gap)
            (out / f"gothic-2-{file}.svg").write_text(text)
            print(file, len(text), "bytes")


if __name__ == "__main__":
    main()
