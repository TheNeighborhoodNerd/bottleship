#!/usr/bin/env python3
# Natural Earth 1:110m countries (public domain), commit ca96624a56bd078437bca8184e78163e5039ad19, 2026-11-30.
"""Makes src/boards/world-map.tsv from Natural Earth's 1:110m countries (public
domain, naturalearthdata.com; github.com/nvkelso/natural-earth-vector).

Each line: two-letter code, a tab, the country's outline as an SVG path in an
Equal Earth projection, 1000 wide. The first line: the view box. Antarctica is
left out; Kosovo is XK (Natural Earth's code is -99); other -99 shapes
(Northern Cyprus, Somaliland) are left out. After the shapes, one `centre` line per country: its code and
Natural Earth's label point (longitude and latitude) for the globe.

Usage: python3 -I scripts/world-map.py ne_110m_admin_0_countries.geojson [step] > src/boards/world-map.tsv
(step: the smallest move kept between points, in map units; 2 by default)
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

def main(path, step):
    features = json.load(open(path))['features']
    xmax, _ = equal_earth(180, 0)
    _, ymax = equal_earth(0, 90)
    scale = 500 / xmax
    out = []
    centres = {}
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
        d = []
        for poly in polys:
            ring = poly[0]
            pts = []
            for lon, lat in ring:
                x, y = equal_earth(lon, lat)
                x, y = round(500 + x * scale), round(-y * scale)
                if pts and abs(pts[-1][0] - x) + abs(pts[-1][1] - y) < step:
                    continue
                pts.append((x, y))
            if len(pts) < 3:
                continue
            lo_y = min(lo_y, *(y for _, y in pts)); hi_y = max(hi_y, *(y for _, y in pts))
            first = pts[0]
            rel = [f'M{first[0]} {first[1]}']
            last = first
            for x, y in pts[1:]:
                rel.append(f'l{x - last[0]} {y - last[1]}')
                last = (x, y)
            d.append(''.join(rel) + 'z')
        if d:
            out.append((code, ''.join(d)))
            # Natural Earth's own label point: where the country's name would
            # sit on a map. The globe turns to it and puts its marker there.
            centres[code] = (p.get('LABEL_X'), p.get('LABEL_Y'))
    print(f'viewbox\t0 {lo_y - 2} 1000 {hi_y - lo_y + 4}')
    # Largest first, so an enclave (Lesotho in South Africa) is drawn on top
    # of the country around it; ties by code, so the file is the same each run.
    for code, d in sorted(out, key=lambda item: (-len(item[1]), item[0])):
        print(f'{code}\t{d}')
    # One line per country with a label point: `centre`, a tab, the code,
    # longitude and latitude in degrees (spaces between), by code.
    for code in sorted(centres):
        lon, lat = centres[code]
        if lon is not None and lat is not None:
            print(f'centre\t{code} {lon:.2f} {lat:.2f}')

if __name__ == '__main__':
    main(sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 2)
