#!/usr/bin/env python3
"""Draws Punk's second round of art (#478) into themes/punk/art/.

  punk-4-anarchy.svg  a circle-A sprayed freehand: wobbly strokes, overspray
                      and drips. Black, used as a mask and painted in the
                      set's colour by scene.css.
  punk-4-stencil.svg  the same sign cut as a stencil (with the bridges that
                      hold the stencil together), sprayed through. Black mask.
  punk-5-tape.svg     a strip of silver duct tape across a corner, torn at
                      both ends, with its cloth weave showing.
  punk-6-pins.svg     two safety pins, one open, one shut.
  punk-7-toner.svg    photocopier toner: sparse dark and light specks.
  punk-8-wall.svg     the whole painted block wall, drawn once, never tiled.

Run from the repository's top: python3 scripts/punk_scene.py
"""
import math
import random
from pathlib import Path

ART = Path(__file__).resolve().parent.parent / "themes" / "punk" / "art"


def f(x):
    return f"{x:.1f}".rstrip("0").rstrip(".")


def anarchy():
    rnd = random.Random(1977)
    cx, cy, r = 150, 158, 112
    out = []
    # The circle: three passes of the can, each a little off.
    for p, (w, o) in enumerate(((22, 0.9), (14, 0.55), (9, 0.4))):
        pts = []
        start = rnd.uniform(-0.6, -0.2)
        for i in range(0, 76):
            a = start + i / 70 * 2 * math.pi
            rr = r + rnd.uniform(-4, 4) + p * 3
            pts.append((cx + rr * math.cos(a), cy + rr * math.sin(a)))
        d = "M" + " L".join(f"{f(x)} {f(y)}" for x, y in pts)
        out.append(f'<path d="{d}" stroke-width="{w}" stroke-opacity="{o}"/>')
    # The A: two legs past the circle, a bar.
    for p, (w, o) in enumerate(((24, 0.95), (12, 0.5))):
        j = lambda: rnd.uniform(-3, 3)
        out.append(f'<path d="M{f(50+j())} {f(292+j())} L{f(150+j())} {f(14+j())} L{f(250+j())} {f(290+j())}" stroke-width="{w}" stroke-opacity="{o}"/>')
        out.append(f'<path d="M{f(76+j())} {f(206+j())} Q150 {f(196+j())} {f(226+j())} {f(204+j())}" stroke-width="{w-4}" stroke-opacity="{o}"/>')
    # Overspray: a mist of dots round the strokes.
    dots = []
    for _ in range(520):
        if rnd.random() < 0.6:
            a = rnd.uniform(0, 2 * math.pi)
            rr = r + rnd.gauss(0, 16)
            x, y = cx + rr * math.cos(a), cy + rr * math.sin(a)
        else:
            t = rnd.random()
            leg = rnd.choice(((50, 292), (250, 290)))
            x = 150 + (leg[0] - 150) * t + rnd.gauss(0, 14)
            y = 14 + (leg[1] - 14) * t + rnd.gauss(0, 14)
        dots.append(f'<circle cx="{f(x)}" cy="{f(y)}" r="{f(rnd.uniform(0.6, 2.2))}"/>')
    # Drips under the bar and the circle's foot.
    drips = []
    for x, y, length in ((92, 214, 46), (178, 212, 70), (150, 276, 30), (236, 282, 22), (60, 260, 34)):
        drips.append(f'<path d="M{x} {y} v{length}" stroke-width="5" stroke-opacity="0.85"/>'
                     f'<circle cx="{x}" cy="{y+length}" r="4.5" fill="#000" stroke="none"/>')
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="300" height="340" viewBox="0 0 300 340">'
            '<g fill="none" stroke="#000" stroke-linecap="round" stroke-linejoin="round">'
            + "".join(out) + "".join(drips) + '</g><g fill="#000" fill-opacity="0.55">' + "".join(dots) + "</g></svg>")


def stencil():
    rnd = random.Random(1983)
    # The ring with four bridges, the A with a bridge at its top and two
    # where the bar meets the legs.
    ring = ('<path d="M150 22 A128 128 0 1 1 149.9 22 Z M150 52 A98 98 0 1 0 150.1 52 Z" fill-rule="evenodd"/>')
    a = ('<path d="M42 300 L136 30 L164 30 L258 300 L220 300 L196 226 L104 226 L80 300 Z M114 194 L186 194 L150 84 Z" fill-rule="evenodd"/>')
    bridges = ''.join(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" transform="rotate({rot} {x+w/2} {y+h/2})"/>'
                      for x, y, w, h, rot in ((144, 14, 12, 46, 0), (144, 240, 12, 46, 0), (14, 144, 46, 12, 0), (240, 144, 46, 12, 0),
                                              (144, 20, 12, 40, 0)))
    mist = "".join(f'<circle cx="{f(rnd.gauss(150, 70))}" cy="{f(rnd.gauss(160, 70))}" r="{f(rnd.uniform(0.5, 1.8))}"/>' for _ in range(260))
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="300" height="320" viewBox="0 0 300 320">'
            '<mask id="m"><rect width="300" height="320" fill="#fff"/><g fill="#000">' + bridges + '</g></mask>'
            '<g mask="url(#m)" fill="#000">' + ring + a + '</g>'
            '<g fill="#000" fill-opacity="0.35">' + mist + '</g></svg>')


def tape():
    rnd = random.Random(1979)
    # A band about 34 wide across the corner of a 120 x 120 square, from the
    # top edge to the right edge (its ends run off the square, as tape
    # wrapped round a box's corner does).
    w = 34

    def along(t, side):
        # A point t of the way along the band's middle, pushed to one side.
        x, y = 30 + 110 * t, -20 + 110 * t
        return x + side * w / 2 / math.sqrt(2), y - side * w / 2 / math.sqrt(2)

    edge_a = [along(i / 8, 1) for i in range(9)]
    edge_b = [along(1 - i / 8, -1) for i in range(9)]
    wobble = lambda p: (p[0] + rnd.uniform(-0.8, 0.8), p[1] + rnd.uniform(-0.8, 0.8))
    pts = [wobble(p) for p in edge_a + edge_b]
    d = "M" + " L".join(f"{f(x)} {f(y)}" for x, y in pts) + " Z"
    weave = "".join(f'<path d="M{f(30 + k * 2.4)} {f(-20 + k * 2.4)} l-40 40"/>' for k in range(-20, 60))
    weave += "".join(f'<path d="M{f(30 + s)} {f(-20 - s)} l120 120"/>' for s in range(-14, 16, 4))
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120" viewBox="0 0 120 120">'
            '<defs><clipPath id="t"><path d="' + d + '"/></clipPath>'
            '<linearGradient id="s" x1="0" y1="1" x2="1" y2="0"><stop offset="0" stop-color="#8b8f96"/>'
            '<stop offset="0.5" stop-color="#b3b7bd"/><stop offset="1" stop-color="#d0d3d8"/></linearGradient></defs>'
            '<path d="' + d + '" fill="#000" fill-opacity="0.35" transform="translate(-2 3)"/>'
            '<path d="' + d + '" fill="url(#s)"/>'
            '<g clip-path="url(#t)" stroke="#5f636a" stroke-width="0.6" stroke-opacity="0.5">' + weave + '</g>'
            '</svg>')


def pins():
    shut = ('<g fill="none" stroke="#e4e6ea" stroke-width="3.2" stroke-linecap="round">'
            '<path d="M10 15 H74 a8 8 0 0 0 0 -10 H18"/><path d="M10 15 a6 6 0 1 1 0 -0.1"/></g>'
            '<rect x="68" y="2" width="16" height="16" rx="3" fill="#b7bac0" stroke="#7d8086"/>')
    opened = ('<g fill="none" stroke="#d9dce1" stroke-width="3.2" stroke-linecap="round">'
              '<path d="M10 15 H76"/><path d="M10 15 a6 6 0 1 1 0 -0.1"/><path d="M10 10 L70 -12"/></g>'
              '<rect x="72" y="7" width="14" height="14" rx="3" fill="#b7bac0" stroke="#7d8086"/>')
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="140" height="90" viewBox="0 0 140 90">'
            '<g transform="translate(14 50) rotate(-18)">' + shut + '</g>'
            '<g transform="translate(46 62) rotate(14)">' + opened + '</g></svg>')


def toner():
    # Photocopier toner: dark and light specks, sparse, for the boxes.
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200" viewBox="0 0 200 200">'
            '<filter id="d" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency="0.75" '
            'numOctaves="2" seed="4" stitchTiles="stitch"/><feColorMatrix values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 3 -1.9"/></filter>'
            '<filter id="l" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency="0.9" '
            'numOctaves="1" seed="9" stitchTiles="stitch"/><feColorMatrix values="0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  0 0 0 2.6 -1.75"/></filter>'
            '<rect width="200" height="200" filter="url(#d)"/><rect width="200" height="200" filter="url(#l)"/></svg>')


def wall():
    # The painted block wall, 1600 x 1000, drawn once and never tiled
    # (#478: "the repeat is obvious"): every block its own shade, chipped,
    # stained and cracked, with old paste and paper where flyers were torn
    # down. Greys; scene.css paints it in the set's wall colour.
    rnd = random.Random(1976)
    bw, bh, gap = 100, 50, 4
    out = ['<rect width="1600" height="1000" fill="#3a3a3a"/>']
    for row in range(0, 1000 // bh + 1):
        off = (bw // 2) * (row % 2) + rnd.randint(-3, 3)
        for col in range(-1, 1600 // bw + 1):
            x, y = col * bw + off, row * bh
            g = int(rnd.triangular(150, 236, 205))
            out.append(f'<rect x="{x + gap / 2}" y="{y + gap / 2}" width="{bw - gap}" height="{bh - gap}" rx="1.5" fill="rgb({g},{g},{g})"/>')
            if rnd.random() < 0.18:
                cx, cy = x + rnd.uniform(10, 90), y + rnd.uniform(8, 42)
                pts = " ".join(f"{f(cx + math.cos(a) * rnd.uniform(3, 11))},{f(cy + math.sin(a) * rnd.uniform(2, 7))}" for a in [k * math.pi / 4 for k in range(8)])
                out.append(f'<polygon points="{pts}" fill="#ffffff" fill-opacity="{f(rnd.uniform(0.12, 0.3))}"/>')
            if rnd.random() < 0.06:
                x0, y0 = x + rnd.uniform(5, 95), y + 2
                d = f"M{f(x0)} {f(y0)}" + "".join(f" l{f(rnd.uniform(-6, 6))} {f(rnd.uniform(6, 12))}" for _ in range(4))
                out.append(f'<path d="{d}" fill="none" stroke="#2a2a2a" stroke-width="1.4" stroke-opacity="0.7"/>')
    # Big stains and damp patches, so no part looks like another.
    for _ in range(14):
        cx, cy, r = rnd.uniform(0, 1600), rnd.uniform(0, 1000), rnd.uniform(90, 260)
        out.append(f'<ellipse cx="{f(cx)}" cy="{f(cy)}" rx="{f(r)}" ry="{f(r * rnd.uniform(0.5, 1.2))}" fill="url(#st)" opacity="{f(rnd.uniform(0.25, 0.6))}"/>')
    # Old paste and torn paper where flyers were ripped down.
    for _ in range(11):
        cx, cy, w, h = rnd.uniform(0, 1560), rnd.uniform(0, 960), rnd.uniform(40, 150), rnd.uniform(30, 120)
        pts = []
        for k in range(14):
            t = k / 14 * 2 * math.pi
            pts.append(f"{f(cx + math.cos(t) * w / 2 * rnd.uniform(0.7, 1))},{f(cy + math.sin(t) * h / 2 * rnd.uniform(0.6, 1))}")
        out.append(f'<polygon points="{" ".join(pts)}" fill="#ffffff" fill-opacity="{f(rnd.uniform(0.18, 0.4))}"/>')
    # Drips of old paint running down from a roller line.
    for _ in range(22):
        x, y, length = rnd.uniform(0, 1600), rnd.uniform(0, 700), rnd.uniform(40, 200)
        out.append(f'<path d="M{f(x)} {f(y)} v{f(length)}" stroke="#ffffff" stroke-opacity="0.16" stroke-width="{f(rnd.uniform(2, 5))}" stroke-linecap="round"/>')
    defs = ('<radialGradient id="st"><stop offset="0" stop-color="#000" stop-opacity="0.5"/>'
            '<stop offset="1" stop-color="#000" stop-opacity="0"/></radialGradient>')
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="1000" viewBox="0 0 1600 1000" preserveAspectRatio="xMidYMid slice">'
            f'<defs>{defs}</defs>' + "".join(out) + "</svg>")


for name, make in (("punk-4-anarchy.svg", anarchy), ("punk-7-toner.svg", toner), ("punk-8-wall.svg", wall), ("punk-4-stencil.svg", stencil),
                   ("punk-5-tape.svg", tape), ("punk-6-pins.svg", pins)):
    text = make()
    assert len(text) < 64 * 1024, (name, len(text))
    (ART / name).write_text(text)
    print(name, len(text))
