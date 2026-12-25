// Futurism (theme): the line work a stylesheet can't draw, drawn to each thing's real size.
// The owner rated every piece on the Futurism rating page (2026-12-20); this draws the chosen ones:
//   - a circuit picture behind each page (a different one per page; the sign-in page the busiest),
//   - window frames 48, 49 and 50 round panels,
//   - gauge 24 (16 with the needle) over each ring (the ring stays, hidden, for screen readers),
//   - load graph 24 over a graph with one line.
// It runs only while the Futurism theme is on (its stylesheet sets --fu-on) and never with high
// contrast or forced colours. Everything it adds is aria-hidden; nothing here moves.
// The shapes come from futurism-lib (window.FU: bg, frame, chart, gauge), loaded before this file.
(() => {
  const root = document.documentElement, NS = 'http://www.w3.org/2000/svg';
  const themeOn = () => getComputedStyle(root).getPropertyValue('--fu-on').trim() === '1';
  const plain = () => root.classList.contains('a11y-contrast') || matchMedia('(prefers-contrast: more), (forced-colors: active)').matches;
  if (!window.FU || !themeOn()) return;
  const FU = window.FU;
  const f1 = n => Math.round(n * 10) / 10;
  const svgEl = (cls) => { const s = document.createElementNS(NS, 'svg'); s.setAttribute('class', cls); s.setAttribute('aria-hidden', 'true'); s.setAttribute('focusable', 'false'); return s; };
  const size = (s, w, h) => { s.setAttribute('viewBox', `0 0 ${w} ${h}`); s.setAttribute('width', w); s.setAttribute('height', h); };

  // ---------------- the picture behind the page ----------------
  // Mix and match: each section keeps its own picture, the rest are spread over the favourites.
  const FAVOURITES = [36, 41, 38, 35, 1, 2];
  const PAGES = [[/^\/(dashboard)?$/, 41], [/^\/machines/, 36], [/^\/admin\/monitor/, 38], [/^\/admin\/network-map/, 35], [/^\/containers/, 1], [/^\/admin\/?$/, 2]];
  const signIn = () => !!document.querySelector('form[action="/login"]');
  const pick = () => {
    const path = location.pathname;
    // A host's page has see-through buttons at its top right: picture 1 keeps its lines above them.
    if (document.querySelector('.host-head-tools')) return 1;
    for (const [re, n] of PAGES) if (re.test(path)) return n;
    let h = 0; for (const c of path) h = (h * 31 + c.charCodeAt(0)) >>> 0;
    return FAVOURITES[h % FAVOURITES.length];
  };
  function drawBackground() {
    const layer = document.querySelector('.scene .scene-8'); if (!layer) return;
    const w = innerWidth, h = innerHeight;
    let svg = layer.querySelector('svg'); if (!svg) { svg = svgEl('art fu-art'); layer.append(svg); }
    // Live parts of a page change often: the picture is only drawn again for a new size or page.
    const key = `${w}x${h}|${location.pathname}|${signIn()}`; if (svg.dataset.key === key) return;
    svg.dataset.key = key; size(svg, w, h); svg.setAttribute('preserveAspectRatio', 'none');
    if (signIn()) {
      // The sign-in page: more lines. Both block-ring corners, the two facing fans, the rail.
      const a = FU.bg[49](w, h), b = FU.bg[2](w, h), c = FU.bg[41](w, h);
      svg.dataset.fade = 'none';
      svg.innerHTML = `<g opacity="0.9">${a.svg}</g><g opacity="0.75">${b.svg}</g>${c.svg}`;
    } else {
      const bg = FU.bg[pick()](w, h);
      svg.dataset.fade = bg.fade || 'none';
      svg.innerHTML = bg.svg;
    }
  }

  // ---------------- frames ----------------
  const FRAMES = [
    ['.board .tile, .machine-card, .home-tile', 50],
    ['.host-dials .ring, .chart-card, .monitor-pane, .card, .servers-main > .table-wrap', 49],
    ['.monitor-rows, .admin-group, .settings-find, .empty-state, details.add-tile, body.public main:has(form[action="/login"])', 48],
  ];
  const SKIP = '.bell-panel, .account-menu, .board[data-editing] .tile, dialog, .tile.kind-app.w1.h1';
  function drawFrame(el, n) {
    if (el.closest(SKIP)) return;
    const w = el.offsetWidth, h = el.offsetHeight; if (w < 40 || h < 30) return;
    let svg = el.querySelector(':scope > svg.fu-fr');
    if (!svg) { svg = svgEl('fu-fr art'); el.prepend(svg); el.classList.add('fu-framed'); }
    if (svg.dataset.size === `${w}x${h}`) return;
    svg.dataset.size = `${w}x${h}`; size(svg, w, h);
    svg.innerHTML = FU.frame[n](w, h);
  }

  // ---------------- gauge 24: the approved gauge (16 with the line needle), drawn by the mockup's own code ----------------
  const esc = s => String(s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  function gauge24(v, shown, unit) {
    const inner = FU.gauge(Math.max(0, Math.min(v, 100)));
    // the number as the page shows it (the ring's own text), not the percentage the needle uses
    return inner.replace(/(<text class="gnum"[^>]*>)[\s\S]*?<\/text>/, (all, open) => `${open}${esc(shown)}<tspan class="gunit" dx="3" dy="-10">${esc(unit)}</tspan></text>`);
  }
  function drawGauge(fig) {
    const ring = fig.querySelector(':scope > svg:not(.fu-gauge, .fu-fr)'); if (!ring) return;
    const v = parseFloat(fig.dataset.value); if (!isFinite(v)) return;
    const txt = (fig.querySelector('.ring-number')?.textContent || `${v} %`).trim(), m = txt.match(/^(-?[\d.,]+)\s*(.*)$/);
    const shown = m ? m[1] : String(Math.round(v)), unit = m ? m[2] : '%';
    const cls = ring.getAttribute('class') || '', lv = /warn/.test(cls) ? ' w' : /crit|bad|alert/.test(cls) ? ' b' : '';
    const key = `${v}|${txt}|${lv}`;
    let svg = fig.querySelector(':scope > svg.fu-gauge');
    if (svg && svg.dataset.key === key) return;
    if (!svg) { svg = svgEl('fu-gauge'); svg.setAttribute('viewBox', '0 0 240 200'); ring.before(svg); fig.classList.add('fu-gauged'); }
    svg.setAttribute('class', 'fu-gauge' + lv); svg.dataset.key = key;
    svg.innerHTML = gauge24(v, shown, unit);
  }

  // ---------------- load graph 24 ----------------
  const num = s => { const m = String(s || '').replace(/,/g, '').match(/-?\d+(\.\d+)?/); return m ? parseFloat(m[0]) : NaN; };
  function callout(w, h, px, py, key, val) {
    const rise = 22, run = Math.max(Math.min(170, w * 0.35), (key.length + val.length + 1) * 8 + 24), flip = px + rise + run > w - 30, sx = flip ? -1 : 1;
    const x1 = px + sx * rise, y1 = Math.max(py - rise, 14), x2 = x1 + sx * run, anchor = flip ? 'start' : 'end';
    return `<path class="co-line" d="M${f1(px)} ${f1(py)}L${f1(x1)} ${f1(y1)}H${f1(x2)}"/><circle class="co-dot" cx="${f1(px)}" cy="${f1(py)}" r="3"/><path class="co-bar" d="M${f1(x2 - sx * 20)} ${f1(y1)}H${f1(x2)}"/>` +
      `<text class="co-text" x="${f1(x2)}" y="${f1(y1 - 7)}" text-anchor="${anchor}"><tspan class="co-key">${esc(key)}</tspan> ${esc(val)}</text>`;
  }
  let cid = 0;
  function drawGraph(plot) {
    const src = plot.querySelector('svg.chart-svg'); if (!src) return;
    const lines = src.querySelectorAll('.chart-line');
    if (lines.length !== 1) return; // several lines keep their own drawing, in greys
    const vb = (src.getAttribute('viewBox') || '').split(/[\s,]+/).map(Number); if (vb.length !== 4 || !vb[2] || !vb[3]) return;
    const line = lines[0].getAttribute('d') || lines[0].getAttribute('points') || '', nums = (line.match(/-?\d+(\.\d+)?/g) || []).map(Number), P = [];
    for (let k = 0; k + 1 < nums.length; k += 2) P.push([(nums[k] - vb[0]) / vb[2], Math.min(1, Math.max(0, (nums[k + 1] - vb[1]) / vb[3]))]);
    if (P.length < 3) return;
    P.sort((a, b) => a[0] - b[0]);
    const r = src.getBoundingClientRect(), pr = plot.getBoundingClientRect(), w = Math.round(r.width), h = Math.round(r.height); if (w < 60 || h < 30) return;
    const topText = (plot.querySelector('.chart-y-top')?.textContent || '').trim(), top = num(topText), max = isFinite(top) && top > 0 ? top : 1;
    const key = `${w}x${h}|${line}|${max}`;
    let svg = plot.querySelector(':scope > svg.fu-chx');
    if (svg && svg.dataset.key === key) return;
    if (!svg) { svg = svgEl('fu-chx'); svg.dataset.id = 'fucx' + (++cid); plot.append(svg); plot.classList.add('fu-graphed'); }
    svg.dataset.key = key;
    Object.assign(svg.style, { left: `${f1(r.left - pr.left)}px`, top: `${f1(r.top - pr.top)}px`, width: `${w}px`, height: `${h}px` });
    size(svg, w, h);
    let grid = ''; for (let k = 1; k < 4; k++) grid += `M${f1(k * w / 4)} 0V${h}`;
    const o = { max, warn: 0, id: svg.dataset.id };
    const pk = P.reduce((m, q) => q[1] < m[1] ? q : m), unit = topText.replace(/^[\d.,\s]+/, ''); // the graph's own unit, as its top number says it
    const val = max * (1 - pk[1]), shown = (val >= 100 ? Math.round(val) : Math.round(val * 10) / 10) + (unit ? ' ' + unit : '');
    svg.innerHTML = `<path class="cx-grid" d="${grid}"/>` + FU.chart[10](w, h, P, o) + callout(w, h, pk[0] * w, pk[1] * h, 'Peak', shown);
  }

  // ---------------- run ----------------
  function drawAll() {
    if (!themeOn() || plain()) return;
    drawBackground();
    FRAMES.forEach(([sel, n]) => document.querySelectorAll(sel).forEach(el => drawFrame(el, n)));
    document.querySelectorAll('figure.ring[data-value]').forEach(drawGauge);
    document.querySelectorAll('.chart-plot').forEach(drawGraph);
  }
  let raf = 0; const soon = () => { cancelAnimationFrame(raf); raf = requestAnimationFrame(drawAll); };
  drawAll();
  addEventListener('resize', soon);
  // Live parts of a page are replaced as readings come in: draw what is new.
  new MutationObserver(list => { if (list.some(m => [...m.addedNodes].some(n => n.nodeType === 1 && !n.closest?.('.fu-fr, .fu-gauge, .fu-chx, .scene')))) soon(); })
    .observe(document.querySelector('main') || document.body, { childList: true, subtree: true });
  new ResizeObserver(soon).observe(document.querySelector('main') || document.body);
})();
