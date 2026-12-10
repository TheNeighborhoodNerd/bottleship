#!/usr/bin/env python3
"""Brings Pirate's ship, flag and skull into themes/pirate/art/ (#478, v2).

The user, 2026-12-06: "from now on I prefer human made art. If you can
find assets online and get those use them." These replace the ship, crew,
flag and skull that were drawn in code. All three are from OpenClipart,
public domain (CC0 1.0); see THIRD-PARTY-NOTICES.md:

  pirate-4-ship.svg   "Tall Ship" by Last-Dino (openclipart.org/detail/104821):
                      a full-rigged ship in silhouette. Cropped to the ship
                      (its page had empty room round it): 489 x 333 units,
                      the waterline about 94 % down.
  pirate-4-flag.svg   "Jolly Roger" by zeimusu (openclipart.org/detail/49243).
  pirate-4-skull.svg  "Skull 07" by liftarn (openclipart.org/detail/1011),
                      used as a mask for the corners of the chart.

This only tidies the files: it drops the XML prolog, comments, the
editor's metadata and settings (Inkscape, Sodipodi, RDF), and rounds
numbers, and checks each against the scene rules (no script, nothing
fetched, under 64 KB). Nothing in the drawings changes.

Run from the repository's top, with the downloaded files:
  python3 -I scripts/pirate_openclipart.py SHIP.svg FLAG.svg SKULL.svg
"""
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ART = Path(__file__).resolve().parent.parent / "themes" / "pirate" / "art"

# The ship's own bounds on its page (measured from a render).
SHIP_VIEWBOX = "291 155 505 348"


def tidy_number(v):
    out = f"{v:.4f}" if abs(v) < 2 else f"{v:.1f}"
    out = out.rstrip("0").rstrip(".")
    return out if out not in ("", "-0", "-") else "0"


SVG = "http://www.w3.org/2000/svg"
XLINK = "http://www.w3.org/1999/xlink"


def tidy(text, viewbox=None):
    # Parsed, not pattern-matched: the editor's elements (Inkscape,
    # Sodipodi, the RDF metadata) and attributes in other namespaces go;
    # only SVG and xlink stay.
    ET.register_namespace("", SVG)
    ET.register_namespace("xlink", XLINK)
    root = ET.fromstring(text.encode("utf-8"))
    for parent in list(root.iter()):
        for child in list(parent):
            tag = child.tag if isinstance(child.tag, str) else ""
            if not tag.startswith("{%s}" % SVG) or tag == "{%s}metadata" % SVG:
                parent.remove(child)
    for el in root.iter():
        for key in list(el.attrib):
            if key.startswith("{") and not key.startswith("{%s}" % XLINK):
                del el.attrib[key]
            elif key in ("id", "version", "{http://www.w3.org/XML/1998/namespace}space", "enable-background"):
                del el.attrib[key]
    if viewbox:
        for key in ("width", "height"):
            root.attrib.pop(key, None)
        root.set("viewBox", viewbox)
    out = ET.tostring(root, encoding="unicode")
    out = re.sub(r"-?\d*\.\d+", lambda m: tidy_number(float(m.group(0))), out)
    out = re.sub(r"\s+", " ", out).replace("> <", "><").strip()
    lower = out.lower()
    for banned in ("<script", "<animate", "<foreignobject", "href=\"http", "@import", "<image"):
        assert banned not in lower, banned
    assert not re.search(r"\son[a-z]+\s*=", lower)
    assert len(out.encode()) < 64 * 1024, len(out.encode())
    return out + "\n"


def main():
    ship, flag, skull = (Path(p).read_text(encoding="utf-8") for p in sys.argv[1:4])
    for name, text in (
        ("pirate-4-ship.svg", tidy(ship, SHIP_VIEWBOX)),
        ("pirate-4-flag.svg", tidy(flag)),
        ("pirate-4-skull.svg", tidy(skull)),
    ):
        (ART / name).write_text(text, encoding="utf-8")
        print(name, len(text.encode()))


main()
