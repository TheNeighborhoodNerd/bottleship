"""Writes the Gothic scene's moon into themes/gothic/art/.

2026-12-03: the moon brighter and more like the real moon, showing the
real moon's phase tonight (a crescent when it is a crescent, full when full).

  (0.0.3: the face is now the moon in the owner's painting, so only the phases are
  written; face() is kept for a scene that wants a drawn moon again.)
  gothic-4-moon.svg    the moon's face, full: pale grey with the dark seas
                       (maria) and the bright craters where they really are on
                       the side we see, north up as seen from the north, and
                       darker towards the rim like the real one
  gothic-4-phases.svg  the night side, 30 frames side by side, one for each
                       day of the moon's month (frame 0 new, 15 full); black on
                       clear, used as a mask, so scene.css colours it

The page says which frame tonight is (`data-moon` on the scene layer, worked
out in src/theme/moon.rs), and scene.css moves the mask to that frame.

The seas are soft blobs, not a photograph: close enough to know the face
(the "man in the moon"), and a few kilobytes. Positions are on a disc of
radius 1, x to the right, y down, as the moon looks from the northern half
of the world.

Run: python3 -I scripts/gothic_moon.py
A changed picture needs a new number in its name (see scene.css and gothic.rs).
"""
import math
import os

HERE = os.path.dirname(os.path.abspath(__file__))
ART = os.path.join(HERE, "..", "themes", "gothic", "art")
FRAMES = 30

# (name, x, y, rx, ry, turn in degrees, darkness 0..1)
SEAS = [
    ("Oceanus Procellarum", -0.60, -0.02, 0.27, 0.46, 12, 0.70),
    ("Mare Imbrium", -0.27, -0.44, 0.30, 0.24, -10, 0.85),
    ("Mare Frigoris", -0.02, -0.76, 0.42, 0.075, -4, 0.65),
    ("Mare Serenitatis", 0.20, -0.42, 0.17, 0.16, 0, 0.85),
    ("Mare Tranquillitatis", 0.38, -0.13, 0.22, 0.17, 25, 0.90),
    ("Mare Vaporum", 0.02, -0.25, 0.10, 0.07, 0, 0.60),
    ("Sinus Medii", -0.02, -0.04, 0.06, 0.05, 0, 0.45),
    ("Mare Crisium", 0.74, -0.30, 0.10, 0.13, 0, 0.90),
    ("Mare Fecunditatis", 0.62, 0.13, 0.13, 0.19, -15, 0.75),
    ("Mare Nectaris", 0.42, 0.30, 0.08, 0.09, 0, 0.70),
    ("Mare Nubium", -0.18, 0.36, 0.20, 0.15, 10, 0.65),
    ("Mare Cognitum", -0.36, 0.17, 0.11, 0.09, 0, 0.55),
    ("Mare Humorum", -0.55, 0.38, 0.09, 0.09, 0, 0.75),
    ("Mare Insularum", -0.40, -0.05, 0.13, 0.10, 0, 0.55),
]

# (name, x, y, r, rays)
CRATERS = [
    ("Tycho", -0.12, 0.72, 0.035, 14),
    ("Copernicus", -0.33, -0.16, 0.030, 9),
    ("Kepler", -0.62, -0.10, 0.020, 6),
    ("Aristarchus", -0.76, -0.38, 0.018, 0),
    ("Plato", -0.10, -0.80, 0.025, 0),
    ("Proclus", 0.68, -0.18, 0.012, 0),
]


def blobs():
    """Each sea as its main ellipse and two smaller ones off its sides, so the
    edges wander like the real ones instead of being clean ovals."""
    for name, x, y, rx, ry, turn, dark in SEAS:
        yield name, x, y, rx, ry, turn, dark
        k = sum(map(ord, name))
        for side in (-1, 1):
            dx = side * rx * (0.45 + (k % 7) / 30)
            dy = ry * (((k >> side % 3) % 5) - 2) / 6
            yield name, x + dx, y + dy, rx * 0.55, ry * 0.6, turn + 25 * side, dark * 0.8


def face() -> str:
    seas = "".join(
        f'<ellipse cx="{100 + 100 * x:.1f}" cy="{100 + 100 * y:.1f}" rx="{100 * rx:.1f}" '
        f'ry="{100 * ry:.1f}" transform="rotate({turn} {100 + 100 * x:.1f} {100 + 100 * y:.1f})" '
        f'fill="#77746c" fill-opacity="{0.8 * dark:.2f}"/>'
        for _, x, y, rx, ry, turn, dark in blobs()
    )
    rays = []
    spots = []
    for _, x, y, r, count in CRATERS:
        cx, cy = 100 + 100 * x, 100 + 100 * y
        for i in range(count):
            angle = 2 * math.pi * i / count + 0.4
            length = 100 * (0.25 + 0.2 * ((i * 7) % 5) / 4)
            ex, ey = cx + length * math.cos(angle), cy + length * math.sin(angle)
            rays.append(f'<line x1="{cx:.1f}" y1="{cy:.1f}" x2="{ex:.1f}" y2="{ey:.1f}"/>')
        spots.append(
            f'<circle cx="{cx:.1f}" cy="{cy:.1f}" r="{100 * r * 1.8:.1f}" fill="#fbf9f2" fill-opacity="0.35" filter="url(#blur1)"/>'
            f'<circle cx="{cx:.1f}" cy="{cy:.1f}" r="{100 * r * 0.7:.1f}" fill="#fffdf6" fill-opacity="0.7"/>'
        )
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200">'
        "<defs>"
        '<radialGradient id="lit" cx="50%" cy="50%" r="50%">'
        '<stop offset="0" stop-color="#f1eee6"/><stop offset="0.7" stop-color="#e6e2d8"/>'
        '<stop offset="0.93" stop-color="#cbc7bd"/><stop offset="1" stop-color="#b3afa6"/>'
        "</radialGradient>"
        '<filter id="soft" x="-10%" y="-10%" width="120%" height="120%"><feGaussianBlur stdDeviation="3.4"/></filter>'
        '<filter id="blur1" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="0.8"/></filter>'
        '<filter id="grain" x="0" y="0" width="100%" height="100%">'
        '<feTurbulence type="fractalNoise" baseFrequency="0.09" numOctaves="3" seed="7"/>'
        '<feColorMatrix values="0 0 0 0 0.25  0 0 0 0 0.24  0 0 0 0 0.22  0 0 0 0.45 -0.12"/>'
        "</filter>"
        '<clipPath id="disc"><circle cx="100" cy="100" r="100"/></clipPath>'
        "</defs>"
        '<g clip-path="url(#disc)">'
        '<circle cx="100" cy="100" r="100" fill="url(#lit)"/>'
        f'<g filter="url(#soft)">{seas}</g>'
        f'<g stroke="#fffdf6" stroke-opacity="0.16" stroke-width="1.1" stroke-linecap="round" filter="url(#soft)">{"".join(rays)}</g>'
        f"{''.join(spots)}"
        '<rect width="200" height="200" filter="url(#grain)"/>'
        # The rim, darker as the real moon is (limb darkening).
        '<circle cx="100" cy="100" r="99" fill="none" stroke="#8d8981" stroke-opacity="0.35" stroke-width="3" filter="url(#soft)"/>'
        "</g></svg>"
    )


def night(frame: int) -> str:
    """The dark part of the disc, `frame` days into the moon's month: a half
    disc on the dark side and the terminator, a half ellipse, closing it."""
    f = frame / FRAMES
    if frame == 0:
        return '<circle cx="0" cy="0" r="0.96"/>'
    if frame == FRAMES // 2:
        return ""
    rx = abs(math.cos(2 * math.pi * f))
    waxing = f < 0.5
    crescent = f < 0.25 or f > 0.75
    # Waxing: dark on the left (top to bottom round the left: sweep 0).
    limb = 0 if waxing else 1
    # Back up the terminator: a crescent's shadow reaches past the middle.
    if waxing:
        back = 0 if crescent else 1
    else:
        back = 1 if crescent else 0
    return (
        f'<path d="M0 -0.96 A0.96 0.96 0 0 {limb} 0 0.96 '
        f'A{0.96 * rx:.4f} 0.96 0 0 {back} 0 -0.96Z"/>'
    )


def phases() -> str:
    frames = "".join(
        f'<g transform="translate({100 * i + 50} 50) scale(50)">{night(i)}</g>'
        for i in range(FRAMES)
    )
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {100 * FRAMES} 100">'
        f"{frames}</svg>"
    )


def main() -> None:
    for name, body in (("gothic-4-phases.svg", phases()),):
        with open(os.path.join(ART, name), "w", encoding="utf-8") as out:
            out.write(body + "\n")
        print(name, len(body), "bytes")


if __name__ == "__main__":
    main()
