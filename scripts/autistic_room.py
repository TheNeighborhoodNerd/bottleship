#!/usr/bin/env python3
"""Draws Autistic Pride's room (#478) into themes/autistic-pride/art/.

A cosy, quiet room at night, drawn as one wide strip along the foot of the
window (1600 x 500, the floor at y 380), in layers that share it so they
line up, each painted in the colour set's own colour by scene.css:

  autistic-2-wood.svg     bed frame, desk and shelves (greys: the shading)
  autistic-2-blanket.svg  a quilted weighted blanket and a pillow
  autistic-2-cat.svg      a cat curled up asleep on the blanket
  autistic-2-plants.svg   a monstera, a trailing pothos and a succulent
  autistic-2-things.svg   pots, noise-cancelling headphones, the desk lamp
  autistic-2-shelf.svg    special interests, in their own colours: books,
                          rocks and crystals, a model rocket, a dinosaur, a
                          model train, a jar of marbles
  autistic-2-shade.svg    the lamp's shade (lit at night)

Symbols: only the infinity sign (themes/autistic-pride/art/autistic-1-
infinity.svg) in gold, rainbow or red. No puzzle pieces, ever.

Run from the repository's top: python3 scripts/autistic_room.py
"""
import math
import random
from pathlib import Path

ART = Path(__file__).resolve().parent.parent / "themes" / "autistic-pride" / "art"
W, H = 1600, 500


def svg(body, defs=""):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" '
            f'preserveAspectRatio="none">' + (f"<defs>{defs}</defs>" if defs else "") + body + "</svg>")


def f(x):
    return f"{x:.1f}".rstrip("0").rstrip(".")


def wood():
    b = []
    # Bed: headboard, base, legs.
    b.append('<path d="M30 372 V226 Q30 206 50 206 H54 Q66 206 66 226 V372 Z" fill="#a8a8a8"/>')
    b.append('<rect x="36" y="214" width="6" height="150" fill="#c4c4c4"/>')
    b.append('<rect x="30" y="330" width="545" height="42" rx="4" fill="#8c8c8c"/>')
    b.append('<rect x="30" y="330" width="545" height="5" fill="#a6a6a6"/>')
    b += [f'<rect x="{x}" y="372" width="16" height="12" fill="#6e6e6e"/>' for x in (42, 550)]
    # Desk.
    b.append('<rect x="1230" y="296" width="340" height="12" fill="#d8d8d8"/>')
    b.append('<rect x="1230" y="308" width="340" height="6" fill="#a0a0a0"/>')
    b += [f'<rect x="{x}" y="314" width="14" height="70" fill="#8a8a8a"/>' for x in (1244, 1542)]
    b.append('<rect x="1430" y="314" width="106" height="38" fill="#b4b4b4"/><circle cx="1483" cy="333" r="4" fill="#6a6a6a"/>')
    # Shelves on the wall above it, on brackets.
    for y in (100, 178, 250):
        b.append(f'<rect x="1290" y="{y}" width="280" height="9" fill="#d0d0d0"/><rect x="1290" y="{y+9}" width="280" height="3" fill="#9a9a9a"/>')
        for x in (1306, 1548):
            b.append(f'<path d="M{x} {y+12} h10 l-10 16 Z" fill="#8a8a8a"/>')
    return svg("".join(b))


def blanket():
    defs = ('<radialGradient id="puff" cx="50%" cy="40%" r="70%"><stop offset="0" stop-color="#f0f0f0"/>'
            '<stop offset="1" stop-color="#bdbdbd"/></radialGradient>'
            '<pattern id="q" width="42" height="19" patternUnits="userSpaceOnUse" x="64" y="296">'
            '<rect width="42" height="19" fill="url(#puff)"/>'
            '<path d="M0 0 H42 M0 0 V19" stroke="#a2a2a2" stroke-width="1.6"/>'
            '<circle cx="0" cy="0" r="2" fill="#8e8e8e"/></pattern>'
            '<linearGradient id="pw" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#d6d6d6"/></linearGradient>')
    b = ['<rect x="72" y="262" width="122" height="44" rx="20" fill="url(#pw)"/>']
    # The blanket over the bed and down its front, its hem in soft waves.
    step = (578 - 64) / 12
    hem = " ".join(f"Q{f(64 + step * (i + 0.5))} {f(358 + (5 if i % 2 else -1))} {f(64 + step * (i + 1))} 352" for i in range(12))
    b.append(f'<path d="M64 300 Q110 296 150 300 Q300 290 574 298 L578 352 H64 Z" fill="url(#q)"/>')
    b.append(f'<path d="M64 352 {hem} L578 352 V346 H64 Z" fill="#bdbdbd"/>')
    # The turned-down edge by the pillow.
    b.append('<path d="M196 296 Q206 292 226 294 L232 352 L204 352 Z" fill="#e6e6e6"/>')
    b.append('<path d="M226 294 L232 352" stroke="#a2a2a2" stroke-width="2"/>')
    return svg("".join(b), defs)


def cat():
    b = []
    # Curled up, nose to tail.
    b.append('<ellipse cx="404" cy="282" rx="60" ry="24" fill="#d6d6d6"/>')
    b += [f'<path d="M{x} {262 + abs(x - 404) * 0.08} q6 12 0 24" fill="none" stroke="#b0b0b0" stroke-width="5" stroke-linecap="round"/>'
          for x in (392, 410, 428, 446)]
    b.append('<path d="M462 290 Q470 312 420 310 Q372 310 352 300" fill="none" stroke="#c4c4c4" stroke-width="13" stroke-linecap="round"/>')
    b.append('<path d="M336 270 L340 250 L352 264 Z M356 262 L368 250 L370 270 Z" fill="#cfcfcf"/>')
    b.append('<path d="M340 266 L341 257 L347 264 Z M359 263 L366 256 L366 266 Z" fill="#9e9e9e"/>')
    b.append('<ellipse cx="354" cy="284" rx="22" ry="19" fill="#e2e2e2"/>')
    b.append('<path d="M341 283 q5 4 10 0 M358 283 q5 4 10 0" fill="none" stroke="#4a4a4a" stroke-width="2" stroke-linecap="round"/>')
    b.append('<path d="M352 292 l2 2 l2 -2 Z" fill="#7a7a7a"/>')
    return svg("".join(b))


def leaf_path(cx, cy, length, width, angle):
    # A leaf from its stem end (cx, cy) along `angle` (degrees, 0 = right).
    a = math.radians(angle)
    ux, uy = math.cos(a), math.sin(a)
    px, py = -uy, ux
    tip = (cx + ux * length, cy + uy * length)
    c1 = (cx + ux * length * 0.3 + px * width, cy + uy * length * 0.3 + py * width)
    c2 = (cx + ux * length * 0.8 + px * width * 0.8, cy + uy * length * 0.8 + py * width * 0.8)
    c3 = (cx + ux * length * 0.8 - px * width * 0.8, cy + uy * length * 0.8 - py * width * 0.8)
    c4 = (cx + ux * length * 0.3 - px * width, cy + uy * length * 0.3 - py * width)
    return (f"M{f(cx)} {f(cy)} C{f(c1[0])} {f(c1[1])} {f(c2[0])} {f(c2[1])} {f(tip[0])} {f(tip[1])} "
            f"C{f(c3[0])} {f(c3[1])} {f(c4[0])} {f(c4[1])} {f(cx)} {f(cy)} Z"), tip


def plants():
    rnd = random.Random(2)
    b = []
    # Monstera in its pot (the pot is in things).
    for (sx, sy, length, width, angle, shade) in ((1172, 328, 120, 44, -112, "#d8d8d8"), (1172, 328, 110, 40, -70, "#c8c8c8"),
                                                  (1172, 328, 96, 36, -150, "#bcbcbc"), (1172, 328, 100, 38, -32, "#d0d0d0"),
                                                  (1172, 328, 128, 46, -92, "#e4e4e4")):
        a = math.radians(angle)
        stem_end = (sx + math.cos(a) * length * 0.55, sy + math.sin(a) * length * 0.55)
        b.append(f'<path d="M{sx} {sy} L{f(stem_end[0])} {f(stem_end[1])}" stroke="#9a9a9a" stroke-width="4"/>')
        d, tip = leaf_path(stem_end[0], stem_end[1], length * 0.75, width, angle + rnd.uniform(-10, 10))
        b.append(f'<path d="{d}" fill="{shade}"/>')
        b.append(f'<path d="M{f(stem_end[0])} {f(stem_end[1])} L{f(tip[0])} {f(tip[1])}" stroke="#8c8c8c" stroke-width="1.6"/>')
        # The monstera's holes: small dark slits either side of the vein.
        for k in (0.4, 0.62):
            mx, my = stem_end[0] + (tip[0] - stem_end[0]) * k, stem_end[1] + (tip[1] - stem_end[1]) * k
            nx, ny = -(tip[1] - stem_end[1]), tip[0] - stem_end[0]
            n = math.hypot(nx, ny)
            for side in (1, -1):
                ex, ey = mx + side * nx / n * width * 0.5, my + side * ny / n * width * 0.5
                ix, iy = mx + side * nx / n * width * 0.25, my + side * ny / n * width * 0.25
                b.append(f'<path d="M{f(ex)} {f(ey)} L{f(ix)} {f(iy)}" stroke="#8a8a8a" stroke-width="3" stroke-linecap="round"/>')
    # Pothos trailing from the top shelf.
    for vine, (x0, length) in enumerate(((1520, 150), (1532, 118), (1544, 170))):
        pts = [(x0 + math.sin(t / 22 + vine) * 8, 92 + t) for t in range(0, length, 6)]
        b.append('<path d="M' + " L".join(f"{f(x)} {f(y)}" for x, y in pts) + '" fill="none" stroke="#9a9a9a" stroke-width="2"/>')
        for i, (x, y) in enumerate(pts[2::3]):
            side = 1 if i % 2 else -1
            d, _ = leaf_path(x, y, 15, 7, 90 + side * 55)
            b.append(f'<path d="{d}" fill="{"#d8d8d8" if i % 2 else "#c2c2c2"}"/>')
    for i in range(7):
        d, _ = leaf_path(1532, 74, 18, 8, -160 + i * 23)
        b.append(f'<path d="{d}" fill="#d0d0d0"/>')
    # A succulent on the desk.
    for i in range(7):
        d, _ = leaf_path(1423, 286, 13, 5, -170 + i * 27)
        b.append(f'<path d="{d}" fill="#dadada"/>')
    return svg("".join(b))


def things():
    b = []
    # Pots.
    b.append('<path d="M1136 326 H1208 L1200 384 H1144 Z" fill="#bdbdbd"/><rect x="1132" y="322" width="80" height="10" rx="3" fill="#d8d8d8"/>')
    b.append('<path d="M1514 72 H1552 L1548 100 H1518 Z" fill="#c4c4c4"/>')
    b.append('<path d="M1410 286 H1436 L1433 296 H1413 Z" fill="#c4c4c4"/>')
    # Noise-cancelling headphones lying on the desk.
    b.append('<path d="M1316 284 Q1316 244 1354 244 Q1392 244 1392 284" fill="none" stroke="#9a9a9a" stroke-width="7" stroke-linecap="round"/>')
    b.append('<path d="M1322 270 Q1324 252 1354 252 Q1384 252 1386 270" fill="none" stroke="#c8c8c8" stroke-width="3"/>')
    for x in (1314, 1394):
        b.append(f'<ellipse cx="{x}" cy="284" rx="14" ry="12" fill="#7a7a7a"/><ellipse cx="{x}" cy="282" rx="9" ry="7" fill="#a4a4a4"/>')
    # A mug.
    b.append('<rect x="1250" y="272" width="22" height="24" rx="3" fill="#cfcfcf"/><path d="M1272 278 q9 0 9 7 q0 7 -9 7" fill="none" stroke="#cfcfcf" stroke-width="3"/>')
    # The desk lamp: base, arm, joints.
    b.append('<ellipse cx="1500" cy="294" rx="28" ry="5" fill="#8a8a8a"/>')
    b.append('<path d="M1500 292 L1474 236 L1516 192" fill="none" stroke="#9c9c9c" stroke-width="6" stroke-linejoin="round" stroke-linecap="round"/>')
    b += [f'<circle cx="{x}" cy="{y}" r="5" fill="#7a7a7a"/>' for x, y in ((1500, 290), (1474, 236), (1516, 192))]
    return svg("".join(b))


RAINBOW = ["#c8524c", "#d98a3a", "#d9b53e", "#5f9e58", "#4f86c0", "#8a62b8"]


def shelf():
    rnd = random.Random(7)
    b = []
    # Top shelf: books standing, then a bookend.
    x = 1300
    i = 0
    while x < 1488:
        w = rnd.choice((13, 15, 17, 19, 22))
        h = rnd.randint(44, 60)
        colour = RAINBOW[i % 6]
        b.append(f'<rect x="{x}" y="{100-h}" width="{w}" height="{h}" fill="{colour}"/>')
        b.append(f'<rect x="{x+2}" y="{100-h+6}" width="{w-4}" height="3" fill="#ffffff" fill-opacity="0.45"/>')
        b.append(f'<rect x="{x+2}" y="{100-14}" width="{w-4}" height="2" fill="#000000" fill-opacity="0.25"/>')
        x += w + 1
        i += 1
    # Middle shelf: a geode, crystals, pebbles, a model rocket, a dinosaur.
    b.append('<path d="M1300 178 A24 24 0 0 1 1348 178 Z" fill="#8a8580"/><path d="M1306 178 A18 18 0 0 1 1342 178 Z" fill="#9a6fc4"/>')
    b += [f'<circle cx="{f(1324 + math.cos(a) * 11)}" cy="{f(178 - abs(math.sin(a)) * 11)}" r="3" fill="#e4d2ff"/>' for a in [math.pi * k / 6 for k in range(1, 6)]]
    for px, h, c in ((1360, 34, "#c7b5ef"), (1372, 46, "#e9e2ff"), (1384, 30, "#b39ddd"), (1394, 22, "#d9c8ff")):
        b.append(f'<path d="M{px-6} 178 L{px-5} {178-h+8} L{px} {178-h} L{px+5} {178-h+8} L{px+6} 178 Z" fill="{c}"/>')
    for px, r, c in ((1414, 9, "#9d9389"), (1430, 7, "#b8ab9d"), (1422, 6, "#7f776f")):
        b.append(f'<ellipse cx="{px}" cy="{178-r*0.7}" rx="{r}" ry="{r*0.7}" fill="{c}"/>')
    b.append('<path d="M1466 178 V128 Q1472 106 1478 128 V178 Z" fill="#ececec"/><path d="M1466 178 L1458 178 L1466 160 Z M1478 178 L1486 178 L1478 160 Z" fill="#c8524c"/>'
             '<circle cx="1472" cy="140" r="3.5" fill="#4f86c0"/><path d="M1466 128 Q1472 106 1478 128 Z" fill="#c8524c"/>')
    b.append('<path d="M1500 178 Q1500 160 1512 156 Q1524 152 1530 160 L1546 138 Q1552 132 1556 138 L1552 142 L1536 166 Q1540 172 1538 178 L1532 178 L1530 170 L1514 170 L1512 178 L1506 178 L1506 170 Q1500 172 1494 178 Z" fill="#5f9e58"/>')
    # Bottom shelf: books lying in a stack, a model train, a jar of marbles.
    for k, c in enumerate(("#8a62b8", "#4f86c0", "#d9b53e", "#c8524c")):
        b.append(f'<rect x="{1300 + k*3}" y="{241 - k*9}" width="{78 - k*6}" height="9" fill="{c}"/>')
    b.append('<rect x="1398" y="226" width="48" height="16" rx="2" fill="#2f5f8a"/><rect x="1446" y="216" width="22" height="26" rx="2" fill="#c8524c"/>'
             '<rect x="1404" y="216" width="8" height="10" fill="#3a3a3a"/><rect x="1450" y="220" width="14" height="8" fill="#f2e7b0"/>')
    b += [f'<circle cx="{x}" cy="245" r="5" fill="#2a2a2a"/>' for x in (1408, 1424, 1440, 1458)]
    b.append('<rect x="1496" y="216" width="30" height="34" rx="6" fill="#e8f0f4" fill-opacity="0.55"/><rect x="1498" y="212" width="26" height="5" fill="#a0a0a0"/>')
    b += [f'<circle cx="{1502 + (k % 4) * 6}" cy="{246 - (k // 4) * 6}" r="3" fill="{RAINBOW[k % 6]}"/>' for k in range(12)]
    return svg("".join(b))


def shade():
    defs = ('<linearGradient id="s" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#d0d0d0"/>'
            '<stop offset="0.7" stop-color="#ffffff"/></linearGradient>')
    body = ('<path d="M1506 180 L1534 170 L1566 214 Q1546 228 1514 226 Z" fill="url(#s)"/>'
            '<path d="M1514 226 Q1546 228 1566 214" fill="none" stroke="#ffffff" stroke-width="3"/>')
    return svg(body, defs)


for name, make in (("autistic-2-wood.svg", wood), ("autistic-2-blanket.svg", blanket), ("autistic-2-cat.svg", cat),
                   ("autistic-2-plants.svg", plants), ("autistic-2-things.svg", things), ("autistic-2-shelf.svg", shelf),
                   ("autistic-2-shade.svg", shade)):
    text = make()
    assert len(text) < 64 * 1024, (name, len(text))
    assert "<script" not in text and "<animate" not in text
    (ART / name).write_text(text)
    print(name, len(text))
