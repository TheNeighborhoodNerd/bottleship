"""Writes the Gothic scene's bat flipbooks into themes/gothic/art/.

The bats are drawn from a small 3D model, not by hand, so they turn and fold
like real bats (the owner asked for bats like the stock "bat colony" clips: a stream
of bats crossing side to side, wings swinging up and down and folding on the
way up, and a few that hang about). Every flying bat faces the way it flies. Each
picture is a strip of frames side by side, black on clear, and
scene.css steps through them (`mask-position`, `steps()`) while the bat itself
glides smoothly across the sky. No motion lives in the files.

  gothic-N-bat.svg       one bat side on, one wingbeat in 16 frames
  gothic-3-colony-a.svg  a wide, loose swarm of small bats, all heading left,
  gothic-3-colony-b.svg  each beating in its own time (16 frames); after the
                         bottom of the "bat colony" clip (2026-12-03)
  gothic-N-hanging.svg   a bat hanging upside down, in the same cell as bat
  gothic-N-roost.svg     the bat that sleeps on the branch, in its units

The model: a body, head, ears and tail, and two wings, each an arm (shoulder,
elbow, wrist) and three fingers with the skin between them scalloped. A
wingbeat swings the wing down fast and up slower; on the way up the wing
folds (elbow and fingers close) and the hand trails behind the arm, as in
slow-motion footage. Everything is then turned to the camera, given a little
perspective, and its outline written as plain paths.

Run: python3 -I scripts/gothic_bats.py
A changed picture needs a new number in its name (see scene.css and gothic.rs).
"""
import math
import os
import random

OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "themes", "gothic", "art")
N = 2  # bump for every change, and rename the files in scene.css and gothic.rs
CELL_W, CELL_H = 120, 80  # one frame, in picture units


# ------------------------------------------------------------------ vectors
def add(a, b): return (a[0] + b[0], a[1] + b[1], a[2] + b[2])
def sub(a, b): return (a[0] - b[0], a[1] - b[1], a[2] - b[2])
def mul(a, k): return (a[0] * k, a[1] * k, a[2] * k)
def dot(a, b): return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
def cross(a, b): return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])
def unit(a): return mul(a, 1 / math.sqrt(dot(a, a)))
def lerp(a, b, t): return add(a, mul(sub(b, a), t))


def rot_x(p, ang, about=(0, 0, 0)):
    """Turn p about a line parallel to the body's long axis (x) through `about`."""
    q = sub(p, about)
    c, s = math.cos(ang), math.sin(ang)
    return add(about, (q[0], q[1] * c - q[2] * s, q[1] * s + q[2] * c))


def rot_z(p, ang, about=(0, 0, 0)):
    """Turn p about a vertical line through `about` (sweeps a wing back)."""
    q = sub(p, about)
    c, s = math.cos(ang), math.sin(ang)
    return add(about, (q[0] * c - q[1] * s, q[0] * s + q[1] * c, q[2]))


def bezier(a, ctrl, b, n):
    """Points along a curved edge from a to b (a excluded, b included)."""
    out = []
    for i in range(1, n + 1):
        t = i / n
        out.append(add(add(mul(a, (1 - t) ** 2), mul(ctrl, 2 * t * (1 - t))), mul(b, t * t)))
    return out


def hull(points):
    """Convex outline of 2D points (monotone chain)."""
    pts = sorted(set(points))
    if len(pts) < 3:
        return pts

    def turn(o, a, b):
        return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])

    lower, upper = [], []
    for p in pts:
        while len(lower) >= 2 and turn(lower[-2], lower[-1], p) <= 0:
            lower.pop()
        lower.append(p)
    for p in reversed(pts):
        while len(upper) >= 2 and turn(upper[-2], upper[-1], p) <= 0:
            upper.pop()
        upper.append(p)
    return lower[:-1] + upper[:-1]


def ellipsoid(centre, radii, n=10):
    pts = []
    for i in range(n):
        th = math.pi * (i + 0.5) / n
        for j in range(2 * n):
            ph = 2 * math.pi * j / (2 * n)
            pts.append(add(centre, (radii[0] * math.cos(th),
                                    radii[1] * math.sin(th) * math.cos(ph),
                                    radii[2] * math.sin(th) * math.sin(ph))))
    return pts


# ------------------------------------------------------------------ the bat
# x forward, y to the bat's right, z up. Body length about 1.
SHOULDER = (0.10, 0.03, 0.03)  # inside the body, so the skin joins it
ELBOW = (-0.02, 0.42, 0.02)
WRIST = (0.14, 0.80, 0.0)
THUMB = (0.21, 0.78, 0.02)
TIP3 = (-0.06, 1.62, 0.0)   # the long finger: the wingtip
TIP4 = (-0.44, 1.26, 0.0)
TIP5 = (-0.58, 0.80, 0.0)
FOOT = (-0.36, 0.04, -0.02)


def wing(phase, side, lag_gain=0.55):
    """One wing's outline (3D points) at `phase` (0..1, 0 = wings at the top).

    The downstroke takes 45% of the beat. The arm swings through about 105
    degrees; the hand lags the arm (lag_gain), and on the upstroke the wing
    folds: the elbow and fingers close in and sweep back.
    """
    down = 0.45
    if phase < down:
        u = phase / down                      # 0..1 down
        stroke = math.cos(math.pi * u)        # +1 top .. -1 bottom
        speed = -math.sin(math.pi * u)        # moving down
        fold = 0.0
    else:
        u = (phase - down) / (1 - down)       # 0..1 up
        stroke = -math.cos(math.pi * u)
        speed = math.sin(math.pi * u)
        fold = math.sin(math.pi * u) ** 1.3   # most folded halfway up
    arm = math.radians(12 + 55 * stroke)      # +67 up .. -43 down
    hand = -lag_gain * speed * math.radians(38)

    elbow = lerp(ELBOW, (-0.06, 0.30, 0.02), fold * 0.8)
    wrist = lerp(WRIST, (0.02, 0.56, 0.0), fold * 0.9)
    tips = []
    for tip, back in ((TIP3, 0.95), (TIP4, 0.8), (TIP5, 0.55)):
        t = add(wrist, sub(tip, WRIST))       # the hand moves with the wrist
        t = rot_z(t, -fold * back, wrist)     # fingers fold back along the arm
        t = lerp(wrist, t, 1 - 0.45 * fold)   # and close up
        tips.append(t)
    thumb = add(wrist, sub(THUMB, WRIST))

    # The hand turns about the wrist, then the whole wing about the shoulder.
    tips = [rot_x(t, hand, wrist) for t in tips]
    pts_arm = [SHOULDER, elbow, wrist, thumb]
    pts = [rot_x(p, arm, SHOULDER) for p in pts_arm + tips]
    sh, el, wr, th, t3, t4, t5 = pts
    foot = FOOT

    def scallop(a, b, depth):
        mid = lerp(a, b, 0.5)
        return bezier(a, lerp(mid, wr, depth), b, 4)

    outline = [sh]
    outline += bezier(sh, add(lerp(sh, wr, 0.5), (0.09, 0, 0.02)), wr, 3)  # front skin
    outline += [th, wr, t3]
    outline += scallop(t3, t4, 0.42)
    outline += scallop(t4, t5, 0.42)
    outline += bezier(t5, lerp(lerp(t5, foot, 0.5), el, 0.45), foot, 5)
    if side < 0:
        outline = [(p[0], -p[1], p[2]) for p in outline]
    return outline


def body_parts(phase):
    """The body, head, ears and tail, bobbing against the wings."""
    bob = 0.035 * math.sin(2 * math.pi * phase)
    lift = (0, 0, bob)
    parts = [
        ellipsoid((0.0, 0, 0.0), (0.27, 0.10, 0.095)),
        ellipsoid((0.30, 0, 0.03), (0.095, 0.075, 0.075)),
        ellipsoid((0.39, 0, 0.01), (0.05, 0.035, 0.035), 6),
    ]
    flat = []
    for side in (1, -1):
        flat.append([(0.27, 0.03 * side, 0.08), (0.24, 0.07 * side, 0.2), (0.33, 0.05 * side, 0.09)])
    # The tail skin between the legs.
    flat.append([(-0.22, 0.07, -0.02), (-0.40, 0.13, -0.03), (-0.50, 0.0, -0.02),
                 (-0.40, -0.13, -0.03), (-0.22, -0.07, -0.02)])
    return [[add(p, lift) for p in part] for part in parts], [[add(p, lift) for p in f] for f in flat]


# ------------------------------------------------------------------ camera
class Camera:
    def __init__(self, yaw=0.0, below=0.3, distance=7.0):
        """A camera at the bat's right side, so it flies to the left.

        yaw: degrees the bat turns towards (+) or away from (-) you. The bats
        use -42 to -60: heading left and a little away, which shows the wings
        as a V and then a hat shape, as in the colony clip. below: how far under the
        bat the camera sits (0 = level). The horizon stays level.
        """
        a = math.radians(yaw)
        self.d = unit((math.sin(a), math.cos(a), -below))
        v = mul(self.d, -1)
        r = unit(cross(v, (0, 0, 1)))
        if dot((1, 0, 0), r) > 0:
            r = mul(r, -1)
        self.r, self.up = r, cross(r, v)
        if self.up[2] < 0:
            self.up = mul(self.up, -1)
        self.f = distance

    def project(self, p):
        k = self.f / (self.f - dot(p, self.d))
        return (dot(p, self.r) * k, -dot(p, self.up) * k)


def bat_shapes(phase, cam):
    """Every outline of one bat at `phase`, as 2D polygons."""
    shapes = []
    solids, flats = body_parts(phase)
    for side in (1, -1):
        shapes.append([cam.project(p) for p in wing(phase, side)])
    for s in solids:
        shapes.append(hull([cam.project(p) for p in s]))
    for f in flats:
        shapes.append([cam.project(p) for p in f])
    return shapes


def path(poly, dx, dy, scale, step=1.6):
    """One outline in whole units, skipping points nearer than `step` to the
    last one kept (small bats get simpler, and the files stay small)."""
    out, last = [], None
    for x, y in poly:
        q = (round(x * scale + dx), round(y * scale + dy))
        if last is None or math.hypot(q[0] - last[0], q[1] - last[1]) >= step:
            out.append(q)
            last = q
    if len(set(out)) < 3:
        return ""
    return '<path d="M' + " L".join(f"{x} {y}" for x, y in out) + 'Z"/>'


def fit(cam, box):
    """Scale and centre so every frame of this bat fits `box` (x, y, w, h)."""
    pts = [q for k in range(32) for poly in bat_shapes(k / 32, cam) for q in poly]
    x0, x1 = min(p[0] for p in pts), max(p[0] for p in pts)
    y0, y1 = min(p[1] for p in pts), max(p[1] for p in pts)
    scale = min(box[2] / (x1 - x0), box[3] / (y1 - y0))
    return scale, box[0] + box[2] / 2 - (x0 + x1) / 2 * scale, box[1] + box[3] / 2 - (y0 + y1) / 2 * scale


def write(name, w, h, body, version=N):
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" '
           f'width="{w}" height="{h}">{body}</svg>\n')
    out = os.path.join(OUT, f"gothic-{version}-{name}.svg")
    with open(out, "w") as f:
        f.write(svg)
    print(out, len(svg.encode()), "bytes")


def strip(name, frames, cell, bats):
    """A strip of `frames` cells, each `cell` (w, h) wide.

    bats: (camera, beats per loop, phase offset, box in the cell, bob) for
    each bat; bob is how far it rises and falls over the loop, in units.
    """
    cw, ch = cell
    paths = []
    fits = [fit(b[0], b[3]) for b in bats]
    for i in range(frames):
        for (cam, beats, offset, _, bob), (scale, x, y) in zip(bats, fits):
            phase = (i * beats / frames + offset) % 1
            # The body rises on the downstroke and sinks on the upstroke.
            dy = -bob * math.sin(2 * math.pi * phase)
            for poly in bat_shapes(phase, cam):
                paths.append(path(poly, i * cw + x, y + dy, scale))
    # One <path> per part: parts that overlap always add up. (A folded wing
    # can cross itself, and in a single path that loop would cut a hole.)
    write(name, frames * cw, ch, "".join(paths))


# ------------------------------------------------------------------ roosting
# A bat hanging upside down, wings wrapped round it: feet hooked at the top,
# ears at the bottom. Drawn flat in a 120 x 80 cell, feet at (60, 0).
HANGING = [(57, 0), (58.5, 7), (61.5, 7), (63, 0), (64.5, 1), (63.5, 9),
           (70, 16), (73, 28), (72, 40), (68.5, 47), (65, 50), (66.5, 57),
           (63, 53), (60, 55), (57, 53), (53.5, 57), (55, 50), (51.5, 47),
           (48, 40), (47, 28), (50, 16), (56.5, 9), (55.5, 1)]
# Where the bats hang under the branch, in the branch picture's units
# (gothic-1-branch.svg: viewBox 1040 96 420 104). The first two take off;
# the third sleeps through it.
HANG_AT = [(1150, 179.6), (1205, 178.6), (1332, 172)]


def hanging(name):
    pts = " L".join(f"{x:g} {y:g}" for x, y in HANGING)
    write(name, CELL_W, CELL_H, f'<path d="M{pts}Z"/>')


def roost(name, scale=0.4):
    """The sleeper, drawn where it hangs on the branch."""
    x0, y0 = HANG_AT[2]
    pts = " L".join(f"{x0 + (x - 60) * scale:.1f} {y0 + y * scale:.1f}" for x, y in HANGING)
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="1040 96 420 104" '
           f'width="420" height="104"><path d="M{pts}Z"/></svg>\n')
    out = os.path.join(OUT, f"gothic-{N}-{name}.svg")
    with open(out, "w") as f:
        f.write(svg)
    print(out, len(svg.encode()), "bytes")


SWARM_N = 3  # the swarm pictures' own number (bump on every change to them)
# Each bat is drawn once per wingbeat frame, REF units wide, and every bat in
# the swarm is a <use> of those drawings: 50 bats cost little more than one.
REF = (40, 30)
# A few slightly different headings (all to the left), so the swarm doesn't
# look stamped out.
LOOKS = [Camera(yaw=-56, below=0.45), Camera(yaw=-46, below=0.3)]


def swarm(name, seed, count, cell=(640, 170), frames=16):
    """A wide, loose swarm of small bats, like the bottom of the colony clip:
    scattered over a broad band that is thicker in the middle, a few near
    (bigger) and most far (small), each beating its wings in its own time.
    All of them head left."""
    rng = random.Random(seed)
    cw, ch = cell
    defs = []
    for v, cam in enumerate(LOOKS):
        scale, x, y = fit(cam, (0, 0) + REF)
        for j in range(frames):
            parts = "".join(path(poly, x, y, scale, step=1.3) for poly in bat_shapes(j / frames, cam))
            defs.append(f'<g id="b{v}{j:x}">{parts}</g>')
    uses = [[] for _ in range(frames)]
    for _ in range(count):
        size = 13 + 19 * rng.random() ** 1.8  # mostly small, a few near ones
        u = rng.random()
        x = 6 + u * (cw - size - 12)
        # A shallow arc, thicker in the middle, as the clip's swarm is.
        spread = (0.22 + 0.55 * math.sin(math.pi * u)) * ch / 2
        y = ch * 0.55 - 18 * math.sin(math.pi * u) + rng.gauss(0, spread / 2)
        y = min(max(y, 4), ch - size * 0.75 - 4)
        v = rng.randrange(len(LOOKS))
        beats = rng.choice((1, 2, 2))
        offset = rng.randrange(frames)
        bob = size * rng.uniform(0.06, 0.12)
        k = size / REF[0]
        for i in range(frames):
            j = (i * beats + offset) % frames
            dy = -bob * math.sin(2 * math.pi * j / frames)
            uses[i].append(f'<use href="#b{v}{j:x}" transform="matrix({k:.3g} 0 0 {k:.3g} '
                           f'{i * cw + x:.1f} {y + dy:.1f})"/>')
    write(name, frames * cw, ch, "<defs>" + "".join(defs) + "</defs>" + "".join(u for f in uses for u in f),
          version=SWARM_N)


if __name__ == "__main__":
    # One bat flying left and a little away, seen from behind and below: the moon bat and the two
    # that take off from the branch.
    strip("bat", 16, (CELL_W, CELL_H), [(Camera(yaw=-50, below=0.4), 1, 0.0, (4, 4, 112, 72), 0)])
    # The colony crossing the sky: two wide, loose swarms, one behind the other.
    swarm("colony-a", 7, 30)
    swarm("colony-b", 11, 22, cell=(520, 150))
    hanging("hanging")
    roost("roost")
