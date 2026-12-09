#!/usr/bin/env python3
"""Draw the Cyberpunk theme's circuit board (#260): two masks, one tile.

    python3 -I scripts/cyber_board.py themes/cyberpunk/art

The tile is 1600 x 1200 and repeats with no seam: parts and traces live on a
grid whose edges meet (a torus), and a router joins the parts' pins with
45 degree bends, never crossing. One file is the traces, the other the parts,
so each has its own colour. The same seed gives the same files. Standard
library only.
"""

import heapq
import math
import random
import sys
from pathlib import Path

CELL = 10
COLS, ROWS = 160, 120
WIDE, TALL = COLS * CELL, ROWS * CELL
NOTE = (
    "<!-- A mask, drawn by scripts/cyber_board.py. Only its shape counts; the\n"
    "       colour comes from the theme's colour set (themes/cyberpunk/scene.css). -->"
)
AROUND = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)]


def num(value):
    return f"{value:.1f}".rstrip("0").rstrip(".") or "0"


def line(*points):
    return "M" + "L".join(f"{num(x)} {num(y)}" for x, y in points)


def box(x, y, w, h):
    return f"M{num(x)} {num(y)}h{num(w)}v{num(h)}h{num(-w)}z"


def ring(x, y, r):
    return f"M{num(x - r)} {num(y)}a{num(r)} {num(r)} 0 1 0 {num(2 * r)} 0a{num(r)} {num(r)} 0 1 0 {num(-2 * r)} 0z"


class Part:
    """A part's drawing, in pixels from its own corner.

    lines: drawn thin; solid: filled; pins: (column, row) cells, from the same
    corner, where a trace may end; faint: filled faintly.
    """

    def __init__(self, cols, rows):
        self.cols, self.rows = cols, rows
        self.lines, self.solid, self.faint, self.pins = [], [], [], []


def chip(side):
    """A square chip with legs on all four sides."""
    part = Part(side + 4, side + 4)
    a, b = 1.6 * CELL, (side + 2.4) * CELL
    part.lines += [box(a, a, b - a, b - a), ring(a + 9, a + 9, 2.5)]
    inner = side * CELL * 0.28
    mid = (side + 4) * CELL / 2
    part.faint.append(box(mid - inner, mid - inner, 2 * inner, 2 * inner))
    for k in range(side):
        at = (k + 2.5) * CELL
        part.solid += [box(at - 1.5, 5, 3, 10), box(at - 1.5, b + 1, 3, 10), box(5, at - 1.5, 10, 3), box(b + 1, at - 1.5, 10, 3)]
        part.pins += [(k + 2, 0), (k + 2, side + 3), (0, k + 2), (side + 3, k + 2)]
    return part


def long_chip(pins):
    """A long chip with two rows of legs and a notch."""
    part = Part(pins + 2, 7)
    part.lines += [box(10, 18, pins * CELL, 34), "M10 29a6 6 0 0 1 0 12"]
    for k in range(pins):
        at = (k + 1.5) * CELL
        part.solid += [box(at - 2, 6, 4, 10), box(at - 2, 54, 4, 10)]
        part.pins += [(k + 1, 0), (k + 1, 6)]
    return part


def ball_chip(side):
    """A chip on a grid of solder balls, its corner cut."""
    part = Part(side + 2, side + 2)
    w = (side + 2) * CELL
    part.lines.append(line((13, 5), (w - 5, 5), (w - 5, w - 5), (5, w - 5), (5, 13)) + "z")
    for r in range(side):
        for c in range(side):
            if 2 <= r < side - 2 and 2 <= c < side - 2:
                continue
            part.solid.append(ring((c + 1.5) * CELL, (r + 1.5) * CELL, 2.2))
    for k in range(0, side, 2):
        part.pins += [(k + 1, 0), (k + 1, side + 1), (0, k + 1), (side + 1, k + 1)]
    return part


def can(size):
    """A round capacitor seen from above, one half marked."""
    part = Part(size, size)
    m, r = size * CELL / 2, size * CELL / 2 - 6
    part.lines += [ring(m, m, r), line((m - 3, m - r * 0.45), (m + 3, m - r * 0.45)), line((m, m - r * 0.45 - 3), (m, m - r * 0.45 + 3))]
    part.faint.append(f"M{num(m - r)} {num(m)}a{num(r)} {num(r)} 0 0 0 {num(2 * r)} 0z")
    part.pins += [(size // 2, 0), (size // 2, size - 1)]
    return part


def small(upright):
    """A little two-pad part: a resistor or a capacitor."""
    part = Part(3, 5) if upright else Part(5, 3)
    if upright:
        part.solid += [box(9, 10, 12, 8), box(9, 32, 12, 8)]
        part.lines.append(box(7, 8, 16, 34))
        part.pins += [(1, 0), (1, 4)]
    else:
        part.solid += [box(10, 9, 8, 12), box(32, 9, 8, 12)]
        part.lines.append(box(8, 7, 34, 16))
        part.pins += [(0, 1), (4, 1)]
    return part


def diode():
    part = Part(7, 3)
    part.lines += [line((8, 15), (26, 15)), line((26, 7), (26, 23), (42, 15)) + "z", line((42, 7), (42, 23)), line((42, 15), (62, 15))]
    part.pins += [(0, 1), (6, 1)]
    return part


def crystal():
    part = Part(8, 5)
    part.lines += ["M24 10h32a15 15 0 0 1 0 30h-32a15 15 0 0 1 0-30z", "M27 15h26a10 10 0 0 1 0 20h-26a10 10 0 0 1 0-20z"]
    part.solid += [ring(28, 25, 2.5), ring(52, 25, 2.5)]
    part.pins += [(0, 2), (7, 2)]
    return part


def coil(turns):
    """A flat square coil, wound from the outside in."""
    size = turns * 2 + 3
    part = Part(size, size)
    low, high = 5.0, size * CELL - 5.0
    points = [(low, low)]
    for _ in range(turns):
        points += [(high, low), (high, high), (low, high), (low, low + CELL)]
        low, high = low + CELL, high - CELL
        points += [(low, low)]
    part.lines.append(line(*points))
    part.solid.append(ring(points[-1][0], points[-1][1], 3))
    part.pins += [(0, 0)]
    return part


def wave(bends, reach):
    """A trace folded back and forth to make it longer."""
    part = Part(bends * 2 + 1, reach + 2)
    points = [(0, 15)]
    for k in range(bends):
        x = (2 * k + 0.5) * CELL
        points += [(x, 15), (x, reach * CELL + 5), (x + CELL, reach * CELL + 5), (x + CELL, 15)]
    points.append(((bends * 2 + 1) * CELL, 15))
    part.lines.append(line(*points))
    part.pins += [(0, 1), (bends * 2, 1)]
    return part


def fingers(count):
    """The contacts of a card's edge."""
    part = Part(count * 2 + 1, 6)
    for k in range(count):
        part.solid.append(box((2 * k + 1) * CELL + 1, 12, 8, 34 if k % 4 else 26))
        part.pins.append((2 * k + 1, 0))
    part.lines.append(line((4, 52), (part.cols * CELL - 4, 52)))
    return part


def socket(count):
    """A row of holes for a plug, two deep."""
    part = Part(count + 2, 4)
    part.lines.append(box(6, 6, count * CELL + 8, 28))
    for k in range(count):
        for row in (15, 25):
            part.lines.append(ring((k + 1.5) * CELL, row, 2.6))
        part.pins += [(k + 1, 0), (k + 1, 3)]
    return part


def screw():
    """A screw hole in a ring of little holes."""
    part = Part(8, 8)
    part.lines += [ring(40, 40, 15), ring(40, 40, 30)]
    for k in range(12):
        turn = math.tau * k / 12
        part.solid.append(ring(40 + 22.5 * math.cos(turn), 40 + 22.5 * math.sin(turn), 1.8))
    return part


def mesh(cols, rows):
    """A patch of crossed lines: the board's ground."""
    part = Part(cols, rows)
    w, h = cols * CELL, rows * CELL
    part.lines.append(box(5, 5, w - 10, h - 10))
    low, right, foot = 5, w - 5, h - 5
    for k in range(low - (foot - low) + 14, right, 14):
        a, b = max(k, low), min(k + foot - low, right)
        if b - a > 3:
            ya, yb = low + a - k, low + b - k
            part.lines += [line((a, ya), (b, yb)), line((w - a, ya), (w - b, yb))]
    part.pins += [(0, rows // 2), (cols - 1, rows // 2)]
    return part


def holes(cols, rows):
    """A field of plated holes."""
    part = Part(cols, rows)
    for r in range(rows):
        for c in range(cols):
            part.lines.append(ring((c + 0.5) * CELL, (r + 0.5) * CELL, 2.2))
    return part


def build_parts(rng):
    """Big parts first, so the small ones fill what is left."""
    parts = [chip(16), chip(11), chip(8), chip(6), ball_chip(13), ball_chip(8)]
    parts += [long_chip(n) for n in (14, 10, 8, 7, 4, 4)]
    parts += [fingers(13), fingers(7), socket(10), socket(6), socket(5)]
    parts += [mesh(19, 11), mesh(11, 14), mesh(9, 7)]
    parts += [coil(4), coil(3), coil(2), wave(7, 5), wave(5, 7), wave(4, 3)]
    parts += [screw(), screw(), holes(7, 3), holes(4, 6), holes(5, 2), crystal(), crystal()]
    parts += [can(6), can(6), can(5), can(5), can(4), can(4), can(4)]
    tiny = [small(True) for _ in range(13)] + [small(False) for _ in range(13)] + [diode() for _ in range(5)]
    rng.shuffle(tiny)
    return parts + tiny


class Board:
    def __init__(self, seed):
        self.rng = random.Random(seed)
        self.taken = [[False] * COLS for _ in range(ROWS)]
        self.placed = []
        self.traces = []

    def room(self, part, col, row, gap):
        return not any(
            self.taken[(row + r) % ROWS][(col + c) % COLS]
            for r in range(-gap, part.rows + gap)
            for c in range(-gap, part.cols + gap)
        )

    def place(self, part):
        gap = 3 if part.cols * part.rows > 40 else 2
        best = None
        for _ in range(400):
            col, row = self.rng.randrange(COLS), self.rng.randrange(ROWS)
            if not self.room(part, col, row, gap):
                continue
            # Spread out: of the free spots tried, the one farthest from the rest.
            near = min((self.apart((col, row), (c, r)) for _, c, r in self.placed), default=0)
            if part.cols * part.rows <= 25:
                near = -abs(near - 11) + self.rng.uniform(0, 6)
            if best is None or near > best[0]:
                best = (near, col, row)
            if self.placed and self.rng.random() < 0.02:
                break
        if best is None:
            return
        _, col, row = best
        for r in range(part.rows):
            for c in range(part.cols):
                self.taken[(row + r) % ROWS][(col + c) % COLS] = True
        self.placed.append((part, col, row))

    @staticmethod
    def apart(a, b):
        dx, dy = abs(a[0] - b[0]) % COLS, abs(a[1] - b[1]) % ROWS
        return math.hypot(min(dx, COLS - dx), min(dy, ROWS - dy))

    def route(self, start, goals, limit):
        """The cheapest free way from a pin to any goal: straight on is
        cheapest, half turns allowed, sharp ones not. Cells are counted
        without wrapping, so a way can run over the tile's edge."""
        goals = set(goals)
        queue = [(0, 0, start, None)]
        best = {(start, None): 0}
        came = {}
        tick = 0
        while queue:
            cost, _, spot, way = heapq.heappop(queue)
            if cost > best.get((spot, way), 1e9):
                continue
            wrapped = (spot[0] % COLS, spot[1] % ROWS)
            if wrapped in goals and spot != start:
                path = [(spot, way)]
                while path[-1] in came:
                    path.append(came[path[-1]])
                return [p[0] for p in reversed(path)]
            for turn, (dx, dy) in enumerate(AROUND):
                bend = 0 if way is None else min((turn - way) % 8, (way - turn) % 8)
                if bend > 1:
                    continue
                to = (spot[0] + dx, spot[1] + dy)
                cell = (to[0] % COLS, to[1] % ROWS)
                if self.taken[cell[1]][cell[0]] and cell not in goals:
                    continue
                # Never squeeze diagonally between two taken cells.
                if dx and dy and (
                    self.taken[spot[1] % ROWS][to[0] % COLS] or self.taken[to[1] % ROWS][spot[0] % COLS]
                ):
                    continue
                price = cost + math.hypot(dx, dy) + 1.6 * bend
                if price > limit:
                    continue
                if price < best.get((to, turn), 1e9):
                    best[(to, turn)] = price
                    came[(to, turn)] = (spot, way)
                    tick += 1
                    heapq.heappush(queue, (price, tick, to, turn))
        return None

    def wire(self, share):
        pins = [
            (number, ((col + c) % COLS, (row + r) % ROWS))
            for number, (part, col, row) in enumerate(self.placed)
            for c, r in part.pins
        ]
        self.used = set()
        order = [pin for pin in pins]
        # Shuffle the parts but keep a part's own pins together, so that
        # neighbouring pins make neighbouring traces: a bus.
        turn = {number: self.rng.random() for number in range(len(self.placed))}
        order.sort(key=lambda pin: turn[pin[0]])
        for number, pin in order:
            if pin in self.used or self.rng.random() > share:
                continue
            goals = [
                other
                for other_number, other in pins
                if other_number != number and other not in self.used and self.apart(pin, other) < 46
            ]
            way = self.route(pin, goals, 64) if goals else None
            if not way:
                continue
            self.keep(way, False)
            self.used.add(pin)
            self.used.add((way[-1][0] % COLS, way[-1][1] % ROWS))

    def stubs(self, share):
        """Pins with nothing to join run a little way and end in a hole."""
        for part, col, row in self.placed:
            for c, r in part.pins:
                pin = ((col + c) % COLS, (row + r) % ROWS)
                if pin in self.used or self.rng.random() > share:
                    continue
                far = self.rng.randrange(3, 13)
                angle = self.rng.uniform(0, math.tau)
                aim = (round(pin[0] + far * math.cos(angle)) % COLS, round(pin[1] + far * math.sin(angle)) % ROWS)
                if self.taken[aim[1]][aim[0]]:
                    continue
                way = self.route(pin, [aim], far * 2.2)
                if way and len(way) > 2:
                    self.keep(way, True)
                    self.used.add(pin)

    def strays(self, count):
        """Long quiet traces through what is still empty, hole to hole."""
        for _ in range(count):
            a = (self.rng.randrange(COLS), self.rng.randrange(ROWS))
            b = ((a[0] + self.rng.randrange(8, 34)) % COLS, (a[1] + self.rng.randrange(-16, 17)) % ROWS)
            if self.taken[a[1]][a[0]] or self.taken[b[1]][b[0]]:
                continue
            way = self.route(a, [b], 50)
            if way and len(way) > 6:
                self.keep(way, True, True)

    def keep(self, way, hole_end, hole_start=False):
        for x, y in way:
            self.taken[y % ROWS][x % COLS] = True
        self.traces.append((way, hole_start, hole_end, self.rng.random()))


def copies(xs, ys):
    """The moves that bring a shape that runs over the edge back in."""
    return [
        (dx * WIDE, dy * TALL)
        for dx in (-2, -1, 0, 1, 2)
        for dy in (-2, -1, 0, 1, 2)
        if max(xs) + dx * WIDE > -8 and min(xs) + dx * WIDE < WIDE + 8 and max(ys) + dy * TALL > -8 and min(ys) + dy * TALL < TALL + 8
    ]


def corners(way):
    points = [way[0]]
    for before, here, after in zip(way, way[1:], way[2:]):
        if (here[0] - before[0], here[1] - before[1]) != (after[0] - here[0], after[1] - here[1]):
            points.append(here)
    points.append(way[-1])
    return [((x + 0.5) * CELL, (y + 0.5) * CELL) for x, y in points]


def head():
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDE}" height="{TALL}" viewBox="0 0 {WIDE} {TALL}">\n  {NOTE}\n'


def draw_traces(board):
    thin, thick, dashed, rings, dots = [], [], [], [], []
    for way, hole_start, hole_end, luck in board.traces:
        points = corners(way)
        for dx, dy in copies([p[0] for p in points], [p[1] for p in points]):
            moved = [(x + dx, y + dy) for x, y in points]
            (thick if luck < 0.12 else dashed if luck > 0.93 else thin).append(line(*moved))
            for end, hole in ((moved[0], hole_start), (moved[-1], hole_end)):
                if hole:
                    (rings if luck < 0.6 else dots).append(ring(*end, 3.4 if luck < 0.6 else 2.6))
    return (
        head()
        + '  <g fill="none" stroke="#000" stroke-linecap="round" stroke-linejoin="round">\n'
        + f'    <path stroke-opacity="0.6" stroke-width="1.1" d="{"".join(thin)}"/>\n'
        + f'    <path stroke-opacity="0.6" stroke-width="2.4" d="{"".join(thick)}"/>\n'
        + f'    <path stroke-opacity="0.6" stroke-width="1.2" stroke-dasharray="7 5" d="{"".join(dashed)}"/>\n'
        + f'    <path stroke-opacity="0.6" stroke-width="1.3" d="{"".join(rings)}"/>\n'
        + "  </g>\n"
        + f'  <path fill-opacity="0.6" d="{"".join(dots)}"/>\n</svg>\n'
    )


def draw_parts(board):
    text = head() + '  <g stroke="#000" stroke-linejoin="round" stroke-linecap="round">\n'
    for part, col, row in board.placed:
        x, y = col * CELL, row * CELL
        shapes = ""
        if part.lines:
            shapes += f'<path fill="none" stroke-opacity="0.75" stroke-width="1.1" d="{"".join(part.lines)}"/>'
        if part.solid:
            shapes += f'<path stroke="none" fill-opacity="0.7" d="{"".join(part.solid)}"/>'
        if part.faint:
            shapes += f'<path stroke="none" fill-opacity="0.22" d="{"".join(part.faint)}"/>'
        for dx, dy in copies([x, x + part.cols * CELL], [y, y + part.rows * CELL]):
            text += f'    <g transform="translate({x + dx} {y + dy})">{shapes}</g>\n'
    return text + "  </g>\n</svg>\n"


def main():
    out = Path(sys.argv[1])
    board = Board(int(sys.argv[2]) if len(sys.argv) > 2 else 2077)
    for part in build_parts(board.rng):
        board.place(part)
    board.wire(0.75)
    board.stubs(0.6)
    board.strays(130)
    for name, text in (("traces", draw_traces(board)), ("parts", draw_parts(board))):
        (out / f"cyberpunk-1-{name}.svg").write_text(text)
        print(name, len(text), "bytes")
    print(len(board.placed), "parts,", len(board.traces), "traces")


if __name__ == "__main__":
    main()
