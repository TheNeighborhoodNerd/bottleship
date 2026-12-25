// Futurism drawing library: background line art, window frames, the graph and the gauge, each drawn to
// the real size of its box. Only the chosen drawings are here; each keeps its number from the rating rounds.
// window.FU.bg[n](w, h) -> { svg, fade }   (fade says which way the art fades out)
// window.FU.frame[n](w, h) -> svg          (drawn behind the window's content)
// window.FU.chart[n](w, h, points, { max, warn, id }) -> svg
// window.FU.gauge(value) -> svg            (gauge 24: a tick ring, value blocks and a line needle)
(() => {
  const f1 = n => Math.round(n * 10) / 10;
  const rng = s => () => { s = (s * 16807) % 2147483647; return s / 2147483647; };
  const dia = (x, y, r) => `M${f1(x)} ${f1(y - r)}L${f1(x + r)} ${f1(y)}L${f1(x)} ${f1(y + r)}L${f1(x - r)} ${f1(y)}Z`;
  const pt = (cx, cy, r, a) => [f1(cx + r * Math.cos(a * Math.PI / 180)), f1(cy + r * Math.sin(a * Math.PI / 180))];
  const arc = (cx, cy, r, a0, a1) => { const [x0, y0] = pt(cx, cy, r, a0), [x1, y1] = pt(cx, cy, r, a1); return `M${x0} ${y0}A${r} ${r} 0 ${a1 - a0 > 180 ? 1 : 0} 1 ${x1} ${y1}`; };
  const band = (cx, cy, r0, r1, a0, a1) => { const [x0, y0] = pt(cx, cy, r1, a0), [x1, y1] = pt(cx, cy, r1, a1), [x2, y2] = pt(cx, cy, r0, a1), [x3, y3] = pt(cx, cy, r0, a0); const b = a1 - a0 > 180 ? 1 : 0; return `M${x0} ${y0}A${r1} ${r1} 0 ${b} 1 ${x1} ${y1}L${x2} ${y2}A${r0} ${r0} 0 ${b} 0 ${x3} ${y3}Z`; };
  // a terminal: hollow ring or filled dot
  const end = (x, y, r, strong) => r() < 0.5 ? `<circle class="${strong ? 'c-ring' : 'c-ring2'}" cx="${f1(x)}" cy="${f1(y)}" r="${strong ? 3.2 : 2.4}"/>` : `<circle class="${strong ? 'c-dot' : 'c-dot2'}" cx="${f1(x)}" cy="${f1(y)}" r="${strong ? 2.4 : 1.8}"/>`;
  // walk: start, heading in degrees (multiples of 45), steps of [length, turn]
  const walk = (x, y, hd, steps) => { let d = `M${f1(x)} ${f1(y)}`; for (const [len, turn] of steps) { hd += turn || 0; const r = hd * Math.PI / 180; x += Math.cos(r) * len; y += Math.sin(r) * len; d += `L${f1(x)} ${f1(y)}`; } return { d, x, y }; };
  const P = (cls, d) => d ? `<path class="${cls}" d="${d}"/>` : '';

  // fan of parallel traces from one edge, bending 45° outward (the rated-10 circuit piece)
  function fan(w, h, o) {
    const r = rng(o.seed || 7), dir = o.dir || -1, n = o.n || 14, sp = o.spacing || 6, x0 = o.x0, y0 = o.y0, reach = o.reach || w * 0.45, bend = o.bend || 1;
    let s = '', f = '', e = '';
    const lane = (k, faint) => {
      const y = y0 + k * sp, sg = Math.sign(k) || (r() < 0.5 ? -1 : 1);
      let x = x0, yy = y, d = `M${f1(x)} ${f1(y)}`;
      x += dir * (16 + Math.abs(k) * 5 + r() * 30); d += `H${f1(x)}`;
      const b1 = (Math.abs(k) * (7 + r() * 7) + 4) * bend; x += dir * b1; yy += sg * b1; d += `L${f1(x)} ${f1(yy)}`;
      x += dir * (30 + r() * reach * 0.5); d += `H${f1(x)}`;
      if (r() < 0.55) { const b2 = (8 + r() * 22) * bend; x += dir * b2; yy += sg * b2; d += `L${f1(x)} ${f1(yy)}`; x += dir * (14 + r() * 60); d += `H${f1(x)}`; }
      if (faint) f += d; else s += d;
      e += end(x, yy, r, !faint);
    };
    for (let i = 0; i < n; i++) lane(i - (n - 1) / 2, r() < 0.4);
    for (let i = 0; i < Math.round(n * 0.7); i++) lane(i - (n * 0.7 - 1) / 2 + 0.5, true);
    return P('c-faint', f) + P('c-strong', s) + e;
  }

  // a burst: bundles of 2·lanes+1 traces leave a hub at each angle, jog 45° outward, then run on (3, 21, 31)
  function burst(cx, cy, angs, o) {
    const r = rng(o.seed || 5), lanes = o.lanes ?? 2; let s = '', f = '', m = '', e = '';
    for (const a of angs) for (let k = -lanes; k <= lanes; k++) {
      const st = walk(cx, cy, a, [[o.r0 + Math.abs(k) * 4, 0]]), side = (a + 90) * Math.PI / 180;
      const t = walk(st.x + Math.cos(side) * k * 6, st.y + Math.sin(side) * k * 6, a, [[o.l1 + r() * o.v1, 0], [14 + Math.abs(k) * (o.jog || 6), k < 0 ? -45 : 45], [o.l2 + r() * o.v2, k < 0 ? 45 : -45]]);
      if (o.strong(k)) { s += t.d; if (o.ends) e += end(t.x, t.y, r, true); } else if (o.mid && o.mid(k)) m += t.d; else f += t.d;
    }
    return { s, f, m, e };
  }

  const bg = {
    // 1 fan from the right, behind the heading (as on the screens now)
    1: (w, h) => ({ svg: fan(w, h, { x0: w, y0: 62, n: 14, spacing: 5, bend: 0.55, reach: w * 0.4, seed: 11 }), fade: 'left' }),
    // 2 two fans facing each other across the top
    2: (w, h) => ({ svg: fan(w, h, { x0: w, y0: 70, n: 16, spacing: 5, bend: 0.6, reach: w * 0.5, seed: 3 }) + fan(w, h, { x0: 0, dir: 1, y0: h - 70, n: 16, spacing: 5, bend: 0.6, reach: w * 0.5, seed: 9 }), fade: 'middle' }),
    // 13 rail: one main line under the heading with branches dropping off it
    13: (w, h) => {
      const r = rng(13), y = Math.min(h * 0.24, 175); let s = `M0 ${y}H${w * 0.62}L${w * 0.62 + 12} ${y - 12}H${w}`, f = '', e = '';
      for (let x = 60; x < w - 40; x += 70 + r() * 120) { const yy = x > w * 0.62 ? y - 12 : y, t = walk(x, yy, 90, [[14 + r() * 30, 0], [12, r() < 0.5 ? 45 : -45], [20 + r() * 60, r() < 0.5 ? -45 : 45]]); f += t.d; e += end(t.x, t.y, r, false); }
      let tk = ''; for (let x = 0; x < w * 0.6; x += 8) tk += `M${x} ${y}v${x % 64 ? -3 : -7}`;
      return { svg: P('c-strong', s) + P('c-faint', f + tk) + e + `<path class="c-diaf" d="${dia(w * 0.62 + 6, y - 6, 3)}"/>`, fade: 'none' };
    },
    // 21 a quarter burst out of the top-right corner
    21: (w, h) => { const r = rng(21); let s = '', f = '', e = ''; [[135, 5], [180, 5], [90, 4], [157.5 - 22.5, 0]].forEach(([a, n]) => { for (let k = 0; k < n; k++) { const off = (k - (n - 1) / 2) * 6, ox = Math.cos((a + 90) * Math.PI / 180) * off, oy = Math.sin((a + 90) * Math.PI / 180) * off; const t = walk(w + ox, oy, a, [[60 + Math.abs(off) * 3 + r() * 30, 0], [14 + Math.abs(off), off < 0 ? -45 : 45], [40 + r() * 160, off < 0 ? 45 : -45]]); if (k % 2) f += t.d; else s += t.d; e += end(t.x, t.y, r, !(k % 2)); } }); return { svg: P('c-faint', f) + P('c-strong', s) + e + P('c-mid', arc(w, 0, 46, 90, 180)) + P('c-dash', arc(w, 0, 58, 95, 175)), fade: 'left' }; },
    // 22 two hubs joined by a bundle, each with its own stubs
    22: (w, h) => { const r = rng(22), a = [w * 0.58, Math.min(130, h * 0.25)], b = [w * 0.86, Math.min(300, h * 0.55)]; let s = '', f = '', e = ''; const hub = ([x, y]) => `<circle class="c-strong" cx="${f1(x)}" cy="${f1(y)}" r="18"/><circle class="c-faint" cx="${f1(x)}" cy="${f1(y)}" r="24"/><circle class="c-ring" cx="${f1(x)}" cy="${f1(y)}" r="5"/>`; for (let k = 0; k < 6; k++) { const y0 = a[1] - 12 + k * 5, x0 = a[0] + 20, dy = b[1] - 12 + k * 5 - y0, xm = x0 + (b[0] - 20 - x0 - dy) / 2; const d = `M${f1(x0)} ${f1(y0)}H${f1(xm)}L${f1(xm + dy)} ${f1(y0 + dy)}H${f1(b[0] - 20)}`; if (k % 2) f += d; else s += d; } [[a, [180, 225, 270, 135]], [b, [0, 90, 45, 315]]].forEach(([[x, y], angs]) => angs.forEach(ang => { const t = walk(x + Math.cos(ang * Math.PI / 180) * 24, y + Math.sin(ang * Math.PI / 180) * 24, ang, [[20 + r() * 40, 0], [12, 45], [20 + r() * 60, -45]]); f += t.d; e += end(t.x, t.y, r, false); })); return { svg: P('c-faint', f) + P('c-strong', s) + e + hub(a) + hub(b), fade: 'left' }; },
    // 35 the two hubs (22), each one a small burst (3)
    35: (w, h) => { const a = [w * 0.58, Math.min(130, h * 0.25)], c = [w * 0.86, Math.min(300, h * 0.55)]; let out = bg[22](w, h).svg; [[a, [135, 180, 225, 270]], [c, [0, 45, 90, 315]]].forEach(([[x, y], angs], i) => { const b = burst(x, y, angs, { seed: 35 + i, lanes: 1, r0: 30, l1: 14, v1: 30, l2: 30, v2: 90, strong: k => k === 0, ends: true }); out += P('c-faint', b.f) + P('c-strong', b.s) + b.e; }); return { svg: out, fade: 'left' }; },
    // 36 the corner burst (21) inside a ring of blocks like the gauges
    36: (w, h) => { let bl = ''; for (let a = 92, i = 0; a < 178; a += 6, i++) bl += `<path class="${i % 5 === 2 ? 'c-sq' : 'c-sq2'}" d="${band(w, 0, 70, 78, a, a + 4)}"/>`; return { svg: bg[21](w, h).svg + bl + P('c-faint', arc(w, 0, 86, 92, 178)), fade: 'left' }; },
    // 38 the fan from the right (1) coming out of a hub (3) cut by the right edge
    38: (w, h) => { const b = burst(w, 62, [135, 225], { seed: 38, lanes: 1, r0: 50, l1: 30, v1: 40, l2: 60, v2: 160, strong: k => k === 0, ends: true }); return { svg: bg[1](w, h).svg + P('c-faint', b.f) + P('c-strong', b.s) + b.e + P('c-strong', arc(w, 62, 36, 90, 270)) + P('c-faint', arc(w, 62, 44, 90, 270)), fade: 'left' }; },
    // 41 the corner burst in its ring of blocks (36) over the rail (39)
    41: (w, h) => ({ svg: bg[36](w, h).svg + bg[13](w, h).svg, fade: 'left' }),
    // 49 the block-ring corner (36) in the top right and again, turned round, in the bottom left
    49: (w, h) => ({ svg: bg[36](w, h).svg + `<g transform="rotate(180 ${f1(w / 2)} ${f1(h / 2)})">${bg[36](w, h).svg}</g>`, fade: 'middle' }),
  };

  // ---------- window frames ----------
  const poly = (w, h, tl, tr, br, bl) => `M${f1(tl + 0.5)} 0.5H${f1(w - tr - 0.5)}L${f1(w - 0.5)} ${f1(tr + 0.5)}V${f1(h - br - 0.5)}L${f1(w - br - 0.5)} ${f1(h - 0.5)}H${f1(bl + 0.5)}L0.5 ${f1(h - bl - 0.5)}V${f1(tl + 0.5)}Z`;
  const fill = d => `<path class="f-fill" d="${d}"/>`;
  const dotAt = (x, y, small) => `<circle class="f-dot" cx="${f1(x)}" cy="${f1(y)}" r="${small ? 1.8 : 2.6}"/>`;
  // map a point along a side (u from the side's start corner, v outward from the edge) to the frame's x, y
  const side = (w, h, sd, u, v) => sd === 'top' ? [u, -v] : sd === 'right' ? [w + v, u] : sd === 'bottom' ? [w - u, h + v] : [-v, h - u];
  const sideLen = (w, h, sd) => (sd === 'top' || sd === 'bottom') ? w : h;
  const pathOn = (w, h, sd, pts) => pts.map(([u, v], i) => { const [x, y] = side(w, h, sd, u, v); return `${i ? 'L' : 'M'}${f1(x)} ${f1(y)}`; }).join('');
  // a trace that hugs a side, then jogs 45° away and ends in a ring (21's top, 32)
  const away = (w, h, sd, k, n, stepF = 0.05, start = 18) => { const L = sideLen(w, h, sd), v = 5 + k * 4, j = 8 + k * 5, u1 = L * 0.45 + k * L * stepF, u2 = u1 + j + L * 0.1 + k * L * 0.05; const d = pathOn(w, h, sd, [[start + k * 6, v], [u1, v], [u1 + j, v + j], [u2, v + j]]); const [x, y] = side(w, h, sd, u2 + 3, v + j); return { d, e: dotAt(x, y, k === 1) }; };
  // a trace that hugs a side, then turns back into the frame edge with a via (21's right side)
  const back = (w, h, sd, k) => { const L = sideLen(w, h, sd), v = 5 + k * 4, u1 = L * 0.6 - k * 6; const d = pathOn(w, h, sd, [[18 + k * 4, v], [u1, v], [u1 + v - 0.5, 0.5]]); const [x, y] = side(w, h, sd, u1 + v - 0.5, 0.5); return { d, e: `<circle class="f-dot" cx="${f1(x)}" cy="${f1(y)}" r="1.8"/>` }; };
  const frame = {
    // 9 corner plates: solid cut corners on a thin line
    9: (w, h) => { const p = poly(w, h, 0, 16, 0, 16); return fill(p) + `<path class="f-line s" d="${p}"/><path class="f-plate" d="M${w - 30} 0.5H${w - 16}L${w - 0.5} 16V30ZM30 ${h - 0.5}H16L0.5 ${h - 16}V${h - 30}Z"/>`; },
    // 33 plates (9) with a double trace leaving each plate: down the right side and up the left, to rings (32)
    33: (w, h) => { let t = '', e = ''; [0, 1].forEach(k => { const o = 6 + k * 6, yr = f1(h * 0.5 + k * 8), yl = f1(h * 0.5 - k * 8);
        t += `M${w - 0.5} ${32 + k * 6}H${w + o}V${yr}L${w + o + 8} ${f1(+yr + 8)}V${f1(+yr + 22)}`; e += dotAt(w + o + 8, +yr + 25, k);
        t += `M0.5 ${h - 32 - k * 6}H${-o}V${yl}L${-o - 8} ${f1(yl - 8)}V${f1(yl - 22)}`; e += dotAt(-o - 8, yl - 25, k); });
      return frame[9](w, h) + `<path class="f-line" d="${t}"/>${e}`; },
    // 35 plates (9) with a second line set inside that follows the cut corners (5), diamonds on the long edges
    35: (w, h) => { const q = `M5.5 5.5H${w - 18.5}L${w - 5.5} 18.5V${h - 5.5}H18.5L5.5 ${h - 18.5}Z`; return frame[9](w, h) + `<path class="f-line" d="${q}"/><path class="f-dia" d="${dia(w * 0.5, 0.5, 3)}${dia(w * 0.5, h - 0.5, 3)}"/>`; },
    // 48 frame 35 (plates, a line set inside, diamonds) caged by 42's three traces
    48: (w, h) => { let t = '', e = ''; ['top', 'right', 'bottom', 'left'].forEach(sd => { for (let k = 0; k < 3; k++) { const r = away(w, h, sd, k, 3, 0.18, 26); t += r.d; e += r.e; } }); return frame[35](w, h) + `<path class="f-line" d="${t}"/>${e}`; },
    // 49 frame 33 (plates with double traces down the sides) with 42's three traces on the top and bottom
    49: (w, h) => { let t = '', e = ''; ['top', 'bottom'].forEach(sd => { for (let k = 0; k < 3; k++) { const r = away(w, h, sd, k, 3, 0.18, 34); t += r.d; e += r.e; } }); return frame[33](w, h) + `<path class="f-line" d="${t}"/>${e}`; },
    // 50 frame 42 where the middle trace on each side turns back into the frame with a via instead of leaving
    50: (w, h) => { const p = poly(w, h, 10, 10, 10, 10); let t = '', e = ''; ['top', 'right', 'bottom', 'left'].forEach(sd => { for (let k = 0; k < 3; k++) { const r = k === 1 ? back(w, h, sd, k) : away(w, h, sd, k, 3, 0.18); t += r.d; e += r.e; } }); return fill(p) + `<path class="f-line s" d="${p}"/><path class="f-line" d="${t}"/>${e}`; },
  };

  // ---------- load graphs: P = points as fractions [x 0..1, y 0..1 from the top]; o = { max, warn, id } ----------
  const nice = m => { const raw = m / 4, p = 10 ** Math.floor(Math.log10(raw)), k = raw / p; return (k < 1.5 ? 1 : k < 3 ? 2 : k < 7 ? 5 : 10) * p; };
  const fmt = v => (v >= 10 ? Math.round(v) : +v.toFixed(1)) + '';
  const resample = (P, n) => { const out = []; for (let i = 0; i < n; i++) { const x = i / (n - 1); let j = 1; while (j < P.length - 1 && P[j][0] < x) j++; const [x0, y0] = P[j - 1], [x1, y1] = P[j]; out.push([x, y0 + (y1 - y0) * ((x - x0) / ((x1 - x0) || 1))]); } return out; };
  const linePath = (Q, w, h) => Q.map(([x, y], i) => `${i ? 'L' : 'M'}${f1(x * w)} ${f1(y * h)}`).join('');
  const grid = (w, h, o, cls = 'cx-grid') => { let g = '', t = ''; const st = nice(o.max); for (let v = st; v < o.max * 0.98; v += st) { const y = f1(h * (1 - v / o.max)); g += `M0 ${y}H${w}`; t += `<text class="cx-lab" x="${w - 2}" y="${y - 3}" text-anchor="end">${fmt(v)}</text>`; } return `<path class="${cls}" d="${g}"/>` + t; };
  const warnY = (h, o) => o.warn ? h * (1 - o.warn / o.max) : null;
  const warnLine = (w, h, o) => { const y = warnY(h, o); return y == null ? '' : `<path class="cx-warnline" d="M0 ${f1(y)}H${w}"/><text class="cx-warnlab" x="4" y="${f1(y - 4)}">busy above ${fmt(o.warn)}</text>`; };
  const clipAbove = (w, h, o) => { const y = warnY(h, o); return y == null ? '' : `<clipPath id="${o.id}-w"><rect x="0" y="-20" width="${w}" height="${f1(y + 20)}"/></clipPath>`; };
  const chart = {
    // 2 stems: one hairline per reading, capped, joined by a faint line
    2: (w, h, P, o) => { const Q = resample(P, Math.max(24, Math.floor(w / 9))); let st = '', cp = ''; Q.forEach(([x, y]) => { st += `M${f1(x * w)} ${h}V${f1(y * h)}`; cp += `M${f1(x * w - 3)} ${f1(y * h)}h6`; }); return `<defs>${clipAbove(w, h, o)}</defs>` + grid(w, h, o) + `<path class="cx-stem" d="${st}"/>` + (o.warn ? `<path class="cx-stem w" clip-path="url(#${o.id}-w)" d="${st}"/>` : '') + `<path class="cx-faintline" d="${linePath(Q, w, h)}"/><path class="cx-cap" d="${cp}"/>` + warnLine(w, h, o); },
    // 10 hairlines (2) with the average as a dashed line and the lowest and highest marked
    10: (w, h, P, o) => { const base = chart[2](w, h, P, o), Q = resample(P, Math.max(24, Math.floor(w / 9))), avgY = Q.reduce((t, q) => t + q[1], 0) / Q.length, lo = Q.reduce((m, q) => q[1] > m[1] ? q : m), Y = f1(avgY * h); const lx = f1(lo[0] * w), ly = f1(lo[1] * h); return base + `<path class="cx-avg" d="M0 ${Y}H${w}"/><text class="cx-lab" x="${w - 44}" y="${Y - 4}" text-anchor="end">average ${fmt(o.max * (1 - avgY))}</text><path class="cx-mark" d="M${lx} ${f1(+ly + 4)}l-4 6h8z"/><text class="cx-lab" x="${Math.max(+lx, 4)}" y="${f1(+ly + 20)}" text-anchor="${+lx < 40 ? 'start' : 'middle'}">lowest ${fmt(o.max * (1 - lo[1]))}</text>`; },
  };
  window.FU = { bg, frame, chart };
})();

// ---------------- the gauge ----------------
(() => {
  const f1 = n => Math.round(n * 10) / 10;
  const pt = (cx, cy, r, a) => [f1(cx + r * Math.cos(a * Math.PI / 180)), f1(cy + r * Math.sin(a * Math.PI / 180))];
  const arc = (cx, cy, r, a0, a1) => { const [x0, y0] = pt(cx, cy, r, a0), [x1, y1] = pt(cx, cy, r, a1); return `M${x0} ${y0}A${r} ${r} 0 ${a1 - a0 > 180 ? 1 : 0} 1 ${x1} ${y1}`; };
  const band = (cx, cy, r0, r1, a0, a1) => { const [x0, y0] = pt(cx, cy, r1, a0), [x1, y1] = pt(cx, cy, r1, a1), [x2, y2] = pt(cx, cy, r0, a1), [x3, y3] = pt(cx, cy, r0, a0); const big = a1 - a0 > 180 ? 1 : 0; return `M${x0} ${y0}A${r1} ${r1} 0 ${big} 1 ${x1} ${y1}L${x2} ${y2}A${r0} ${r0} 0 ${big} 0 ${x3} ${y3}Z`; };
  const ticks = (cx, cy, r0, r1, a0, a1, n, from = 0, to = n) => { let d = ''; for (let i = from; i <= to; i++) { const a = a0 + (a1 - a0) * i / n, [x0, y0] = pt(cx, cy, r0, a), [x1, y1] = pt(cx, cy, r1, a); d += `M${x0} ${y0}L${x1} ${y1}`; } return d; };

  // 270° sweep from 135° to 405° (0 at bottom left, 100 at bottom right).
  const A0 = 135, A1 = 405, cx = 120, cy = 104;
  const gauge = v => {
    const av = A0 + (A1 - A0) * Math.min(v, 100) / 100;
    let g = '';
    // gauge 5's square value blocks between r0 and r1, lit to the value
    const vblocks = (r0, r1, a0 = A0, a1 = A1, n = 28, gap = 3.2) => { const step = (a1 - a0) / n, lit = Math.round(n * Math.min(v, 100) / 100); let s = ''; for (let i = 0; i < n; i++) { const b0 = a0 + i * step + gap / 2, b1 = a0 + (i + 1) * step - gap / 2, d = band(cx, cy, r0, r1, b0, b1); s += i < lit ? `<g class="v"><path class="fl" d="${d}"/></g>` : `<path class="ln3" d="${d}"/>`; } return s; };
    const dotArcs = r => { let d = ''; for (let a = 206; a <= 334; a += 6) { const [x, y] = pt(cx, cy, r, a); d += `M${x} ${y}h0.01`; } for (let a = 52; a <= 128; a += 6) { const [x, y] = pt(cx, cy, r, a); d += `M${x} ${y}h0.01`; } return `<path class="dt" d="${d}"/>`; };
    const sideTraces = (r = 102) => { const tr = (a, sx) => { const [x0, y0] = pt(cx, cy, r, a), x1 = x0 + sx * 9, y1 = y0 - 9, x2 = sx < 0 ? 4 : 236; return `<path class="ln2" d="M${x0} ${y0}L${x1} ${y1}H${x2}"/><circle class="fl" cx="${x2}" cy="${y1}" r="2.4"/>`; }; return tr(198, -1) + tr(342, 1); };
    const lit = Math.round(60 * Math.min(v, 100) / 100), [hx, hy] = pt(cx, cy, 91, av), [lx, ly] = pt(cx, cy, 95, av);
    g += dotArcs(110) + vblocks(97, 104) + sideTraces(104);
    g += `<path class="ln3" d="${ticks(cx, cy, 83, 90, A0, A1, 60)}"/><g class="v"><path class="ln" d="${ticks(cx, cy, 82, 91, A0, A1, 60, 0, lit)}"/><line class="hil" x1="${hx}" y1="${hy}" x2="${lx}" y2="${ly}"/></g>`;
    for (let k = 0; k <= 100; k += 20) { const [x, y] = pt(cx, cy, 73, A0 + (A1 - A0) * k / 100); g += `<text class="gend" x="${x}" y="${y + 3}">${k}</text>`; }
    g += `<path class="ln3" d="${arc(cx, cy, 63, A0, A1)}"/><g class="v"><path class="hil" d="${arc(cx, cy, 63, A0, av)}"/></g>`;
    const [nx, ny] = pt(cx, cy, 60, av), [tx, ty] = pt(cx, cy, 14, av + 180);
    g += `<g class="v"><line class="hil" x1="${tx}" y1="${ty}" x2="${nx}" y2="${ny}"/></g><circle class="ln" cx="${cx}" cy="${cy}" r="7"/><circle class="ln3" cx="${cx}" cy="${cy}" r="12"/><circle class="hi" cx="${cx}" cy="${cy}" r="2.2"/>`;
    return g + `<text class="gnum" x="${cx}" y="${cy + 44}"></text>`;
  };
  window.FU.gauge = gauge;
})();
