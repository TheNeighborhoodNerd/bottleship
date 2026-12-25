#!/usr/bin/env python3
# Natural Earth 1:110m countries (public domain), commit ca96624a56bd078437bca8184e78163e5039ad19, 2026-11-30.
"""Makes src/boards/world-map.tsv from Natural Earth's 1:110m countries (public
domain, naturalearthdata.com; github.com/nvkelso/natural-earth-vector).

Each line: two-letter code, a tab, the country's outline as an SVG path in an
Equal Earth projection, 1000 wide. The first line: the view box. Antarctica is
left out; Kosovo is XK (Natural Earth's code is -99); other -99 shapes
(Northern Cyprus, Somaliland) are left out.

Usage: python3 -I scripts/world-map.py ne_110m_admin_0_countries.geojson [step] > src/boards/world-map.tsv
(step: the smallest move kept between points, in map units; 2 by default)

The Map page's own map is finer, 8000 wide, so a country opened closer still has its coast, and it has
the small countries the other one leaves out:
(with a `sea` line, the world's edge, and a `grid` line, every 30 degrees)
python3 -I scripts/world-map.py ne_50m_admin_0_countries.geojson 7 8000 > src/boards/world-map-fine.tsv
"""
import json, math, sys

A1, A2, A3, A4 = 1.340264, -0.081106, 0.000893, 0.003796
M = math.sqrt(3) / 2

def equal_earth(lon, lat):
    l, p = math.radians(lon), math.radians(lat)
    t = math.asin(M * math.sin(p))
    t2 = t * t; t6 = t2 * t2 * t2
    x = l * math.cos(t) / (M * (A1 + 3 * A2 * t2 + t6 * (7 * A3 + 9 * A4 * t2)))
    y = t * (A1 + A2 * t2 + t6 * (A3 + A4 * t2))
    return x, y

def path_of(pts):
    rel = [f'M{pts[0][0]} {pts[0][1]}']
    rel += [f'l{b[0] - a[0]} {b[1] - a[1]}' for a, b in zip(pts, pts[1:])]
    return ''.join(rel)

def outline(polys, scale, half, step):
    """A country's path, and how far up and down it goes."""
    d, edge = [], []
    for poly in polys:
        pts = []
        for lon, lat in poly[0]:
            x, y = equal_earth(lon, lat)
            x, y = round(half + x * scale), round(-y * scale)
            if pts and abs(pts[-1][0] - x) + abs(pts[-1][1] - y) < step:
                continue
            pts.append((x, y))
        if len(pts) >= 3:
            edge += [y for _, y in pts]
            d.append(path_of(pts) + 'z')
    return ''.join(d), edge

def main(path, step, width=1000):
    features = json.load(open(path))['features']
    xmax, _ = equal_earth(180, 0)
    _, ymax = equal_earth(0, 90)
    half = width // 2
    scale = half / xmax
    out = {}
    lo_y, hi_y = 1e9, -1e9
    for f in features:
        p = f['properties']
        code = p.get('ISO_A2_EH') or p.get('ISO_A2')
        if p.get('ADM0_A3') == 'KOS':
            code = 'XK'
        if not code or code == '-99' or code == 'AQ' or len(code) != 2:
            continue
        g = f['geometry']
        polys = g['coordinates'] if g['type'] == 'MultiPolygon' else [g['coordinates']]
        # A country too small for the step (Monaco) keeps every point it has.
        d, edge = outline(polys, scale, half, step)
        if not d:
            d, edge = outline(polys, scale, half, 1)
        if d:
            # One line per code: Australia's outlying islands are features of their own.
            out[code] = out.get(code, '') + d
            lo_y = min(lo_y, *edge); hi_y = max(hi_y, *edge)
    print(f'viewbox\t0 {lo_y - 2} {width} {hi_y - lo_y + 4}')
    # Largest first, so an enclave (Lesotho in South Africa) is drawn on top
    # of the country around it; ties by code, so the file is the same each run.
    for code, d in sorted(out.items(), key=lambda item: (-len(item[1]), item[0])):
        print(f'{code}\t{d}')
    if width > 1000:
        def line(points):
            at = [equal_earth(lon, lat) for lon, lat in points]
            return path_of([(round(half + x * scale), round(-y * scale)) for x, y in at])
        up = [(180, lat) for lat in range(-90, 91, 3)]
        down = [(-180, lat) for lat in range(90, -91, -3)]
        print(f'sea\t{line(up + down)}z')
        grid = [line([(lon, lat) for lat in range(-90, 91, 3)]) for lon in range(-150, 180, 30)]
        grid += [line([(-180, lat), (180, lat)]) for lat in range(-60, 90, 30)]
        print('grid\t' + ''.join(grid))

if __name__ == '__main__':
    main(sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 2,
         int(sys.argv[3]) if len(sys.argv) > 3 else 1000)
