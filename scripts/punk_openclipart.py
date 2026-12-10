#!/usr/bin/env python3
"""Brings Punk's anarchy marks into themes/punk/art/ (#478, v2).

The user, 2026-12-06: "from now on I prefer human made art. If you can
find assets online and get those use them." These replace the two marks
that were drawn in code. From OpenClipart, public domain (CC0 1.0); see
THIRD-PARTY-NOTICES.md:

  punk-4-anarchy.svg  "Circle A - Red Version" by j4p4n (352583): sprayed,
                      with drips.
  punk-4-stencil.svg  "Aranchy" by Steren (6583): brush-painted.

scene.css uses both as masks (the colour comes from the set), so each is
only made smaller with svgo and cropped to what is drawn; nothing in a
drawing changes. Needs svgo 3 (run with npx) and rsvg-convert. Run from
the repository's top:
  python3 -I scripts/punk_openclipart.py SPRAYED.svg PAINTED.svg
"""
import io
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

ART = Path(__file__).resolve().parent.parent / "themes" / "punk" / "art"


def tidy(src):
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "o.svg"
        subprocess.run(["npx", "--yes", "svgo@3", "-q", "-p", "1", "--multipass", "-i", src, "-o", str(out)],
                       check=True)
        text = out.read_text(encoding="utf-8")
    head = re.search(r"<svg\b[^>]*>", text).group(0)
    found = re.search(r'viewBox="([^"]+)"', head)
    if found:
        vb = [float(v) for v in found.group(1).replace(",", " ").split()]
    else:  # only a width and a height
        vb = [0.0, 0.0, *(float(re.search(rf'\s{k}="([\d.]+)', head).group(1)) for k in ("width", "height"))]
    png = subprocess.run(["rsvg-convert", "-w", "1500", "-"], input=text.encode(), check=True,
                         capture_output=True).stdout
    im = Image.open(io.BytesIO(png))
    x0, y0, x1, y1 = im.split()[3].getbbox()
    s = vb[2] / im.width
    view = f"{vb[0] + x0 * s:.0f} {vb[1] + y0 * s:.0f} {(x1 - x0) * s:.0f} {(y1 - y0) * s:.0f}"
    text = text.replace(head, f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}">', 1)
    lower = text.lower()
    for banned in ("<script", "<animate", "<foreignobject", "href=\"http", "@import", "<image", "@keyframes"):
        assert banned not in lower, banned
    assert not re.search(r"\son[a-z]+\s*=", lower)
    assert len(text.encode()) <= 64 * 1024, len(text.encode())
    return text.rstrip() + "\n"


for name, src in (("punk-4-anarchy.svg", sys.argv[1]), ("punk-4-stencil.svg", sys.argv[2])):
    out = tidy(src)
    (ART / name).write_text(out, encoding="utf-8")
    print(name, len(out.encode()))
