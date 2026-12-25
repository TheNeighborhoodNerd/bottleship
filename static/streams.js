// The Map's globe (#517): a globe or a flat world with an arched line from
// home to each viewer, and circles or heat where visits, sign-ins and attacks
// came from. The server writes the list beside it, with every word and place;
// this only draws what the list says, and asks for it again every few
// seconds. Without this script the list still works.
(function () {
  "use strict";
  var stage = document.querySelector("[data-streams]");
  if (!stage || !window.d3 || !window.topojson) return;
  var base = stage.querySelector("[data-base]"), top_ = stage.querySelector("[data-arcs]");
  var card = stage.querySelector("[data-card]"), side = document.querySelector("[data-list]");
  var bg = base.getContext("2d"), fg = top_.getContext("2d");
  var root = document.documentElement;
  var reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
  function still() { return reduced.matches || root.classList.contains("a11y-calm"); }

  function kept(name, fallback) {
    try { return window.localStorage.getItem(name) || fallback; } catch (e) { return fallback; }
  }
  function keep(name, value) {
    try { window.localStorage.setItem(name, value); } catch (e) { /* not kept */ }
  }

  // ---- colours -------------------------------------------------------------
  // Whatever the theme writes a colour as, read back as red, green, blue.
  var dab = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  var probe = document.createElement("span");
  probe.hidden = true;
  stage.appendChild(probe);
  function token(name) {
    probe.style.color = "var(" + name + ")";
    dab.clearRect(0, 0, 1, 1);
    dab.fillStyle = getComputedStyle(probe).color;
    dab.fillRect(0, 0, 1, 1);
    var d = dab.getImageData(0, 0, 1, 1).data;
    return [d[0], d[1], d[2]];
  }
  function hex(text) {
    var n = parseInt(text.slice(1), 16);
    return [n >> 16, (n >> 8) & 255, n & 255];
  }
  function alpha(c, a) { return "rgba(" + c[0] + "," + c[1] + "," + c[2] + "," + a + ")"; }
  var T, hues;
  function colours() {
    T = {
      text: token("--text"), surface: token("--surface"), line: token("--border"),
      link: token("--link"), done: token("--done"), warm: token("--important"), red: token("--problem")
    };
    // One colour per viewer, the way the menu gives each item its own.
    hues = [T.link, T.warm, hex("#5fd39a"), T.done, T.red, hex("#4fd1d9"), hex("#e58ae8")];
    plays.forEach(function (p) { p.hue = p.home ? T.text : hues[p.id % hues.length]; });
    var rows = side.querySelectorAll("[data-play], [data-spot]");
    Array.prototype.forEach.call(rows, function (row) {
      var dot = row.querySelector("[data-dot]");
      var c = row.hasAttribute("data-spot") ? (row.hasAttribute("data-bad") ? T.red : T.link) : row.hasAttribute("data-home") ? T.text : hues[Number(row.dataset.play) % hues.length];
      dot.style.background = alpha(c, 1);
    });
  }

  // ---- what there is to draw ------------------------------------------------
  var plays = [], spots = [], most = 1, home = null, homeWords = "";
  var selected = null, hover = null, picking = false;
  var countries, states, borders, rough, shapes = new Map(), dots = null;

  function lonLat(el) {
    if (!el.dataset.lon) return null;
    var p = [Number(el.dataset.lon), Number(el.dataset.lat)];
    return isFinite(p[0]) && isFinite(p[1]) ? p : null;
  }
  // The state or province a point is in, else the country.
  function shapeAt(ll) {
    var key = ll[0] + "," + ll[1];
    if (!shapes.has(key)) {
      var found = states.features.find(function (f) { return d3.geoContains(f, ll); }) ||
        countries.features.find(function (f) { return d3.geoContains(f, ll); }) || null;
      shapes.set(key, found);
    }
    return shapes.get(key);
  }

  var first = true;
  function readList() {
    var now = performance.now(), seen = new Set();
    var box = side.querySelector("[data-home-words]");
    home = box ? lonLat(box) : null;
    homeWords = box ? box.dataset.homeWords : "";
    Array.prototype.forEach.call(side.querySelectorAll("[data-play]"), function (row, i) {
      var id = Number(row.dataset.play);
      seen.add(id);
      var p = plays.find(function (x) { return x.id === id; });
      if (!p) {
        p = { id: id, born: now + (first ? i * 260 : 0) };
        plays.push(p);
      }
      p.ended = 0;
      p.state = row.dataset.state;
      p.home = row.hasAttribute("data-home");
      p.ll = lonLat(row);
      p.shape = p.ll ? shapeAt(p.ll) : null;
      p.row = row;
      row.setAttribute("aria-pressed", String(selected === id));
    });
    plays.forEach(function (p) {
      if (!seen.has(p.id) && !p.ended) p.ended = now;
    });
    spots = Array.prototype.map.call(side.querySelectorAll("[data-spot]"), function (row) {
      var ll = lonLat(row);
      return { ll: ll, shape: ll ? shapeAt(ll) : null, n: Number(row.dataset.times), bad: row.hasAttribute("data-bad"), row: row };
    }).filter(function (s) { return s.ll; });
    most = spots.reduce(function (m, s) { return Math.max(m, s.n); }, 1);
    first = false;
    colours();
    drawBase();
  }

  // ---- projections -------------------------------------------------------
  var view = kept("map-view", "globe"), look = kept("map-look", "theme"), mark = kept("map-mark", "circles");
  var W = 0, H = 0, proj, path, zoom = 1, pan = [0, 0], spin = null;
  var flight = null, drag = null, pinching = false;
  function centre() { return home || [0, 25]; }
  function facing() { var c = centre(); return [-c[0] - 4, Math.max(-35, Math.min(35, -c[1] * 0.66)), 0]; }

  function size() {
    var box = stage.getBoundingClientRect(), d = window.devicePixelRatio || 1;
    W = box.width; H = box.height;
    [base, top_].forEach(function (c) {
      c.width = Math.round(W * d); c.height = Math.round(H * d);
      c.getContext("2d").setTransform(d, 0, 0, d, 0, 0);
    });
    drawBase();
  }
  function project() {
    if (view === "globe") {
      proj = d3.geoOrthographic().rotate(spin).translate([W / 2 + pan[0], H / 2 - 12 + pan[1]]).scale(Math.min(W, H) * 0.385 * zoom).clipAngle(90);
    } else {
      // Centred on home, so every line takes the short way round.
      proj = d3.geoNaturalEarth1().rotate([-centre()[0], 0]);
      proj.fitExtent([[12, 24], [W - 12, H - 52]], { type: "Sphere" });
      var k = proj.scale() * zoom, c = [W / 2, H / 2 - 14], t = proj.translate();
      proj.scale(k).translate([c[0] + (t[0] - c[0]) * zoom + pan[0], c[1] + (t[1] - c[1]) * zoom + pan[1]]);
    }
  }

  // The looks. "theme" follows the page's colours; the others bring their own.
  function looks() {
    return {
      theme: { water: alpha(T.link, 0.045), land: alpha(T.text, 0.085), coast: null, line: T.line, grid: alpha(T.line, 0.13), halo: T.link },
      ocean: { water: "#0e3f73", deep: "#06203d", land: "#3c7a4c", coast: hex("#8fd0a0"), coastA: 0.75, line: hex("#d9f2df"), grid: "rgba(190,225,255,0.14)", halo: hex("#5db4ff") },
      wire: { water: "rgba(0,0,0,0)", land: null, coast: T.link, coastA: 0.85, line: T.link, grid: alpha(T.link, 0.3), halo: T.link, through: true },
      dots: { water: alpha(T.link, 0.035), land: null, dots: alpha(T.text, 0.55), coast: null, line: null, grid: "rgba(0,0,0,0)", halo: T.link },
      night: { water: "#03050b", deep: "#000104", land: "#0d1220", coast: hex("#f2b04c"), coastA: 0.75, line: hex("#7d6a45"), grid: "rgba(0,0,0,0)", halo: hex("#f2b04c"), glow: true }
    };
  }

  // Points on land, two degrees apart, for the dotted look.
  function dotPoints() {
    var c = document.createElement("canvas");
    c.width = 720; c.height = 360;
    var g = c.getContext("2d", { willReadFrequently: true });
    var p = d3.geoEquirectangular().scale(720 / (2 * Math.PI)).translate([360, 180]);
    g.beginPath(); d3.geoPath(p, g)(countries); g.fillStyle = "#000"; g.fill();
    var data = g.getImageData(0, 0, 720, 360).data, out = [];
    for (var lat = -56; lat <= 78; lat += 1.8) {
      var step = 1.8 / Math.max(0.2, Math.cos(lat * Math.PI / 180));
      for (var lon = -180; lon < 180; lon += step) {
        var x = Math.min(719, Math.floor((lon + 180) * 2)), y = Math.min(359, Math.floor((90 - lat) * 2));
        if (data[(y * 720 + x) * 4 + 3] > 100) out.push([lon, lat]);
      }
    }
    return out;
  }

  // Every fifth point of the outlines, for drawing while the globe moves.
  function coarse(fc) {
    function ring(r) { return r.length < 24 ? r : r.filter(function (p, i) { return i % 5 === 0 || i === r.length - 1; }); }
    return {
      type: "FeatureCollection",
      features: fc.features.map(function (f) {
        var g = f.geometry;
        var c = g.type === "Polygon" ? g.coordinates.map(ring) : g.coordinates.map(function (p) { return p.map(ring); });
        return { type: "Feature", properties: f.properties, geometry: { type: g.type, coordinates: c } };
      }).filter(function (f) { return f.geometry.type !== "Polygon" || f.geometry.coordinates[0].length > 8; })
    };
  }

  function drawBase() {
    if (!countries || !W) return;
    project();
    // While it moves: rough coastlines and no inner lines, so it stays smooth.
    var moving = !!(flight || pinching || (drag && drag.moved));
    proj.precision(moving ? 2.5 : 0.6);
    path = d3.geoPath(proj, bg);
    var L = looks()[look] || looks().theme, round = view === "globe";
    bg.clearRect(0, 0, W, H);
    var t = proj.translate(), R = proj.scale();
    if (round) {
      var halo = bg.createRadialGradient(t[0], t[1], R * 0.96, t[0], t[1], R * 1.18);
      halo.addColorStop(0, alpha(L.halo, 0.26)); halo.addColorStop(1, alpha(L.halo, 0));
      bg.fillStyle = halo; bg.beginPath(); bg.arc(t[0], t[1], R * 1.18, 0, 7); bg.fill();
    }
    bg.beginPath(); path({ type: "Sphere" });
    if (L.deep) {
      var sea = round ? bg.createRadialGradient(t[0] - R * 0.35, t[1] - R * 0.4, R * 0.1, t[0], t[1], R) : bg.createLinearGradient(0, 0, 0, H);
      sea.addColorStop(0, L.water); sea.addColorStop(1, L.deep); bg.fillStyle = sea;
    } else bg.fillStyle = L.water;
    bg.fill();
    bg.strokeStyle = alpha(T.line, 0.5); bg.lineWidth = 1; bg.stroke();
    if (L.through && round) {
      // See-through: the far side of the world, faintly.
      proj.clipAngle(null);
      bg.beginPath(); path(moving ? rough : countries); bg.strokeStyle = alpha(T.link, 0.14); bg.lineWidth = 0.6; bg.stroke();
      proj.clipAngle(90);
    }
    bg.beginPath(); path(d3.geoGraticule10()); bg.strokeStyle = L.grid; bg.lineWidth = 1; bg.stroke();
    if (L.dots) {
      dots = dots || dotPoints();
      var mid = round ? [-spin[0], -spin[1]] : null, each = Math.max(1, R / 190);
      bg.fillStyle = L.dots; bg.beginPath();
      for (var n = 0; n < dots.length; n++) {
        if (mid && d3.geoDistance(dots[n], mid) > 1.55) continue;
        var q = proj(dots[n]); bg.rect(q[0] - each / 2, q[1] - each / 2, each, each);
      }
      bg.fill();
    } else {
      bg.beginPath(); path(moving ? rough : countries);
      if (L.land) { bg.fillStyle = L.land; bg.fill(); }
      if (L.glow) { bg.strokeStyle = alpha(L.coast, 0.18); bg.lineWidth = 4; bg.stroke(); }
      if (L.coast) { bg.strokeStyle = alpha(L.coast, L.coastA); bg.lineWidth = 0.8; bg.stroke(); }
    }
    // Where something is playing, or has played in the days shown.
    spots.forEach(function (s) {
      if (!s.shape) return;
      bg.beginPath(); path(s.shape); bg.fillStyle = alpha(s.bad ? T.red : T.link, Math.min(0.34, 0.08 + s.n / 160)); bg.fill();
    });
    plays.forEach(function (p) {
      if (!p.shape || p.ended) return;
      bg.beginPath(); path(p.shape); bg.fillStyle = alpha(p.hue, selected === p.id ? 0.42 : 0.2); bg.fill();
      bg.strokeStyle = alpha(p.hue, 0.8); bg.lineWidth = selected === p.id ? 1.6 : 0.8; bg.stroke();
    });
    if (moving || !L.line) return;
    bg.beginPath(); path(states); bg.strokeStyle = alpha(L.line, 0.3); bg.lineWidth = 0.6; bg.stroke();
    bg.beginPath(); path(borders); bg.strokeStyle = alpha(L.line, 0.6); bg.lineWidth = 0.8; bg.stroke();
  }

  // ---- arcs ---------------------------------------------------------------
  // Points along the arch from home (first) to the viewer (last).
  function arch(ll) {
    var out = [], N = 72, i, t;
    if (view === "globe") {
      var between = d3.geoInterpolate(home, ll), turn = d3.geoRotation(proj.rotate());
      var lift = Math.min(0.42, 0.06 + d3.geoDistance(home, ll) * 0.16);
      var c = proj.translate(), R = proj.scale();
      for (i = 0; i <= N; i++) {
        t = i / N;
        var p = turn(between(t)), lam = p[0] * Math.PI / 180, phi = p[1] * Math.PI / 180;
        var h = 1 + lift * Math.sin(Math.PI * t);
        var x = Math.cos(phi) * Math.sin(lam) * h, y = Math.sin(phi) * h, z = Math.cos(phi) * Math.cos(lam);
        // Behind the globe and inside its edge: out of sight.
        out.push([c[0] + R * x, c[1] - R * y, z >= 0 || x * x + y * y > 1]);
      }
    } else {
      var a = proj(home), b = proj(ll);
      var rise = Math.min(H * 0.34, 18 + Math.hypot(b[0] - a[0], b[1] - a[1]) * 0.36);
      var m = [(a[0] + b[0]) / 2, Math.max(8, Math.min(a[1], b[1]) - rise)];
      for (i = 0; i <= N; i++) {
        t = i / N;
        var u = 1 - t;
        out.push([u * u * a[0] + 2 * u * t * m[0] + t * t * b[0], u * u * a[1] + 2 * u * t * m[1] + t * t * b[1], true]);
      }
    }
    return out;
  }

  // Strokes the arch between two fractions of its length.
  function stroke(pts, from, to, style, width, dash) {
    var n = pts.length - 1, a = Math.max(0, from) * n, b = Math.min(1, to) * n;
    if (b <= a) return;
    fg.beginPath();
    var down = false;
    function at(i) {
      var j = Math.min(n - 1, Math.floor(i)), f = i - j;
      return [pts[j][0] + (pts[j + 1][0] - pts[j][0]) * f, pts[j][1] + (pts[j + 1][1] - pts[j][1]) * f, pts[j][2] && pts[j + 1][2]];
    }
    function to_(p) {
      if (!p[2]) { down = false; return; }
      if (down) fg.lineTo(p[0], p[1]);
      else { fg.moveTo(p[0], p[1]); down = true; }
    }
    to_(at(a));
    for (var i = Math.floor(a) + 1; i < b; i++) to_(pts[i]);
    to_(at(b));
    fg.strokeStyle = style; fg.lineWidth = width; fg.lineCap = "round"; fg.setLineDash(dash || []); fg.stroke(); fg.setLineDash([]);
  }
  function dot(p, r, colour) { fg.beginPath(); fg.arc(p[0], p[1], r, 0, 7); fg.fillStyle = colour; fg.fill(); }
  function ring(p, r, colour, width, from, to) { fg.beginPath(); fg.arc(p[0], p[1], r, from || 0, to === undefined ? 7 : to); fg.strokeStyle = colour; fg.lineWidth = width; fg.stroke(); }
  function seen(ll) {
    return view !== "globe" || d3.geoDistance(ll, [-spin[0], -spin[1]]) < Math.PI / 2;
  }
  var ease = function (t) { return 1 - Math.pow(1 - Math.min(1, Math.max(0, t)), 3); };
  var GROW = 1300, SHRINK = 900;

  var hits = [];
  function drawArcs(now) {
    fg.clearRect(0, 0, W, H);
    hits = [];
    if (!proj) return;
    var sec = now / 1000, calm = still(), dimmed = selected !== null;
    // Quietest first, so the busiest places stay on top.
    for (var n = spots.length - 1; n >= 0; n--) {
      var s = spots[n], colour = s.bad ? T.red : T.link, share = Math.sqrt(s.n / most);
      var heat = mark === "heat";
      if (home && !heat) stroke(arch(s.ll), 0, 1, alpha(colour, dimmed ? 0.12 : 0.34), 0.8 + Math.min(3.5, Math.sqrt(s.n) * 0.38));
      if (!seen(s.ll)) continue;
      var p = proj(s.ll), r = heat ? 14 + 26 * share : 4 + 9 * share;
      if (heat) {
        // Warmer where more came from.
        var hot = s.bad ? T.red : share > 0.66 ? T.red : share > 0.33 ? T.warm : T.link;
        var glow = fg.createRadialGradient(p[0], p[1], 0, p[0], p[1], r);
        glow.addColorStop(0, alpha(hot, 0.45 + 0.4 * share)); glow.addColorStop(1, alpha(hot, 0));
        fg.fillStyle = glow; fg.beginPath(); fg.arc(p[0], p[1], r, 0, 7); fg.fill();
      } else {
        dot(p, r, alpha(colour, 0.35)); ring(p, r, alpha(colour, 0.95), 1.4);
      }
      hits.push({ p: p, row: s.row, r: Math.max(14, r), spot: s });
    }
    plays.forEach(function (s) {
      if (!s.ll) return;
      var dim = dimmed && selected !== s.id ? 0.28 : 1, width = selected === s.id ? 3.4 : 2.4;
      if (s.ended && (calm || now - s.ended >= SHRINK)) return;
      if (home) {
        var pts = arch(s.ll);
        // Starting: the line draws itself from the viewer back to home.
        // Ending: it lets go of home and draws back into the viewer.
        var grown = calm ? 1 : ease((now - s.born) / GROW);
        var from = s.ended ? ease((now - s.ended) / SHRINK) : 1 - grown;
        stroke(pts, from, 1, alpha(s.hue, 0.13 * dim), width * 4);
        if (s.state === "paused") {
          stroke(pts, from, 1, alpha(s.hue, 0.6 * dim), width - 0.4, [9, 9]);
        } else if (s.state === "buffering") {
          var beat = calm ? 0.75 : 0.35 + 0.55 * Math.abs(Math.sin(sec * 3.2));
          stroke(pts, from, 1, alpha(s.hue, beat * dim), width, [1.5, 7]);
        } else {
          stroke(pts, from, 1, alpha(s.hue, 0.62 * dim), width);
          if (!calm && grown >= 1 && !s.ended) for (var k = 0; k < 3; k++) {
            // Light running out to the viewer.
            var head = (sec * 0.34 + k / 3 + s.id * 0.13) % 1, tail = head - 0.11;
            for (var j = 0; j < 4; j++) {
              var a1 = head + (tail - head) * (j / 4), a2 = head + (tail - head) * ((j + 1) / 4);
              stroke(pts, Math.min(a1, a2), Math.max(a1, a2), alpha(T.text, (0.85 - j * 0.21) * dim), width - j * 0.3);
            }
          }
          // No movement: one arrow head says which way.
          if (calm && pts[42][2]) {
            var p1 = pts[42], p2 = pts[43], an = Math.atan2(p2[1] - p1[1], p2[0] - p1[0]);
            fg.beginPath();
            fg.moveTo(p1[0] + 7 * Math.cos(an), p1[1] + 7 * Math.sin(an));
            fg.lineTo(p1[0] + 6 * Math.cos(an + 2.5), p1[1] + 6 * Math.sin(an + 2.5));
            fg.lineTo(p1[0] + 6 * Math.cos(an - 2.5), p1[1] + 6 * Math.sin(an - 2.5));
            fg.closePath(); fg.fillStyle = alpha(T.text, dim); fg.fill();
          }
        }
      }
      if (s.ended || !seen(s.ll)) return;
      var v = proj(s.ll);
      dot(v, 5, alpha(s.hue, dim)); ring(v, 5, alpha(T.surface, dim), 1.5);
      if (s.state === "playing" && !calm) { var r = (sec * 0.8 + s.id * 0.3) % 1; ring(v, 6 + r * 15, alpha(s.hue, (1 - r) * 0.7 * dim), 1.6); }
      if (s.state === "buffering") { var sp = calm ? 0 : sec * 4.5; ring(v, 10, alpha(s.hue, dim), 2.2, sp, sp + 4.2); }
      if (s.state === "paused") { fg.fillStyle = alpha(T.text, dim); fg.fillRect(v[0] + 8, v[1] - 6, 3, 12); fg.fillRect(v[0] + 14, v[1] - 6, 3, 12); }
      hits.push({ p: v, row: s.row, id: s.id });
    });
    if (home && seen(home)) {
      var at = proj(home);
      var busy = plays.some(function (s) { return !s.ended && s.ll; });
      if (busy && !calm) for (var q = 0; q < 2; q++) { var f = (sec * 0.45 + q / 2) % 1; ring(at, 9 + f * 24, alpha(T.text, (1 - f) * 0.45), 1.3); }
      dot(at, 11, alpha(T.surface, 1)); ring(at, 11, alpha(T.text, 1), 2);
      fg.beginPath();
      fg.moveTo(at[0] - 6, at[1] + 0.5); fg.lineTo(at[0], at[1] - 5.5); fg.lineTo(at[0] + 6, at[1] + 0.5);
      fg.moveTo(at[0] - 4, at[1] - 0.5); fg.lineTo(at[0] - 4, at[1] + 5); fg.lineTo(at[0] + 4, at[1] + 5); fg.lineTo(at[0] + 4, at[1] - 0.5);
      fg.strokeStyle = alpha(T.text, 1); fg.lineWidth = 1.6; fg.stroke();
      label(at, homeWords);
    }
    place();
  }
  function label(p, words) {
    fg.font = "600 12px " + getComputedStyle(document.body).fontFamily;
    var w = fg.measureText(words).width + 16;
    // Below, above, left or right of the house: the first that covers no viewer.
    var spotsFor = [[p[0] - w / 2, p[1] + 17], [p[0] - w / 2, p[1] - 38], [p[0] - w - 17, p[1] - 10], [p[0] + 17, p[1] - 10]];
    var free = spotsFor.find(function (s) {
      return s[0] >= 6 && s[0] + w <= W - 6 && s[1] >= 6 && !hits.some(function (h) {
        return h.p[0] > s[0] - 8 && h.p[0] < s[0] + w + 8 && h.p[1] > s[1] - 8 && h.p[1] < s[1] + 29;
      });
    }) || spotsFor[0];
    var x = Math.min(W - w - 6, Math.max(6, free[0])), y = free[1];
    fg.fillStyle = alpha(T.surface, 0.9); fg.beginPath(); fg.roundRect(x, y, w, 21, 7); fg.fill();
    fg.fillStyle = alpha(T.text, 1); fg.textBaseline = "middle"; fg.fillText(words, x + 8, y + 11);
  }

  // ---- the card beside a point --------------------------------------------
  var carded = null;
  function place() {
    var h = hover ? hits.find(function (x) { return x.row === hover; }) : hits.find(function (x) { return x.id === selected && selected !== null; });
    if (!h) { card.hidden = true; carded = null; return; }
    if (carded !== h.row) {
      carded = h.row;
      card.replaceChildren.apply(card, Array.prototype.map.call(h.row.querySelectorAll("[data-card-line]"), function (el) {
        var line = document.createElement(el.tagName === "B" ? "b" : "small");
        line.textContent = el.textContent;
        return line;
      }));
    }
    card.hidden = false;
    var x = h.p[0] + 16, y = h.p[1] - 14;
    if (x + card.offsetWidth > W - 56) x = h.p[0] - card.offsetWidth - 16;
    card.style.left = Math.max(6, x) + "px";
    card.style.top = Math.max(6, Math.min(H - card.offsetHeight - 6, y)) + "px";
  }

  // ---- choosing and turning -------------------------------------------------
  function fly(to) {
    if (still()) { spin = to; drawBase(); return; }
    var from = spin.slice(), d = ((to[0] - from[0] + 540) % 360) - 180;
    flight = { from: from, d: [d, to[1] - from[1]], t: performance.now() };
  }
  // Brings a place to the middle, so zooming in goes to it.
  function centreOn(ll) {
    pan = [0, 0];
    if (view === "globe") { fly([-ll[0], Math.max(-80, Math.min(80, -ll[1])), 0]); return; }
    project();
    var p = proj(ll);
    pan = [W / 2 - p[0], H / 2 - p[1]];
    drawBase();
  }
  function chosen() {
    var s = plays.find(function (x) { return x.id === selected && !x.ended; });
    return s && s.ll ? s.ll : null;
  }
  function zoomTo(value) {
    zoom = Math.max(0.8, Math.min(12, value));
    var ll = chosen();
    if (ll) centreOn(ll);
    else drawBase();
  }
  function pick(id) {
    selected = id;
    var s = plays.find(function (x) { return x.id === id; });
    if (s && s.ll && zoom > 1.5) {
      centreOn(s.ll);
    } else if (s && s.ll && view === "globe" && !seen(s.ll)) {
      // Turn so that both ends of the line can be seen.
      var mid = home ? d3.geoInterpolate(home, s.ll)(0.5) : s.ll;
      fly([-mid[0], Math.max(-55, Math.min(55, -mid[1])), 0]);
    }
    Array.prototype.forEach.call(side.querySelectorAll("[data-play]"), function (row) {
      row.setAttribute("aria-pressed", String(Number(row.dataset.play) === id));
    });
    drawBase();
  }

  // Opens a city's row and brings it into view.
  function open(row) {
    var details = row.querySelector("details");
    if (!details) return;
    details.open = true;
    row.scrollIntoView({ block: "nearest" });
  }

  function frame(now) {
    if (flight) {
      var t = ease((now - flight.t) / 900);
      spin = [flight.from[0] + flight.d[0] * t, flight.from[1] + flight.d[1] * t, 0];
      if (t >= 1) flight = null;
      drawBase();
    }
    plays = plays.filter(function (s) { return !(s.ended && now - s.ended > SHRINK); });
    drawArcs(now);
    requestAnimationFrame(frame);
  }

  function choose(attr, current, set) {
    var buttons = document.querySelectorAll("[" + attr + "]");
    function mark(value) {
      Array.prototype.forEach.call(buttons, function (b) {
        if (b.getAttribute(attr) === value) b.setAttribute("aria-current", "true");
        else b.removeAttribute("aria-current");
      });
    }
    Array.prototype.forEach.call(buttons, function (b) {
      b.addEventListener("click", function (e) {
        e.preventDefault();
        var value = b.getAttribute(attr);
        mark(value);
        set(value);
      });
      // They act as buttons, so the space bar presses them too.
      b.addEventListener("keydown", function (e) {
        if (e.key === " ") { e.preventDefault(); b.click(); }
      });
    });
    mark(current);
  }

  function listen() {
    choose("data-map-view", view, function (v) { view = v; keep("map-view", v); zoom = 1; pan = [0, 0]; drawBase(); });
    choose("data-map-look", look, function (v) { look = v; keep("map-look", v); drawBase(); });
    choose("data-map-mark", mark, function (v) { mark = v; keep("map-mark", v); });
    Array.prototype.forEach.call(document.querySelectorAll("[data-needs-script]"), function (el) { el.hidden = false; });
    Array.prototype.forEach.call(stage.querySelectorAll("[data-zoom]"), function (b) {
      b.addEventListener("click", function () {
        var by = Number(b.dataset.zoom);
        if (by === 0) { zoom = 1; pan = [0, 0]; pick(null); fly(facing()); }
        else zoomTo(zoom * by);
      });
    });
    var chooseHome = document.querySelector("[data-home-pick]");
    if (chooseHome) chooseHome.addEventListener("click", function () {
      picking = true;
      top_.style.cursor = "crosshair";
      stage.scrollIntoView({ block: "nearest" });
    });
    // Two fingers zoom.
    var fingers = new Map(), apart = 0;
    function spread() {
      var two = Array.from(fingers.values());
      return Math.hypot(two[0][0] - two[1][0], two[0][1] - two[1][1]);
    }
    function lifted(e) {
      fingers.delete(e.pointerId); apart = 0;
      if (pinching && fingers.size < 2) { pinching = false; drawBase(); }
    }
    top_.addEventListener("pointercancel", function (e) { lifted(e); drag = null; drawBase(); });
    top_.addEventListener("pointerdown", function (e) {
      fingers.set(e.pointerId, [e.clientX, e.clientY]);
      flight = null;
      top_.setPointerCapture(e.pointerId);
      if (fingers.size === 2) { apart = spread(); drag = null; pinching = true; return; }
      drag = { x: e.clientX, y: e.clientY, moved: false };
    });
    function under(e) {
      var box = top_.getBoundingClientRect(), x = e.clientX - box.left, y = e.clientY - box.top;
      // The last drawn is on top.
      var hit = hits.slice().reverse().find(function (h) { return Math.hypot(h.p[0] - x, h.p[1] - y) < (h.r || 14); });
      return { x: x, y: y, hit: hit || null };
    }
    top_.addEventListener("pointermove", function (e) {
      if (fingers.has(e.pointerId)) fingers.set(e.pointerId, [e.clientX, e.clientY]);
      if (fingers.size === 2 && apart > 0) {
        var now = spread();
        zoomTo(zoom * now / apart);
        apart = now;
        return;
      }
      if (drag) {
        var dx = e.clientX - drag.x, dy = e.clientY - drag.y;
        if (Math.abs(dx) + Math.abs(dy) < 3 && !drag.moved) return;
        drag.moved = true; drag.x = e.clientX; drag.y = e.clientY;
        if (view === "globe") {
          var k = 60 / proj.scale();
          spin = [spin[0] + dx * k, Math.max(-80, Math.min(80, spin[1] - dy * k)), 0];
        } else pan = [pan[0] + dx, pan[1] + dy];
        drawBase();
        return;
      }
      var found = under(e);
      hover = found.hit ? found.hit.row : null;
      top_.style.cursor = picking ? "crosshair" : hover ? "pointer" : "";
    });
    top_.addEventListener("pointerup", function (e) {
      lifted(e);
      var tapped = drag && !drag.moved;
      drag = null;
      if (tapped && picking) {
        var found = under(e), ll = proj.invert([found.x, found.y]);
        var round = view === "globe" ? proj.translate() : null;
        if (round && Math.hypot(found.x - round[0], found.y - round[1]) > proj.scale()) ll = null;
        if (ll && isFinite(ll[0]) && Math.abs(ll[0]) <= 180 && Math.abs(ll[1]) <= 90) {
          var form = document.querySelector("[data-home-form]");
          form.elements.latitude.value = ll[1].toFixed(2);
          form.elements.longitude.value = ll[0].toFixed(2);
          picking = false;
          form.requestSubmit();
          return;
        }
      }
      if (tapped) {
        var hit = under(e).hit;
        if (hit && hit.spot) {
          if (zoom > 1.5) centreOn(hit.spot.ll);
          open(hit.row);
        } else pick(hit && hit.id !== undefined ? hit.id : null);
      }
      drawBase();
    });
    top_.addEventListener("pointerleave", function () { hover = null; });
    top_.addEventListener("wheel", function (e) {
      if (!e.ctrlKey) return;
      e.preventDefault();
      zoomTo(zoom * (e.deltaY < 0 ? 1.15 : 0.87));
    }, { passive: false });
    side.addEventListener("click", function (e) {
      var row = e.target.closest("[data-play]");
      if (row) pick(selected === Number(row.dataset.play) ? null : Number(row.dataset.play));
    });
    // A city opened from the list: turn the globe to it. A press, not the
    // "toggle" event, which the refresh fires too when it reopens a city.
    side.addEventListener("click", function (e) {
      var summary = e.target.closest("[data-spot] summary");
      if (!summary || summary.parentElement.open) return;
      var ll = lonLat(summary.closest("[data-spot]"));
      if (ll && view === "globe" && !seen(ll)) fly([-ll[0], Math.max(-55, Math.min(55, -ll[1])), 0]);
    });
    document.addEventListener("keydown", function (e) {
      if (e.key === "Escape") { picking = false; pick(null); }
    });
    new MutationObserver(function () { colours(); drawBase(); }).observe(root, { attributes: true });
    window.matchMedia("(prefers-color-scheme: light)").addEventListener("change", function () { colours(); drawBase(); });
    new ResizeObserver(size).observe(stage);
  }

  // ---- asking again ---------------------------------------------------------
  var had = side.innerHTML;
  function ask() {
    if (document.hidden) return;
    fetch(stage.dataset.from, { headers: { accept: "text/html" } }).then(function (answer) {
      // Turned off (a redirect) or no longer allowed to see it: names and
      // places must not stay on the screen, so the page is loaded again.
      if (answer.redirected || answer.status === 401 || answer.status === 403) {
        window.location.reload();
        return null;
      }
      // Anything else: leave what is shown.
      if (!answer.ok) return null;
      return answer.text();
    }).then(function (text) {
      if (text === null) return;
      var parsed = new DOMParser().parseFromString(text, "text/html").querySelector("[data-list]");
      if (!parsed || parsed.innerHTML === had) return;
      had = parsed.innerHTML;
      var active = side.contains(document.activeElement) ? document.activeElement : null;
      var focused = active && active.getAttribute("data-play");
      var on = active && active.closest("[data-spot]");
      var onKey = on && on.dataset.key;
      var opened = Array.prototype.map.call(side.querySelectorAll("[data-spot] details[open]"), function (d) {
        return d.parentElement.dataset.key;
      });
      var scrolled = side.scrollTop;
      side.replaceChildren.apply(side, Array.prototype.slice.call(parsed.childNodes));
      Array.prototype.forEach.call(side.querySelectorAll("[data-spot]"), function (row) {
        if (opened.indexOf(row.dataset.key) >= 0) row.querySelector("details").open = true;
        if (row.dataset.key === onKey) row.querySelector("summary").focus();
      });
      side.scrollTop = scrolled;
      carded = null;
      readList();
      var again = focused && side.querySelector('[data-play="' + Number(focused) + '"]');
      if (again) again.focus();
    }).catch(function () { /* the next round asks again */ });
  }

  function json(url) { return fetch(url).then(function (r) { if (!r.ok) throw new Error(url); return r.json(); }); }
  Promise.all([json(stage.dataset.atlas), json(stage.dataset.states)]).then(function (got) {
    countries = topojson.feature(got[0], got[0].objects.countries);
    borders = topojson.mesh(got[0], got[0].objects.countries);
    states = got[1];
    // The sphere maths wants rings wound one way round.
    states.features.forEach(function (f) {
      if (d3.geoArea(f) > 2 * Math.PI) {
        (f.geometry.type === "Polygon" ? [f.geometry.coordinates] : f.geometry.coordinates).forEach(function (poly) {
          poly.forEach(function (r) { r.reverse(); });
        });
      }
    });
    rough = coarse(countries);
    listen();
    readList();
    spin = facing();
    size();
    requestAnimationFrame(frame);
    window.setInterval(ask, 10000);
  });
})();
