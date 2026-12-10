"""Writes the Pirate scene's pictures into themes/pirate/art/ (#478).

2026-12-04: the old Pirate theme read as "vaguely nautical", with no skull
and crossbones and no Jolly Roger. This is the new one: a pirate ship with
black, tattered sails under the moon, a Jolly Roger flying from the main
mast, and a crew that shows as skeletons whenever the moon comes out from
behind the clouds. The mood is the old pirate films' (aged gold, parchment,
moonlit skeleton crews, fog, black sails); the ship, the flag and the crew
are our own drawings.

The ship is drawn in greys with a texture made by an
SVG noise filter (wood grain on the hull, weave on the sails). The page lays
the colour set's own colours over the greys with a blend mode (multiply), so
the same pictures work in every colour set. Pictures used as masks only
(the moonlit edges, the skeletons) are plain white shapes.

  pirate-2-hull.svg     hull, masts, yards, rigging, the wheel, the crew's
                        hats and cutlasses (always seen)
  pirate-2-sails.svg    the tattered sails
  pirate-2-crew.svg     the crew as people (seen while the moon is hidden)
  pirate-2-bones.svg    the same crew as skeletons (seen in the moonlight)
  pirate-2-rim.svg      where the moonlight catches the sails and the hull
  pirate-2-flag.svg     the Jolly Roger, 12 frames of it waving, side by side
  pirate-2-cloud.svg    the cloud bank that drifts over the moon
  pirate-2-clouds.svg   thin clouds that repeat side to side
  pirate-2-fog.svg      fog on the water, repeating side to side
  pirate-2-stars.svg    stars, repeating
  pirate-2-skull.svg    a small skull and crossbones, for the page corners
  pirate-2-planks.svg   wood planks for the top bar and the menu
  pirate-2-coin.svg     a gold coin, for list bullets
  pirate-2-cutlass.svg  a cutlass, for the settings menu
  pirate-2-route.svg    the treasure map's dotted route, ending in an X
  pirate-2-x.svg        the X that marks where you are, in the menu

The ship's box is 600 x 520 units, waterline at y=440; the flag frame is
120 x 80. Fixed seeds, so every run draws the same pictures.

Run: python3 -I scripts/pirate_scene.py
A changed picture needs a new number in its name (scene.css, pirate.rs).
"""
import math
import os
import random

OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "themes", "pirate", "art")
N = 2
W, H = 600, 520


def num(v):
    s = f"{v:.1f}"
    if s.endswith(".0"):
        s = s[:-2]
    if s.startswith("0.") and len(s) > 2:
        s = s[1:]
    elif s.startswith("-0."):
        s = "-" + s[2:]
    return s


def grey(level):
    v = max(0, min(255, round(level * 255)))
    return f"#{v:02x}{v:02x}{v:02x}"


def svg(body, defs="", view=f"0 0 {W} {H}", aspect="none"):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}" preserveAspectRatio="{aspect}">'
        f"<defs>{defs}</defs>{body}</svg>\n"
    )


def pts(points):
    return " ".join(f"{num(x)} {num(y)}" for x, y in points)


def poly(points):
    return "M" + pts(points) + "Z"


def texture(fid, grain, blotch, low, high, seed, w=W, h=H):
    """Multiplies the shapes by a noise of greys between low and high: fine
    grain times larger blotches. Alpha is kept."""
    span = high - low
    return (
        f'<filter id="{fid}" x="0" y="0" width="{w}" height="{h}" filterUnits="userSpaceOnUse" color-interpolation-filters="sRGB">'
        f'<feTurbulence type="fractalNoise" baseFrequency="{grain}" numOctaves="2" seed="{seed}" result="g"/>'
        f'<feTurbulence type="fractalNoise" baseFrequency="{blotch}" numOctaves="3" seed="{seed + 1}" result="b"/>'
        f'<feComposite in="g" in2="b" operator="arithmetic" k1="1.6" k2="0" k3="0" k4="0" result="n"/>'
        f'<feColorMatrix in="n" type="matrix" values="{num(span * 2.2)} 0 0 0 {num(low)} {num(span * 2.2)} 0 0 0 {num(low)} {num(span * 2.2)} 0 0 0 {num(low)} 0 0 0 0 1" result="t"/>'
        f'<feComposite in="SourceGraphic" in2="t" operator="arithmetic" k1="1" k2="0" k3="0" k4="0"/>'
        f"</filter>"
    )


# ------------------------------------------------------------------ the ship
DECK_WAIST = 352
MASTS = [  # x, foot (deck), top, width, yards: (y, length)
    (172, 336, 92, 8, [(112, 118), (186, 150), (262, 172)]),
    (300, DECK_WAIST, 34, 10, [(58, 128), (142, 170), (228, 204)]),
    (440, 318, 120, 7, [(138, 96), (206, 126)]),
]
NEST = (300, 128)  # the crow's nest on the main mast


def hull_outline():
    """Bow on the left (the ship sails left), a high stern castle on the right."""
    top = [(52, 336), (66, 326), (150, 330), (156, 338), (160, DECK_WAIST - 6), (402, DECK_WAIST - 6),
           (408, 318), (452, 314), (458, 296), (524, 286), (536, 292)]
    # The transom and the keel, curving back round to the bow.
    bottom = []
    for i in range(0, 13):
        t = i / 12
        # stern: from (536, 292) down to (512, 446)
        bottom.append((536 - 24 * t ** 1.6 - 4 * math.sin(math.pi * t), 292 + 154 * t))
    for i in range(1, 17):
        t = i / 16
        x = 512 - 400 * t
        y = 446 + 26 * math.sin(math.pi * min(1, t * 1.05)) * (1 - t * 0.3)
        bottom.append((x, y))
    for i in range(1, 11):
        t = i / 10
        # bow: up from (112, ~446) to the stem at (52, 336)
        bottom.append((112 - 60 * t ** 0.7, 446 - 110 * t ** 1.3))
    return top + bottom


def hull_svg(rng):
    defs = texture("w", "0.012 0.32", "0.03 0.05", 0.42, 1.0, 21)
    body = []
    body.append(f'<path d="{poly(hull_outline())}" fill="{grey(0.7)}"/>')
    # Wales: lighter and darker bands along the hull, following the sheer.
    for y0, lvl, wdt in ((372, 0.9, 5), (404, 0.88, 4), (430, 0.55, 8)):
        body.append(
            f'<path d="M70 {y0 - 8}Q300 {y0 + 6} 530 {y0 - 22}" fill="none" stroke="{grey(lvl)}" stroke-width="{wdt}"/>')
    # Gun ports: dark squares in a row, lids open above them.
    ports = []
    for i, x in enumerate(range(150, 431, 36)):
        y = 386 + 0.00045 * (x - 300) ** 2 - (x - 150) * 0.04
        ports.append(f"M{num(x)} {num(y)}h11v9h-11Z")
    body.append(f'<path d="{"".join(ports)}" fill="{grey(0.12)}"/>')
    # The stern windows (lit by the page: scene.css draws the lamp light over them).
    body.append(f'<path d="M472 304h10v14h-10ZM490 302h10v14h-10ZM508 300h10v14h-10Z" fill="{grey(0.18)}"/>')
    # Rails with balusters along each deck.
    rails = []
    for x1, x2, y in ((60, 150, 326), (160, 402, DECK_WAIST - 6), (408, 452, 314), (458, 532, 288)):
        rails.append(f"M{x1} {y - 12}H{x2}")
        for x in range(x1 + 4, x2, 9):
            rails.append(f"M{x} {y - 12}V{y}")
    body.append(f'<path d="{"".join(rails)}" fill="none" stroke="{grey(0.6)}" stroke-width="2"/>')
    # The stern lantern on its post.
    body.append(f'<path d="M530 288V266" stroke="{grey(0.5)}" stroke-width="3"/>'
                f'<path d="M524 252h12l2 6v8h-16v-8Z" fill="{grey(0.4)}"/>')
    # Bowsprit and jib boom.
    body.append(f'<path d="M80 330L6 270" stroke="{grey(0.7)}" stroke-width="7" stroke-linecap="round"/>')
    # Masts, yards and the crow's nest.
    spars = []
    for x, foot, top, wdt, yards in MASTS:
        spars.append(f'<path d="M{x} {foot}V{top - 14}" stroke="{grey(0.72)}" stroke-width="{wdt}"/>')
        for y, length in yards:
            spars.append(f'<path d="M{x - length / 2} {y}H{x + length / 2}" stroke="{grey(0.7)}" stroke-width="5" stroke-linecap="round"/>')
    nx, ny = NEST
    spars.append(f'<path d="M{nx - 16} {ny}h32l-3 14h-26Z" fill="{grey(0.62)}"/>')
    body.append("".join(spars))
    # Rigging: shrouds from each mast top to the rails, stays between masts.
    lines = []
    for x, foot, top, wdt, yards in MASTS:
        for dx in (-34, -20, 20, 34):
            lines.append(f"M{x} {top + 6}L{x + dx} {foot - 6}")
        # ratlines across the shrouds
        for k in range(1, 9):
            yy = top + 6 + (foot - top - 12) * k / 9
            span = 34 * k / 9
            lines.append(f"M{num(x - span)} {num(yy)}H{num(x + span)}")
    lines.append("M172 94L10 272M300 36L172 112M440 122L300 60M440 122L534 260M300 140L172 190")
    body.append(f'<path d="{"".join(lines)}" fill="none" stroke="{grey(0.55)}" stroke-width="1.3"/>')
    # The ship's wheel on the quarterdeck.
    wx, wy = 418, 300
    spokes = "".join(f"M{num(wx + 4 * math.cos(a))} {num(wy + 4 * math.sin(a))}L{num(wx + 13 * math.cos(a))} {num(wy + 13 * math.sin(a))}"
                     for a in [k * math.pi / 4 for k in range(8)])
    body.append(f'<circle cx="{wx}" cy="{wy}" r="9" fill="none" stroke="{grey(0.6)}" stroke-width="2.4"/>'
                f'<path d="{spokes}M{wx} {wy}V318" stroke="{grey(0.6)}" stroke-width="1.8"/>')
    # The crew's hats and cutlasses, which never change.
    hats = []
    blades = []
    for c in CREW:
        hats.append(hat_path(c))
        if c.get("sword"):
            hx, hy = c["hands"][c["sword"]]
            ang = c["sword_angle"]
            ex, ey = hx + 22 * math.cos(ang), hy + 22 * math.sin(ang)
            mx, my = hx + 12 * math.cos(ang - 0.08), hy + 12 * math.sin(ang - 0.08)
            blades.append(f'<path d="M{num(hx)} {num(hy)}Q{num(mx + 3 * math.cos(ang + 1.6))} {num(my + 3 * math.sin(ang + 1.6))} {num(ex)} {num(ey)}" '
                          f'fill="none" stroke="{grey(0.85)}" stroke-width="2.2" stroke-linecap="round"/>')
    body.append(f'<path d="{"".join(hats)}" fill="{grey(0.3)}"/>' + "".join(blades))
    return svg(f'<g filter="url(#w)">{"".join(body)}</g>', defs)


# ------------------------------------------------------------------ the sails
def sail(rng, x, y1, l1, y2, l2):
    """A square sail hanging from a yard, billowing towards the bow, its foot
    torn into rags, with a few holes. Returns (outline + holes path, right edge)."""
    left = []
    right = []
    steps = 8
    for i in range(steps + 1):
        t = i / steps
        y = y1 + (y2 - y1) * t
        half = (l1 + (l2 - l1) * t) / 2 * 0.96
        belly = 10 * math.sin(math.pi * t)
        left.append((x - half - belly, y))
        right.append((x + half - belly * 0.4, y))
    # The foot: rags of different lengths, cut back from the bottom edge.
    foot = []
    lx, ly = left[-1]
    rx, ry = right[-1]
    n = rng.randint(7, 10)
    for k in range(n + 1):
        t = k / n
        fx = rx + (lx - rx) * t
        fy = ry + (ly - ry) * t + 6 * math.sin(math.pi * t)
        foot.append((fx, fy))
        if k < n:
            mid = rx + (lx - rx) * (t + 0.5 / n)
            depth = rng.choice([4, 8, 14, 22, 30]) * (y2 - y1) / 76
            foot.append((mid + rng.uniform(-3, 3), fy - depth))
    outline = [(x - l1 / 2, y1)] + right + foot + list(reversed(left))
    # Holes: little ragged shapes, wound the other way.
    holes = []
    for _ in range(rng.randint(1, 3)):
        hx = x + rng.uniform(-0.3, 0.3) * l1
        hy = y1 + rng.uniform(0.25, 0.6) * (y2 - y1)
        r = rng.uniform(3, 7)
        ring = []
        for k in range(7):
            a = -k * 2 * math.pi / 7
            rr = r * rng.uniform(0.55, 1.2)
            ring.append((hx + rr * math.cos(a), hy + rr * 0.8 * math.sin(a)))
        holes.append(poly(ring))
    return poly(outline) + "".join(holes), right


def jib(rng):
    """Two torn triangular jibs from the bowsprit up to the fore mast."""
    paths = []
    for (ax, ay), (bx, by), (cx, cy) in (((18, 280), (166, 120), (128, 322)),
                                          ((52, 306), (166, 196), (140, 330))):
        edge = []
        n = 6
        for k in range(n + 1):
            t = k / n
            edge.append((cx + (ax - cx) * t, cy + (ay - cy) * t - (rng.uniform(0, 7) if 0 < k < n else 0)))
        belly = [(ax + (bx - ax) * t - 9 * math.sin(math.pi * t), ay + (by - ay) * t) for t in (0, .25, .5, .75, 1)]
        paths.append(poly(belly + [(bx, by), (cx, cy)] + edge[1:-1]))
    return "".join(paths)


def sails_svg(rng):
    defs = texture("c", "0.06 0.5", "0.02 0.03", 0.55, 1.0, 31)
    shapes = []
    rims = []
    for x, foot, top, wdt, yards in MASTS:
        for i, (y, length) in enumerate(yards):
            y2 = yards[i + 1][0] - 8 if i + 1 < len(yards) else min(foot - 46, y + 80)
            l2 = yards[i + 1][1] if i + 1 < len(yards) else length * 1.06
            d, right = sail(rng, x, y + 2, length, y2, l2)
            shapes.append(d)
            rims.append(right)
    shapes.append(jib(rng))
    body = f'<path d="{"".join(shapes)}" fill="{grey(0.85)}" fill-rule="evenodd" filter="url(#c)"/>'
    return svg(body, defs), rims


def rim_svg(rims):
    """The moon is up and to the right, so it lights the sails' right edges
    and the top of the stern castle."""
    d = "".join("M" + pts(r) for r in rims)
    d += "M458 296L524 286L536 292M408 318L452 314"
    return svg(f'<path d="{d}" fill="none" stroke="#fff" stroke-width="3" stroke-linecap="round"/>')


# ------------------------------------------------------------------ the crew
# Each sailor: where the feet and hands are, and what they are doing. Joints
# are worked out from these (a stick figure about 40 units tall).
CREW = [
    # the lookout on the forecastle, pointing ahead
    {"foot": 108, "deck": 326, "hands": [(80, 282), (104, 304)], "hat": "tricorn", "lean": -0.15},
    # waist: a sailor with a cutlass raised
    {"foot": 222, "deck": DECK_WAIST - 6, "hands": [(208, 284), (236, 312)], "hat": "bandana",
     "sword": 0, "sword_angle": -2.2, "lean": -0.05},
    # waist: hauling on a line
    {"foot": 346, "deck": DECK_WAIST - 6, "hands": [(352, 286), (356, 296)], "hat": "tricorn", "lean": 0.15},
    # at the wheel
    {"foot": 432, "deck": 314, "hands": [(418, 292), (420, 302)], "hat": "tricorn", "lean": -0.1},
    # the captain on the poop deck, with a cutlass pointing ahead
    {"foot": 494, "deck": 288, "hands": [(468, 252), (502, 268)], "hat": "captain",
     "sword": 0, "sword_angle": -2.75, "lean": -0.05},
]
NEST_SAILOR = {"x": 300, "y": NEST[1], "hands": [(290, 98), (312, 106)], "hat": "bandana"}


def joints(c):
    x, deck, lean = c["foot"], c["deck"], c.get("lean", 0)
    hip = (x + 14 * lean, deck - 18)
    neck = (hip[0] + 15 * lean, hip[1] - 15)
    head = (neck[0] + 2 * lean, neck[1] - 6.5)
    feet = [(x - 6, deck), (x + 6, deck)]
    knees = [(hip[0] - 4, deck - 9), (hip[0] + 4, deck - 9)]
    shoulder = (neck[0], neck[1] + 2.5)
    return hip, neck, head, feet, knees, shoulder


def elbow(shoulder, hand):
    sx, sy = shoulder
    hx, hy = hand
    mx, my = (sx + hx) / 2, (sy + hy) / 2
    dx, dy = hx - sx, hy - sy
    ln = math.hypot(dx, dy) or 1
    bend = max(0, 7 - ln / 3)
    return (mx + dy / ln * bend, my - dx / ln * bend)


def hat_path(c):
    if "foot" in c:
        _, _, head, *_ = joints(c)
    else:
        head = (c["x"], c["y"] - 18)
    hx, hy = head
    kind = c["hat"]
    if kind == "tricorn":
        return f"M{num(hx - 9)} {num(hy - 2.5)}Q{num(hx)} {num(hy - 12)} {num(hx + 9)} {num(hy - 2.5)}Q{num(hx)} {num(hy - 5)} {num(hx - 9)} {num(hy - 2.5)}Z"
    if kind == "captain":
        return (f"M{num(hx - 11)} {num(hy - 2)}Q{num(hx - 4)} {num(hy - 16)} {num(hx + 3)} {num(hy - 9)}"
                f"Q{num(hx + 8)} {num(hy - 15)} {num(hx + 11)} {num(hy - 3)}Q{num(hx)} {num(hy - 6)} {num(hx - 11)} {num(hy - 2)}Z")
    # bandana: a cap over the skull and a knot trailing behind
    return (f"M{num(hx - 5.5)} {num(hy - 1)}Q{num(hx)} {num(hy - 9)} {num(hx + 5.5)} {num(hy - 1)}Z"
            f"M{num(hx + 4)} {num(hy - 2)}l6 3l-1 3Z")


def figure(c, bones):
    """One sailor: a solid silhouette, or (bones=True) a skeleton made of
    thin white bones with holes for the eyes, as a mask."""
    if "foot" in c:
        hip, neck, head, feet, knees, shoulder = joints(c)
    else:
        # in the crow's nest: only the top half shows above the basket
        hx, hy = c["x"], c["y"]
        hip = (hx, hy + 6)
        neck = (hx, hy - 10)
        head = (hx, hy - 16.5)
        shoulder = (hx, hy - 7.5)
        feet, knees = [], []
    hands = c["hands"]
    out = []
    limb_w = 1.9 if bones else 5
    limbs = []
    for f, k in zip(feet, knees):
        limbs.append(f"M{num(hip[0])} {num(hip[1])}L{num(k[0])} {num(k[1])}L{num(f[0])} {num(f[1])}")
    for h in hands:
        e = elbow(shoulder, h)
        limbs.append(f"M{num(shoulder[0])} {num(shoulder[1])}L{num(e[0])} {num(e[1])}L{num(h[0])} {num(h[1])}")
    out.append(f'<path d="{"".join(limbs)}" fill="none" stroke="{"#fff" if bones else grey(0.5)}" '
               f'stroke-width="{limb_w}" stroke-linecap="round" stroke-linejoin="round"/>')
    hx, hy = head
    if bones:
        # spine, three ribs, the pelvis
        rib = "".join(
            f"M{num(neck[0] + (hip[0] - neck[0]) * t - 5.5 + t * 1.5)} {num(neck[1] + (hip[1] - neck[1]) * t + 1.5)}"
            f"q{num(5.5 - t * 1.5)} 3 {num(11 - t * 3)} 0" for t in (0.22, 0.42, 0.62))
        out.append(f'<path d="M{num(neck[0])} {num(neck[1])}L{num(hip[0])} {num(hip[1])}{rib}" fill="none" stroke="#fff" stroke-width="1.7" stroke-linecap="round"/>')
        out.append(f'<path d="M{num(hip[0] - 4.5)} {num(hip[1] - 1)}h9l-2 3h-5Z" fill="#fff"/>')
        # skull with hollow eyes, and a jaw
        eyes = (f"M{num(hx - 2.6)} {num(hy - .2)}a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0 -2.6 0Z"
                f"M{num(hx + 0.2)} {num(hy - .2)}a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0 -2.6 0Z")
        out.append(f'<path d="M{num(hx - 5)} {num(hy)}a5 5 0 1 1 10 0q0 3 -2 4v2h-6v-2q-2 -1 -2 -4Z{eyes}" fill="#fff" fill-rule="evenodd"/>')
    else:
        # torso: shoulders to hips, and the head
        sx, sy = shoulder
        out.append(f'<path d="M{num(sx - 6)} {num(sy - 1)}L{num(sx + 6)} {num(sy - 1)}L{num(hip[0] + 4.5)} {num(hip[1] + 1)}L{num(hip[0] - 4.5)} {num(hip[1] + 1)}Z" fill="{grey(0.5)}"/>'
                   f'<circle cx="{num(hx)}" cy="{num(hy)}" r="5.2" fill="{grey(0.5)}"/>')
    return "".join(out)


def crew_svgs():
    crew = "".join(figure(c, False) for c in CREW + [NEST_SAILOR])
    bones = "".join(figure(c, True) for c in CREW + [NEST_SAILOR])
    return svg(crew), svg(bones)


# ------------------------------------------------------------------ the flag
FW, FH, FRAMES = 120, 80, 12


def warp(points, t):
    """The flag's pole is on the right (x=120). The cloth ripples in a wave
    running out to the fly end; the further from the pole, the bigger."""
    out = []
    for x, y in points:
        u = (FW - x) / FW
        phase = 2 * math.pi * (1.15 * u - t)
        dy = 5.5 * u * math.sin(phase) + 2 * u
        dx = 3 * u * (1 - math.cos(phase)) * 0.5 + 4 * u * u
        out.append((x + dx, y + dy))
    return out


def ring(cx, cy, rx, ry, n=20, start=0.0, end=2 * math.pi):
    return [(cx + rx * math.cos(start + (end - start) * k / n), cy + ry * math.sin(start + (end - start) * k / n)) for k in range(n + 1)]


def dense(points, step=4):
    """Adds points along each edge, so the wave bends straight edges too."""
    out = []
    for (x1, y1), (x2, y2) in zip(points, points[1:] + points[:1]):
        n = max(1, int(math.hypot(x2 - x1, y2 - y1) / step))
        for k in range(n):
            out.append((x1 + (x2 - x1) * k / n, y1 + (y2 - y1) * k / n))
    return out


def bone_shape(x1, y1, x2, y2, w=2.8, knob=3.3):
    """A bone from (x1, y1) to (x2, y2): a shaft with two knobs at each end."""
    a = math.atan2(y2 - y1, x2 - x1)
    nx, ny = -math.sin(a), math.cos(a)
    shaft = [(x1 + nx * w, y1 + ny * w), (x2 + nx * w, y2 + ny * w), (x2 - nx * w, y2 - ny * w), (x1 - nx * w, y1 - ny * w)]
    knobs = []
    for (ex, ey), s in (((x1, y1), -1), ((x2, y2), 1)):
        for side in (-1, 1):
            cx, cy = ex + nx * side * 2.6 + math.cos(a) * s * 1.2, ey + ny * side * 2.6 + math.sin(a) * s * 1.2
            knobs.append(ring(cx, cy, knob, knob, 10))
    return [dense(shaft, 8)] + knobs


def flag_frame(rng_seed, t):
    rng = random.Random(rng_seed)
    # The cloth, its fly end torn into rags.
    top = [(FW - 6 * k, 4) for k in range(0, 20)]
    fly = []
    for k in range(9):
        y = 4 + 72 * k / 8
        fly.append((rng.choice([2, 6, 10, 3, 8]), y))
    bottom = [(6 * k, 76) for k in range(2, 21)]
    cloth = top + fly + bottom
    out = [f'<path d="{poly(warp(cloth, t))}" fill="#151515"/>']
    # Light and shade in the folds: thin vertical bands.
    bands = []
    for k in range(12):
        x1, x2 = FW - 10 * k, FW - 10 * (k + 1)
        u = (FW - (x1 + x2) / 2) / FW
        slope = math.cos(2 * math.pi * (1.15 * u - t)) * u
        if abs(slope) < 0.08:
            continue
        colour = "#fff" if slope > 0 else "#000"
        band = warp(dense([(x1, 4), (x2, 4), (max(x2, 6), 76), (x1, 76)], 12), t)
        bands.append(f'<path d="{poly(band)}" fill="{colour}" opacity="{num(min(0.3, abs(slope) * 0.32) * 10 / 10)}"/>')
    out.append("".join(bands))
    # The skull and crossbones, bent with the cloth.
    bone = "#e9e0c8"
    shapes = []
    shapes += bone_shape(38, 70, 86, 46)
    shapes += bone_shape(38, 46, 86, 70)
    cranium = ring(62, 29, 15, 14, 24, math.pi * 0.82, math.pi * 2.18)
    jaw = [(71, 39), (72, 48), (52, 48), (53, 39)]
    shapes.append(cranium + jaw)
    out.append(f'<path d="{"".join(poly(warp(dense(s, 5), t)) for s in shapes)}" fill="{bone}"/>')
    holes = [ring(56, 30, 4.4, 4.2, 12), ring(68, 30, 4.4, 4.2, 12), [(62, 34), (64.5, 39), (59.5, 39)]]
    holes += [[(x, 43), (x + 1.2, 43), (x + 1.2, 48), (x, 48)] for x in (55.5, 59.5, 63.5, 67.5)]
    out.append(f'<path d="{"".join(poly(warp(dense(h, 4), t)) for h in holes)}" fill="#151515"/>')
    return "".join(out)


def flag_svg():
    frames = []
    for k in range(FRAMES):
        frames.append(f'<g transform="translate({k * FW})">{flag_frame(4, k / FRAMES)}</g>')
    return svg("".join(frames), view=f"0 0 {FW * FRAMES} {FH}")


# ------------------------------------------------------------------ sky and sea
def cloud_svg(seed, w, h, freq, cut, solid_mask=True):
    """Soft cloud: noise whose thin parts are cut away, greys for the
    texture, faded out towards the edges of its box."""
    defs = (
        f'<filter id="f" x="0" y="0" width="{w}" height="{h}" filterUnits="userSpaceOnUse" color-interpolation-filters="sRGB">'
        f'<feTurbulence type="fractalNoise" baseFrequency="{freq}" numOctaves="5" seed="{seed}" stitchTiles="stitch" result="n"/>'
        f'<feColorMatrix in="n" type="matrix" values="1.4 0 0 0 -.05 1.4 0 0 0 -.05 1.4 0 0 0 -.05 3.2 0 0 0 {cut}"/>'
        f"</filter>"
    )
    if solid_mask:
        defs += (f'<radialGradient id="v" cx=".5" cy=".55" r=".5"><stop offset=".45" stop-color="#fff"/>'
                 f'<stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient>'
                 f'<mask id="m" maskContentUnits="userSpaceOnUse"><rect width="{w}" height="{h}" fill="url(#v)"/></mask>')
        body = f'<g mask="url(#m)"><rect width="{w}" height="{h}" filter="url(#f)"/></g>'
    else:
        defs += (f'<linearGradient id="v" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity="0"/>'
                 f'<stop offset=".35" stop-color="#fff"/><stop offset=".7" stop-color="#fff"/><stop offset="1" stop-color="#fff" stop-opacity="0"/>'
                 f'</linearGradient><mask id="m"><rect width="{w}" height="{h}" fill="url(#v)"/></mask>')
        body = f'<g mask="url(#m)"><rect width="{w}" height="{h}" filter="url(#f)"/></g>'
    return svg(body, defs, view=f"0 0 {w} {h}")


def fog_svg():
    fw, fh = 800, 120
    defs = (
        f'<filter id="f" x="0" y="0" width="{fw}" height="{fh}" filterUnits="userSpaceOnUse" color-interpolation-filters="sRGB">'
        f'<feTurbulence type="fractalNoise" baseFrequency="0.006 0.03" numOctaves="4" seed="12" stitchTiles="stitch"/>'
        f'<feColorMatrix type="matrix" values="0 0 0 0 1 0 0 0 0 1 0 0 0 0 1 2.4 0 0 0 -.7"/>'
        f"</filter>"
        f'<linearGradient id="v" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity="0"/>'
        f'<stop offset=".55" stop-color="#fff"/><stop offset="1" stop-color="#fff" stop-opacity=".6"/></linearGradient>'
        f'<mask id="m"><rect width="{fw}" height="{fh}" fill="url(#v)"/></mask>'
    )
    return svg(f'<g mask="url(#m)"><rect width="{fw}" height="{fh}" filter="url(#f)"/></g>', defs, view=f"0 0 {fw} {fh}")


def stars_svg(rng):
    sw, sh = 600, 300
    dots = []
    for _ in range(70):
        x, y = rng.uniform(0, sw), rng.uniform(0, sh)
        r = rng.choice([0.6, 0.7, 0.8, 1, 1.3])
        dots.append(f'<circle cx="{num(x)}" cy="{num(y)}" r="{r}" opacity="{num(rng.uniform(0.4, 1))}"/>')
    return svg(f'<g fill="#fff">{"".join(dots)}</g>', view=f"0 0 {sw} {sh}")


# ------------------------------------------------------------------ page pieces
def skull_svg():
    """A small skull and crossbones for the corners of the page's frames:
    one colour (a mask), with hollow eyes."""
    shapes = bone_shape(7, 43, 41, 25, 1.9, 2.7) + bone_shape(7, 25, 41, 43, 1.9, 2.7)
    cranium = ring(24, 17, 12.5, 12, 24, math.pi * 0.8, math.pi * 2.2)
    shapes.append(cranium + [(32, 26), (32.5, 33), (15.5, 33), (16, 26)])
    d = "".join(poly(s) for s in shapes)
    holes = [ring(19, 18, 3.9, 3.7, 12), ring(29, 18, 3.9, 3.7, 12), [(24, 22.5), (26.2, 26.5), (21.8, 26.5)]]
    holes += [[(x, 29.5), (x + 1.1, 29.5), (x + 1.1, 33), (x, 33)] for x in (18.5, 22.2, 25.9, 29.4)]
    # Holes are drawn black inside a luminance-free mask: cut them with a mask.
    body = (f'<mask id="h" maskUnits="userSpaceOnUse" x="0" y="0" width="48" height="48"><rect width="48" height="48" fill="#fff"/>'
            f'<path d="{"".join(poly(h) for h in holes)}" fill="#000"/></mask>'
            f'<path d="{d}" fill="#2a1a0c" mask="url(#h)"/>')
    return svg(body, view="0 0 48 48", aspect="xMidYMid meet")


def planks_svg(rng):
    """Planks for the top bar and the menu: grain and seams in light greys,
    for the wood colour to be multiplied over (so words on it only ever get
    more contrast, never less). Repeats in both directions."""
    pw, ph = 480, 120
    defs = texture("g", "0.006 0.22", "0.02 0.04", 0.74, 1.0, 41, pw, ph)
    body = [f'<rect width="{pw}" height="{ph}" fill="#fff"/>']
    seams = []
    nails = []
    for row in range(4):
        y = row * 30
        seams.append(f"M0 {y}H{pw}")
        cut = rng.randint(60, 400)
        seams.append(f"M{cut} {y}V{y + 30}")
        for x in (cut - 7, cut + 7):
            nails.append(f'<circle cx="{x}" cy="{y + 8}" r="1.3"/><circle cx="{x}" cy="{y + 22}" r="1.3"/>')
    body.append(f'<path d="{"".join(seams)}" stroke="{grey(0.6)}" stroke-width="2"/>')
    body.append(f'<g fill="{grey(0.62)}">{"".join(nails)}</g>')
    return svg(f'<g filter="url(#g)">{"".join(body)}</g>', defs, view=f"0 0 {pw} {ph}")


def coin_svg():
    """A gold doubloon: a rim, a cross on its face and a shine. In colour,
    so it reads as gold on parchment in every set."""
    return svg(
        '<circle cx="8" cy="8" r="7.2" fill="#8a6414"/><circle cx="8" cy="8" r="6" fill="#e0b440"/>'
        '<circle cx="8" cy="8" r="4.4" fill="none" stroke="#a87a1c" stroke-width=".9"/>'
        '<path d="M8 5v6M5 8h6" stroke="#8a6414" stroke-width="1.4"/>'
        '<path d="M4.2 5.2a4.8 4.8 0 0 1 3-2.2" fill="none" stroke="#fff3c4" stroke-width="1" stroke-linecap="round"/>',
        view="0 0 16 16", aspect="xMidYMid meet").replace("<svg ", '<svg width="15" height="15" ', 1)


def cutlass_svg():
    """A cutlass, point up and to the right: one colour (a mask)."""
    return svg(
        '<path d="M5.2 13.2L13.6 2.6Q15 3.6 14.2 6.2Q11.4 10.6 6.6 14.4Z"/>'
        '<path d="M2.2 11.4Q4.6 13 7.8 16.2" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round"/>'
        '<path d="M4.4 14.6L1.4 17.6" stroke="#000" stroke-width="2.2" stroke-linecap="round"/>',
        view="0 0 18 18", aspect="xMidYMid meet")


def route_svg(rng):
    """The treasure map's route: dashes wandering down to a red X. Ink and red
    are put in by the page (two masks: route-ink and the X)."""
    d = []
    x, y = 20.0, 10.0
    path = [(x, y)]
    for k in range(9):
        x += rng.uniform(-8, 14)
        y += 17
        path.append((x, y))
    # a smooth line through the points, drawn dashed
    s = f"M{num(path[0][0])} {num(path[0][1])}"
    for (x1, y1), (x2, y2) in zip(path, path[1:]):
        s += f"Q{num(x1 + (x2 - x1) * 0.2 + 8)} {num((y1 + y2) / 2)} {num(x2)} {num(y2)}"
    d.append(f'<path d="{s}" fill="none" stroke="#000" stroke-width="2.4" stroke-dasharray="5 5" stroke-linecap="round"/>')
    return svg("".join(d), view="0 0 80 175", aspect="xMidYMid meet"), path[-1]


def x_svg():
    return svg('<path d="M3 3Q9 8 15 15M15 3Q8 9 3 15" fill="none" stroke="#000" stroke-width="3.2" stroke-linecap="round"/>',
               view="0 0 18 18", aspect="xMidYMid meet")


def main():
    files = {}
    # The ship, its crew, flag and skulls are human-made art now
    # (scripts/pirate_openclipart.py, #478 v2); hull_svg(), sails_svg(),
    # crew_svgs(), flag_svg() and skull_svg() are no longer written.
    files[f"pirate-{N}-cloud.svg"] = cloud_svg(7, 700, 260, "0.006 0.014", "-.55")
    files[f"pirate-{N}-clouds.svg"] = cloud_svg(9, 1200, 200, "0.004 0.02", "-1.5", solid_mask=False)
    files[f"pirate-{N}-fog.svg"] = fog_svg()
    files[f"pirate-{N}-stars.svg"] = stars_svg(random.Random(11))
    files[f"pirate-{N}-coin.svg"] = coin_svg()
    files[f"pirate-{N}-planks.svg"] = planks_svg(random.Random(19))
    files[f"pirate-{N}-cutlass.svg"] = cutlass_svg()
    route, end = route_svg(random.Random(17))
    files[f"pirate-{N}-route.svg"] = route
    files[f"pirate-{N}-x.svg"] = x_svg()
    total = 0
    for name, text in files.items():
        with open(os.path.join(OUT, name), "w", encoding="utf-8") as f:
            f.write(text)
        total += len(text.encode())
        print(f"{name}: {len(text.encode())} bytes")
    print(f"total {total} bytes; route ends at {num(end[0])} {num(end[1])} (of 80 x 175)")


if __name__ == "__main__":
    main()
