#!/usr/bin/env python3
"""Brings Pride's people and town into themes/pride/art/ (#478, v2).

The user, 2026-12-06: "from now on I prefer human made art. If you can
find assets online and get those use them." These replace the club crowd,
the DJ, the parade and the town that were drawn in code. All from
OpenClipart, public domain (CC0 1.0); see THIRD-PARTY-NOTICES.md:

  "Disco Dancer" and "Disco Dancer 1" to "5" by Merlin2525 (173767,
      173762 to 173766): six dancers, in silhouette.
  "protest march" by worker (213878): marchers with flags and placards.
  "Cityscape By Rani26 Silhouette" by GDJ (315408): the town.

Each is first made smaller with svgo (precision 0: these are drawn in
large units, so nothing visible changes) and cropped to its own bounds;
then placed:

  pride-2-crowd-a.svg, -b.svg  the club crowd, 1440 x 200: twelve dancers
                               in a row, every other one mirrored. -b has
                               each dancer in another dancer's pose, so the
                               two frames (scene.css swaps them on the
                               beat) make the floor dance.
  pride-2-dj.svg               the DJ behind the booth, 220 x 170, an arm
                               in the air (Disco Dancer 4).
  pride-2-parade-a.svg, -b.svg the march, 1440 x 200: the marchers three
                               times along the route; -b a step higher,
                               so they bob as they go.
  pride-2-town.svg             the skyline, 170 tall, in a soft lilac that
                               sits behind every day set's sky.

Needs rsvg-convert (librsvg), Pillow and svgo 3 (run with npx). Run from
the repository's top:
  python3 -I scripts/pride_openclipart.py DIR
where DIR holds the downloads as oc<id>.svg.
"""
import io
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

ART = Path(__file__).resolve().parent.parent / "themes" / "pride" / "art"
SRC = Path(sys.argv[1])
DANCERS = [173762, 173763, 173764, 173765, 173766, 173767]
MARCH, TOWN = 213878, 315408


def small(oc):
    """The picture after svgo, with its viewBox cropped to what is drawn,
    and its inner markup with no fills of its own (so <use> colours it)."""
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "o.svg"
        subprocess.run(["npx", "--yes", "svgo@3", "-q", "-p", "0", "--multipass",
                        "-i", str(SRC / f"oc{oc}.svg"), "-o", str(out)], check=True)
        text = out.read_text(encoding="utf-8")
    head = re.search(r"<svg\b[^>]*>", text).group(0)
    found = re.search(r'viewBox="([^"]+)"', head)
    if found:
        vb = [float(v) for v in found.group(1).replace(",", " ").split()]
    else:  # only a width and a height
        size = [float(re.search(rf'\s{k}="([\d.]+)', head).group(1)) for k in ("width", "height")]
        vb = [0.0, 0.0, *size]
    png = subprocess.run(["rsvg-convert", "-w", "2000", "-b", "none", "-"], input=text.encode(),
                         check=True, capture_output=True).stdout
    im = Image.open(io.BytesIO(png))
    x0, y0, x1, y1 = im.split()[3].getbbox()
    s = vb[2] / im.width
    box = (vb[0] + x0 * s, vb[1] + y0 * s, (x1 - x0) * s, (y1 - y0) * s)
    inner = re.sub(r"^.*?<svg\b[^>]*>|</svg>\s*$", "", text, flags=re.S)
    inner = re.sub(r'\s(?:fill|stroke|style|id)="[^"]*"', "", inner)
    return box, inner


def symbol(sid, oc):
    (x, y, w, h), inner = small(oc)
    return (f'<symbol id="{sid}" viewBox="{x:.0f} {y:.0f} {w:.0f} {h:.0f}">{inner}</symbol>', w / h)


def num(v):
    return f"{v:.1f}".rstrip("0").rstrip(".")


def svg(view, defs, body):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}"><defs>{"".join(defs)}</defs>'
            f"{body}</svg>\n")


def check(name, text):
    lower = text.lower()
    for banned in ("<script", "<animate", "<foreignobject", "href=\"http", "@import", "@keyframes", "<image"):
        assert banned not in lower, (name, banned)
    assert len(text.encode()) <= 64 * 1024, (name, len(text.encode()))


def crowd(defs, aspects, shift, fill):
    # Twelve slots across 1440, feet on the floor, heights and nudges fixed
    # (not random) so both frames line up.
    heights = [188, 176, 194, 170, 184, 192, 174, 190, 180, 196, 172, 186]
    nudges = [0, 14, -10, 8, -14, 6, 12, -6, 10, -12, 4, -8]
    body = []
    for i in range(12):
        d = (i + shift) % 6
        h = heights[i]
        w = h * aspects[d]
        cx = 60 + 120 * i + nudges[i]
        flip = f"translate({num(2 * cx)} 0) scale(-1 1) " if i % 2 else ""
        body.append(f'<use href="#d{d}" transform="{flip}" x="{num(cx - w / 2)}" y="{200 - h}" '
                    f'width="{num(w)}" height="{h}"/>')
    return svg("0 0 1440 200", defs, f'<g fill="{fill}">{"".join(body)}</g>')


def main():
    files = {}
    dancer_defs, aspects = [], []
    for i, oc in enumerate(DANCERS):
        sym, a = symbol(f"d{i}", oc)
        dancer_defs.append(sym)
        aspects.append(a)
    crowd_fill = "#170b22"
    files["pride-2-crowd-a.svg"] = crowd(dancer_defs, aspects, 0, crowd_fill)
    files["pride-2-crowd-b.svg"] = crowd(dancer_defs, aspects, 3, crowd_fill)
    # The DJ: Disco Dancer 4, its arm up, its lower half behind the booth.
    sym, a = symbol("dj", DANCERS[3])
    h = 168
    files["pride-2-dj.svg"] = svg("0 0 220 170", [sym],
                                  f'<use href="#dj" fill="{crowd_fill}" x="{num(110 - h * a / 2)}" y="2" '
                                  f'width="{num(h * a)}" height="{h}"/>')
    # The march: three groups along the route, the middle one mirrored.
    sym, a = symbol("m", MARCH)
    h = 186
    w = h * a
    gap = (1440 - 3 * w) / 3
    for name, lift in (("a", 0), ("b", -4)):
        body = []
        for k in range(3):
            x = gap / 2 + k * (w + gap)
            flip = f"translate({num(2 * x + w)} 0) scale(-1 1) " if k % 2 else ""
            body.append(f'<use href="#m" transform="{flip}" x="{num(x)}" y="{200 - h + lift}" '
                        f'width="{num(w)}" height="{h}"/>')
        files[f"pride-2-parade-{name}.svg"] = svg("0 0 1440 200", [sym], f'<g fill="#3b1752">{"".join(body)}</g>')
    # The town: the skyline, 160 tall, across the whole width (it repeats).
    sym, a = symbol("t", TOWN)
    h = 160
    w = h * a
    files["pride-2-town.svg"] = svg(f"0 0 {num(w)} 170", [sym], f'<use href="#t" fill="#c4b0de" y="10" width="{num(w)}" height="{h}"/>')
    for name, text in files.items():
        check(name, text)
        (ART / name).write_text(text, encoding="utf-8")
        print(name, len(text.encode()))


main()
