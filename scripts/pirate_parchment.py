#!/usr/bin/env python3
"""Draws Pirate's parchment and cabin pictures into themes/pirate/art/ (#478,
second round).

2026-12-06: "The ship is the only difference." The whole UI should read
as parchment (aged paper, burnt and torn edges, inked borders and rules,
map details on cards and panels), and there should be a dark variant (a
ship's cabin by lantern: dark wood and an aged chart).

None of this is drawn by hand: paper grain and wood grain are SVG noise
(feTurbulence), and the chart's lines are the straight rhumb lines and
ticked border of an old portolan chart, laid out by rule. Each picture is
one large sheet laid with `cover`, so nothing repeats.

  pirate-3-paper.svg  greys: the paper's uneven tone, a few water stains, the creases
                      of a chart folded in three, and a darker rim. Laid
                      over the paper colour with `multiply`.
  pirate-3-grain.svg  the paper's fibres: a small seamless tile of fine
                      noise, so it stays fine however tall the page.
  pirate-3-chart.svg  black lines: two wind roses' 32 rhumb lines each, and
                      a ticked border (a neatline with degree marks). Used
                      as a mask, tinted with the ink at low strength.
  pirate-3-cabin.svg  greys: the cabin wall, upright planks of different
                      widths and shades, each with its own wood grain, the
                      seams between them and the nails. Laid over the wood
                      colour with `multiply`.

Run from the repository's top: python3 -I scripts/pirate_parchment.py
"""
import math
import random
from pathlib import Path

ART = Path(__file__).resolve().parent.parent / "themes" / "pirate" / "art"


def n(v):
    return f"{v:.0f}" if abs(v - round(v)) < 0.05 else f"{v:.1f}"


def paper():
    w, h = 1600, 1000
    rnd = random.Random(11)
    stains = []
    for _ in range(4):
        x, y = rnd.uniform(80, w - 80), rnd.uniform(60, h - 60)
        r = rnd.uniform(60, 170)
        grey = rnd.randint(228, 240)
        stains.append(f'<ellipse cx="{n(x)}" cy="{n(y)}" rx="{n(r)}" ry="{n(r * rnd.uniform(0.6, 1))}" '
                      f'fill="rgb({grey},{grey},{grey})" filter="url(#blot)" opacity="0.7"/>')
        # A tide mark round some of them.
        if rnd.random() < 0.5:
            stains.append(f'<ellipse cx="{n(x)}" cy="{n(y)}" rx="{n(r * 1.02)}" ry="{n(r * 0.8)}" fill="none" '
                          f'stroke="rgb(210,210,210)" stroke-width="2.5" filter="url(#blot)" opacity="0.5"/>')
    # Folds: one across, two down (a chart folded in three, then in half).
    folds = []
    for x in (w / 3, 2 * w / 3):
        folds.append(f'<path d="M{n(x)} 0 L{n(x + rnd.uniform(-6, 6))} {h}" stroke="#c4c4c4" stroke-width="3" filter="url(#soft)"/>'
                     f'<path d="M{n(x + 3)} 0 L{n(x + 3)} {h}" stroke="#ffffff" stroke-width="2" opacity="0.7" filter="url(#soft)"/>')
    y = h / 2
    folds.append(f'<path d="M0 {n(y)} L{w} {n(y + rnd.uniform(-5, 5))}" stroke="#c4c4c4" stroke-width="3" filter="url(#soft)"/>'
                 f'<path d="M0 {n(y + 3)} L{w} {n(y + 3)}" stroke="#ffffff" stroke-width="2" opacity="0.7" filter="url(#soft)"/>')
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" preserveAspectRatio="none">'
            '<defs>'
            # Mottling: broad, uneven tone (the fibres are pirate-3-grain).
            '<filter id="mottle" x="0" y="0" width="100%" height="100%">'
            '<feTurbulence type="fractalNoise" baseFrequency="0.006" numOctaves="4" seed="9"/>'
            '<feColorMatrix type="matrix" values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0.3 0 0 0 -0.12"/>'
            '</filter>'
            '<filter id="blot" x="-30%" y="-30%" width="160%" height="160%"><feTurbulence type="fractalNoise" baseFrequency="0.03" numOctaves="2" seed="3"/>'
            '<feDisplacementMap in="SourceGraphic" scale="40"/><feGaussianBlur stdDeviation="6"/></filter>'
            '<filter id="soft"><feGaussianBlur stdDeviation="1.5"/></filter>'
            '<radialGradient id="rim" cx="50%" cy="50%" r="72%"><stop offset="0.62" stop-color="#ffffff"/>'
            '<stop offset="0.9" stop-color="#cfcfcf"/><stop offset="1" stop-color="#9c9c9c"/></radialGradient>'
            '</defs>'
            f'<rect width="{w}" height="{h}" fill="url(#rim)"/>'
            + "".join(stains) + "".join(folds) +
            f'<rect width="{w}" height="{h}" fill="#000" filter="url(#mottle)"/>'
            '</svg>')


def grain():
    # Paper fibres: fine noise on a small tile that joins up seamlessly
    # (stitchTiles), so it keeps its size however tall the page is.
    s = 320
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{s}" height="{s}" viewBox="0 0 {s} {s}">'
            '<filter id="f" x="0" y="0" width="100%" height="100%">'
            '<feTurbulence type="fractalNoise" baseFrequency="0.75 0.5" numOctaves="2" seed="4" stitchTiles="stitch"/>'
            '<feColorMatrix type="matrix" values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0.22 0 0 0 -0.04"/></filter>'
            f'<rect width="{s}" height="{s}" fill="#fff"/><rect width="{s}" height="{s}" fill="#000" filter="url(#f)"/></svg>')


def chart():
    w, h = 1600, 1000
    lines = []
    # Two wind roses (the portolan's hubs), 32 lines each, long enough to
    # cross the sheet; every fourth line (the eight winds) a little bolder.
    for cx, cy in ((520, 430), (1180, 610)):
        for k in range(32):
            a = 2 * math.pi * k / 32
            x2, y2 = cx + math.cos(a) * 2000, cy + math.sin(a) * 2000
            lines.append((k % 4 == 0, f"M{cx} {cy}L{n(x2)} {n(y2)}"))
    bold = "".join(d for b, d in lines if b)
    thin = "".join(d for b, d in lines if not b)
    # A neatline and ticks every degree, bolder every fifth.
    m = 26
    ticks = []
    for i in range(0, 61):
        x = m + (w - 2 * m) * i / 60
        t = 14 if i % 5 == 0 else 7
        ticks.append(f"M{n(x)} {m}v{t}M{n(x)} {h - m}v-{t}")
    for i in range(0, 39):
        y = m + (h - 2 * m) * i / 38
        t = 14 if i % 5 == 0 else 7
        ticks.append(f"M{m} {n(y)}h{t}M{w - m} {n(y)}h-{t}")
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" preserveAspectRatio="xMidYMid slice">'
            '<defs><clipPath id="in"><rect x="{0}" y="{0}" width="{1}" height="{2}"/></clipPath></defs>'.format(m, w - 2 * m, h - 2 * m)
            + f'<g fill="none" stroke="#000" clip-path="url(#in)"><path d="{thin}" stroke-width="0.8"/><path d="{bold}" stroke-width="1.6"/></g>'
            + f'<g fill="none" stroke="#000"><rect x="{m}" y="{m}" width="{w - 2 * m}" height="{h - 2 * m}" stroke-width="2.5"/>'
            + f'<rect x="{m - 8}" y="{m - 8}" width="{w - 2 * m + 16}" height="{h - 2 * m + 16}" stroke-width="1"/>'
            + f'<path d="{"".join(ticks)}" stroke-width="1.2"/></g></svg>')


def cabin():
    w, h = 1600, 1000
    rnd = random.Random(21)
    boards, seams, nails = [], [], []
    x = 0
    i = 0
    while x < w:
        bw = rnd.uniform(95, 150)
        grey = rnd.randint(170, 235)
        seed = rnd.randint(1, 99)
        boards.append(f'<filter id="g{i}" x="0" y="0" width="100%" height="100%">'
                      f'<feTurbulence type="fractalNoise" baseFrequency="{rnd.uniform(0.035, 0.06):.3f} 0.0016" numOctaves="4" seed="{seed}"/>'
                      '<feColorMatrix type="matrix" values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  1.6 0 0 0 -0.55"/></filter>'
                      f'<rect x="{n(x)}" y="0" width="{n(bw)}" height="{h}" fill="rgb({grey},{grey},{grey})"/>'
                      f'<rect x="{n(x)}" y="0" width="{n(bw)}" height="{h}" fill="#000" filter="url(#g{i})"/>')
        seams.append(f"M{n(x)} 0V{h}")
        for y in (rnd.uniform(60, 110), rnd.uniform(870, 940)):
            nails.append(f'<circle cx="{n(x + bw / 2 + rnd.uniform(-6, 6))}" cy="{n(y)}" r="4"/>')
        x += bw
        i += 1
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" preserveAspectRatio="xMidYMid slice">'
            '<defs>' + "".join(b.split("<rect", 1)[0] for b in boards) + '</defs>'
            + "".join("<rect" + b.split("<rect", 1)[1] for b in boards)
            + f'<path d="{"".join(seams)}" stroke="#1a1a1a" stroke-width="4" fill="none"/>'
            + f'<path d="{"".join(seams)}" stroke="#5a5a5a" stroke-width="1" fill="none" transform="translate(3 0)"/>'
            + f'<g fill="#2a2a2a">{"".join(nails)}</g></svg>')


def main():
    for name, text in (("pirate-3-paper.svg", paper()), ("pirate-3-grain.svg", grain()), ("pirate-3-chart.svg", chart()), ("pirate-3-cabin.svg", cabin())):
        assert len(text) < 64 * 1024, (name, len(text))
        assert "<script" not in text and "<animate" not in text
        (ART / name).write_text(text)
        print(name, len(text))


main()
