"""Writes the Glitter scene's pictures (step 26) into themes/glitter/art/.

The shapes come from the approved mockup's script
(an unpublished planning note:
`disco`, `butterfly`, `flare`). Colours that should follow the
colour sets are left out: the sparkles and glitter are masks that scene.css
fills with the set's colours, and the mirror ball's facets are white and plum
at low opacity over the set's ball colour. No motion lives in these files.

Run: python3 themes/glitter/make_art.py   (from the repository root)
A changed picture needs a new number in its name (see scene.css).
"""
import math
import os
import random

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "art")
N = 1  # bump for every change, and rename the files in scene.css and glitter.rs


def write(name, body, view):
    svg = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}">{body}</svg>\n'
    path = os.path.join(OUT, f"glitter-{N}-{name}.svg")
    with open(path, "w") as f:
        f.write(svg)
    print(path, len(svg.encode()))


def star(x, y, s, k=.16):
    return (f"M{x:.1f} {y - s:.1f} C{x + s * k:.1f} {y - s * k:.1f} {x + s * k:.1f} {y - s * k:.1f} {x + s:.1f} {y:.1f} "
            f"C{x + s * k:.1f} {y + s * k:.1f} {x + s * k:.1f} {y + s * k:.1f} {x:.1f} {y + s:.1f} "
            f"C{x - s * k:.1f} {y + s * k:.1f} {x - s * k:.1f} {y + s * k:.1f} {x - s:.1f} {y:.1f} "
            f"C{x - s * k:.1f} {y - s * k:.1f} {x - s * k:.1f} {y - s * k:.1f} {x:.1f} {y - s:.1f} Z")


# ---------------------------------------------------------------- mirror ball
def ball():
    rng = random.Random(23)
    cx = cy = 100
    r = 96
    rows, cols = 13, 22
    facets, flashes = [], [[], [], []]
    for i in range(rows):
        la0 = -math.pi / 2 + math.pi * i / rows
        la1 = -math.pi / 2 + math.pi * (i + 1) / rows
        for j in range(cols):
            lo0 = -math.pi / 2 + math.pi * j / cols
            lo1 = -math.pi / 2 + math.pi * (j + 1) / cols
            pts = [(cx + r * math.cos(la) * math.sin(lo), cy + r * math.sin(la))
                   for la, lo in ((la0, lo0), (la0, lo1), (la1, lo1), (la1, lo0))]
            d = "M" + "L".join(f"{px:.1f} {py:.1f}" for px, py in pts) + "Z"
            pick = rng.random()
            if pick < .18:
                fill = 'fill="#3a0040" fill-opacity=".16"'
            elif pick < .34:
                fill = 'fill="#fff" fill-opacity="0"'
            else:
                fill = f'fill="#fff" fill-opacity="{rng.choice([.2, .35, .5, .7, .9]):.2f}"'
            facets.append(f'<path d="{d}" {fill}/>')
            if rng.random() < .27:
                flashes[rng.randrange(3)].append(f'<path d="{d}"/>')
    defs = ('<defs><radialGradient id="s" cx="34%" cy="30%" r="78%"><stop offset="0" stop-color="#fff" stop-opacity=".45"/>'
            '<stop offset=".45" stop-color="#fff" stop-opacity="0"/><stop offset="1" stop-color="#3a0040" stop-opacity=".55"/></radialGradient></defs>')
    body = (f'{defs}<g stroke="#8e6f9e" stroke-opacity=".75" stroke-width=".8">{"".join(facets)}</g>'
            f'<circle cx="{cx}" cy="{cy}" r="{r}" fill="url(#s)"/>')
    write("ball", body, "0 0 200 200")
    for k, group in enumerate(flashes):
        write(f"flash-{'abc'[k]}", f'<g fill="#fff">{"".join(group)}</g>', "0 0 200 200")


# ---------------------------------------------------------------- butterflies
WINGS = {
    1: (["#fff36b", "#ff7ad1", "#ff1fa0"], ["#ffb0e0", "#b45cff"]),
    2: (["#a8f6ff", "#6ab8ff", "#b45cff"], ["#ff9ad6", "#ff4fb5"]),
    3: (["#fff6c8", "#ff9ad6", "#c43dff"], ["#9ef0ff", "#6a7cff"]),
}


def wing(n):
    a, b = WINGS[n]
    grad = (f'<radialGradient id="a" cx="15%" cy="70%" r="100%">'
            + "".join(f'<stop offset="{k / (len(a) - 1):.2f}" stop-color="{c}"/>' for k, c in enumerate(a)) + "</radialGradient>"
            + f'<radialGradient id="b" cx="10%" cy="10%" r="100%">'
            + "".join(f'<stop offset="{k / (len(b) - 1):.2f}" stop-color="{c}"/>' for k, c in enumerate(b)) + "</radialGradient>")
    up = "M0 -2 C6 -40 52 -82 92 -66 C116 -56 108 -20 74 -2 C52 8 22 6 0 0 Z"
    low = "M0 4 C26 8 62 18 70 46 C76 70 46 84 26 68 C12 56 4 30 0 6 Z"
    body = (f'<defs>{grad}</defs>'
            f'<path d="{up}" fill="url(#a)" stroke="#2a0030" stroke-width="2.2" stroke-linejoin="round"/>'
            f'<path d="{low}" fill="url(#b)" stroke="#2a0030" stroke-width="2.2" stroke-linejoin="round"/>'
            '<circle cx="74" cy="-48" r="7" fill="#fff" opacity=".9"/><circle cx="88" cy="-34" r="4" fill="#fff" opacity=".85"/>'
            '<circle cx="56" cy="-58" r="3.5" fill="#fff" opacity=".8"/><circle cx="50" cy="56" r="6" fill="#fff" opacity=".85"/>'
            '<path d="M8 -6 C30 -24 52 -40 74 -48 M8 4 C24 18 38 34 48 52" stroke="#2a0030" stroke-width="1.4" fill="none" opacity=".35"/>')
    # The wing hinges on the left edge of the box (x = 0), so CSS can flap it there.
    write(f"wing-{n}", body, "0 -88 120 176")


def butterfly_body():
    body = ('<path d="M20 -14 C25 -6 25 34 20 46 C15 34 15 -6 20 -14 Z" fill="#2a0030"/>'
            '<path d="M20 -12 C16 -28 8 -36 2 -38 M20 -12 C24 -28 32 -36 38 -38" fill="none" stroke="#2a0030" stroke-width="2" stroke-linecap="round"/>'
            '<circle cx="2.6" cy="-38" r="2.6" fill="#2a0030"/><circle cx="37.4" cy="-38" r="2.6" fill="#2a0030"/>')
    # Same height as a wing (-88..88) so the two line up in CSS.
    write("body", body, "0 -88 40 176")


# ---------------------------------------------------------------- sparkles and glitter (masks)
def sparkle():
    s, c = 10, 32
    body = (f'<circle cx="{c}" cy="{c}" r="{s * .9}" fill="#000" fill-opacity=".22"/>'
            f'<path d="M{c - s * 2.6} {c}H{c + s * 2.6}M{c} {c - s * 2.6}V{c + s * 2.6}" stroke="#000" stroke-opacity=".7" stroke-width="1"/>'
            f'<path d="{star(c, c, s, .1)}" fill="#000"/>')
    write("sparkle", body, "0 0 64 64")


def specks():
    rng = random.Random(7)
    w, h = 360, 500
    out = []
    for _ in range(6):
        x, y, s = rng.uniform(8, w - 8), rng.uniform(8, h - 8), rng.choice([3, 4, 5])
        rot = rng.uniform(0, 90)
        out.append(f'<rect x="{x - s / 2:.1f}" y="{y - s / 2:.1f}" width="{s}" height="{s}" transform="rotate({rot:.0f} {x:.1f} {y:.1f})"/>')
    for _ in range(3):
        x, y = rng.uniform(10, w - 10), rng.uniform(10, h - 10)
        out.append(f'<path d="{star(x, y, rng.choice([4, 5, 6]), .14)}"/>')
    write("specks", f'<g fill="#000">{"".join(out)}</g>', f"0 0 {w} {h}")


# ------------------------------------------------------- the top bar's sparkles
BAR_W, BAR_H = 640, 56
TINTS = ["#ffffff", "#ffffff", "#ffd9f2", "#d6f7ff", "#fff3b8"]


def bar(name, seed, stars, dots):
    """One tile of sparkles for the top bar: four-pointed stars, each in its own
    soft glow, over a little fine dust. The stars keep to the bar's upper and
    lower edges, clear of the words along its middle, and nothing crosses a
    tile's ends. Never use a noise filter here: it looks like TV static."""
    rng = random.Random(seed)
    defs = "".join(
        f'<radialGradient id="g{i}"><stop offset="0" stop-color="{c}" stop-opacity=".75"/>'
        f'<stop offset=".35" stop-color="{c}" stop-opacity=".22"/><stop offset="1" stop-color="{c}" stop-opacity="0"/></radialGradient>'
        for i, c in enumerate(TINTS))
    out = []
    for _ in range(dots):
        x, y = rng.uniform(4, BAR_W - 4), rng.uniform(3, BAR_H - 3)
        middle = abs(y - BAR_H / 2) < 13
        r = rng.uniform(.5, .8) if middle else rng.uniform(.6, 1.3)
        o = rng.uniform(.2, .4) if middle else rng.uniform(.4, .85)
        out.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{r:.1f}" fill="{rng.choice(TINTS)}" fill-opacity="{o:.2f}"/>')
    for n in range(stars):
        # Spread along the bar, with a wobble so the spacing isn't even.
        x = (n + .5 + rng.uniform(-.32, .32)) * BAR_W / stars
        x = min(max(x, 16), BAR_W - 16)
        s = rng.choice([4.5, 5.5, 7, 9])
        y = rng.uniform(s + 1, 13) if rng.random() < .5 else rng.uniform(BAR_H - 13, BAR_H - s - 1)
        i = rng.randrange(len(TINTS))
        out.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{s * 1.15:.1f}" fill="url(#g{i})"/>'
                   f'<path d="{star(x, y, s, .09)}" fill="#fff"/>')
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{BAR_W}" height="{BAR_H}" viewBox="0 0 {BAR_W} {BAR_H}">'
           f'<defs>{defs}</defs>{"".join(out)}</svg>\n')
    path = os.path.join(OUT, f"glitter-4-bar-{name}.svg")
    with open(path, "w") as f:
        f.write(svg)
    print(path, len(svg.encode()))


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    # The ball and the butterflies are human-made art now
    # (scripts/glitter_openclipart.py, #478 v2); ball(), wing() and
    # butterfly_body() are no longer written.
    sparkle()
    specks()
    bar("a", 11, 11, 46)
    bar("b", 29, 9, 22)
