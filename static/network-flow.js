// The drawn map's traffic lanes, painted on two canvases under the map's SVG:
// one for what stands still, one for what moves. Redrawing them as SVG, blur
// and all, held a large network to a few frames a second (#591).
// `network-graph.js` still draws every lane; here they are made see-through
// and stay the source of shape, colour and dimming, and of the hover text.
// The flow can be drawn three ways (#627): a river, the start, or comets, or the lanes.
// All three move by sliding dashes along a path, so none costs much more than
// another, and each shows direction and amount when nothing moves.
(function () {
  var svg = document.querySelector("[data-net-svg]");
  if (!svg) return;
  var stage = svg.parentElement;
  var make = function () {
    var c = document.createElement("canvas");
    c.setAttribute("aria-hidden", "true");
    c.className = "net-canvas";
    stage.insertBefore(c, svg);
    return c;
  };
  var base = make(), top = make(), still = [], moving = [], stale = true, view = "";
  stage.classList.add("net-canvassed");

  // The chosen way of drawing, kept in this browser like the other flow switches.
  var STYLES = ["lanes", "comets", "river"], STYLE_KEY = "net-flow-style", style = "river";
  try { var saved = window.localStorage.getItem(STYLE_KEY); if (STYLES.indexOf(saved) >= 0) style = saved; } catch (e) { /* private mode */ }
  var buttons = document.querySelectorAll("[data-net-flow-style]");
  var press = function () {
    buttons.forEach(function (b) { b.setAttribute("aria-pressed", String(b.getAttribute("data-net-flow-style") === style)); });
  };
  press();
  buttons.forEach(function (b) {
    b.addEventListener("click", function () {
      var word = b.getAttribute("data-net-flow-style");
      if (STYLES.indexOf(word) < 0 || word === style) return;
      style = word;
      try { window.localStorage.setItem(STYLE_KEY, style); } catch (e) { /* private mode */ }
      press();
      soon();
    });
  });

  // How much a path or a group above it is turned down (another one is pointed at).
  var opacityOf = function (path, s) {
    var dim = /opacity\(([\d.]+)\)/.exec(s.filter);
    var o = parseFloat(s.opacity) * parseFloat(s.strokeOpacity) * (dim ? parseFloat(dim[1]) : 1);
    for (var up = path.parentNode; up && up !== svg; up = up.parentNode) o *= parseFloat(getComputedStyle(up).opacity);
    return o;
  };
  // The river bends the hidden lanes too, so that pointing at it still names the
  // device. What `network-graph.js` drew is kept, to read from and to put back.
  var drawnAs = function (path) { return path.dataset.d0 || path.getAttribute("d"); };
  var bend = function (path, d) {
    if (d === null) { if (path.dataset.d0) path.setAttribute("d", path.dataset.d0); return; }
    if (!path.dataset.d0) path.dataset.d0 = path.getAttribute("d");
    path.setAttribute("d", d);
  };

  var read = function () {
    svg.querySelectorAll("path[data-d0]").forEach(function (path) { bend(path, null); });
    if (style === "lanes") readLanes(); else readLinks(style === "river" ? river : comets);
  };

  var readLanes = function () {
    var glow = {}, band = {}, dots = {};
    var add = function (set, key, path, make) {
      if (!set[key]) { set[key] = make; set[key].p = new Path2D(); }
      set[key].p.addPath(new Path2D(path.getAttribute("d")));
    };
    svg.querySelectorAll(".net-lane, .net-px").forEach(function (path) {
      var s = getComputedStyle(path);
      if (s.display === "none") return;
      var o = opacityOf(path, s);
      var w = parseFloat(path.getAttribute("stroke-width") || s.strokeWidth);
      var dash = s.strokeDasharray === "none" ? [] : s.strokeDasharray.split(/[ ,]+/).map(parseFloat);
      var cls = path.classList;
      var key = [s.stroke, w, dash, o].join();
      if (cls.contains("net-glow")) add(glow, key, path, { c: s.stroke, w: w, dash: [], o: o });
      else if (cls.contains("net-px")) {
        var moves = s.animationName !== "none";
        var dur = parseFloat(s.animationDuration) || 1.1, rev = s.animationDirection === "reverse", shift = cls.contains("net-px-b") ? 5 : 0;
        add(dots, [key, moves, dur, rev, shift].join(), path, { c: s.stroke, w: w, dash: dash, o: o, moves: moves, dur: dur, rev: rev, shift: shift });
      } else add(band, key, path, { c: s.stroke, w: w, dash: dash, o: o });
    });
    var list = function (set) { return Object.keys(set).map(function (k) { return set[k]; }); };
    // Three see-through strokes stand in for the blur.
    var soft = [];
    list(glow).forEach(function (g) {
      [[g.w + 7, 0.05], [g.w + 3, 0.08], [Math.max(1, g.w - 1), 0.11]].forEach(function (one) {
        soft.push({ c: g.c, w: one[0], dash: [], o: g.o * one[1] / 0.3, p: g.p });
      });
    });
    still = soft.concat(list(band));
    moving = list(dots);
  };

  // ---- comets and river ---------------------------------------------------
  // Both start from the same facts about each link: where its two lanes run,
  // how wide and how fast today's lanes are, and their colours.
  var readLinks = function (draw) {
    var by = {}, links = [], moves = false;
    svg.querySelectorAll(".net-lane, .net-px").forEach(function (path) {
      var id = path.getAttribute("data-to"), cls = path.classList;
      var link = by[id];
      if (!link) { link = by[id] = { down: {}, up: {}, paths: [] }; links.push(link); }
      link.paths.push(path);
      var dir = cls.contains("net-band-up") || cls.contains("net-px-up") || cls.contains("net-px-up-b") ? link.up : link.down;
      if (cls.contains("net-glow")) return;
      var s = getComputedStyle(path);
      if (cls.contains("net-band")) {
        dir.d = drawnAs(path);
        dir.pts = dir.d.slice(1).split(/[ML]/).map(function (p) { return p.split(",").map(Number); });
        dir.w = parseFloat(path.getAttribute("stroke-width"));
        link.wifi = s.strokeDasharray !== "none";
      } else if (cls.contains("net-px-b")) {
        dir.light = s.stroke;
      } else {
        dir.c = s.stroke;
        dir.o = opacityOf(path, s);
        dir.pace = cls.contains("net-f3") ? 2 : cls.contains("net-f2") ? 1 : 0;
        if (s.animationName !== "none") moves = true;
      }
    });
    // Words dark: the page is light, and a pale head would not show on it.
    var word = svg.querySelector(".net-nm"), pale = false;
    if (word) {
      var fill = getComputedStyle(word).fill, parts = (fill.match(/[\d.]+/g) || []).slice(0, 3).map(Number);
      var scale = fill.indexOf("color(") === 0 ? 255 : 1;
      pale = parts.length === 3 && (parts[0] + parts[1] + parts[2]) * scale / 3 < 128;
    }
    var under = {}, over = {};
    // Strokes that look alike are drawn in one go.
    var put = function (set, one, path) {
      var key = [one.c, one.w, one.o, one.dash, one.base, one.sign, one.speed, one.cap].join("|");
      if (!set[key]) { set[key] = one; one.p = new Path2D(); }
      set[key].p.addPath(path);
    };
    draw(links.filter(function (l) { return l.down.pts && l.up.pts; }), {
      moves: moves, onPale: pale,
      still: function (one, path) { put(under, one, path); },
      flow: function (one, path) { one.moves = moves; put(over, one, path); }
    });
    var list = function (set) { return Object.keys(set).map(function (k) { return set[k]; }); };
    still = list(under);
    moving = list(over);
  };

  var lengthOf = function (pts) {
    var sum = 0;
    for (var i = 1; i < pts.length; i++) sum += Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
    return sum;
  };
  // A line of points as a path, its corners rounded.
  var rounded = function (pts, r) {
    var p = new Path2D();
    p.moveTo(pts[0][0], pts[0][1]);
    for (var i = 1; i < pts.length - 1; i++) {
      var a = pts[i - 1], b = pts[i], c = pts[i + 1];
      var room = Math.min(Math.hypot(b[0] - a[0], b[1] - a[1]), Math.hypot(c[0] - b[0], c[1] - b[1])) / 2;
      p.arcTo(b[0], b[1], c[0], c[1], Math.min(r, room));
    }
    p.lineTo(pts[pts.length - 1][0], pts[pts.length - 1][1]);
    return p;
  };
  // The point a distance along a line of points, and the way it heads there.
  var at = function (pts, s) {
    for (var i = 1; i < pts.length; i++) {
      var dx = pts[i][0] - pts[i - 1][0], dy = pts[i][1] - pts[i - 1][1], d = Math.hypot(dx, dy);
      if (d && (s <= d || i === pts.length - 1)) {
        var f = Math.min(1, s / d);
        return { x: pts[i - 1][0] + dx * f, y: pts[i - 1][1] + dy * f, tx: dx / d, ty: dy / d };
      }
      s -= d;
    }
    return { x: pts[0][0], y: pts[0][1], tx: 0, ty: 1 };
  };

  // Two fine wires, and lights with tails running along them: to the device on
  // one, back from it on the other. Bigger is more, faster is busier.
  var comets = function (links, out) {
    links.forEach(function (l) {
      var wifi = l.wifi ? [10, 6] : [];
      [[l.down, true], [l.up, false]].forEach(function (way) {
        var d = way[0], toDevice = way[1], path = rounded(d.pts, 22);
        out.still({ c: d.c, w: Math.round(d.w) + 5, o: d.o * 0.1, dash: [] }, path);
        out.still({ c: d.c, w: 1.5, o: d.o * 0.6, dash: wifi }, path);
        var head = Math.round(3.6 + 0.56 * d.w), pace = d.pace;
        var tail = [26, 40, 44][pace], apart = [110, 78, 56][pace], speed = [70, 110, 170][pace];
        var bright = out.onPale ? d.c : d.light || d.c;
        // Still: one comet in each direction, part way along; its tail says which way.
        var here = out.moves ? 0 : lengthOf(d.pts) * (toDevice ? 0.62 : 0.42);
        var stroke = function (colour, width, alpha, len, cap) {
          var one = { c: colour, w: width, o: d.o * alpha, cap: cap, sign: toDevice ? -1 : 1, speed: speed, period: apart };
          one.dash = [len, out.moves ? apart - len : 100000];
          one.base = toDevice ? len - here : -here;
          out.flow(one, path);
        };
        stroke(d.c, head * 0.45, 0.4, tail, "butt");
        stroke(d.c, head * 0.8, 0.8, Math.round(tail * 0.45), "butt");
        stroke(bright, head, 1, 0.01, "round");
      });
    });
  };

  // Branches that leave their trunk side by side in curves, filled with grains:
  // drifting to the device in one half, back from it in the other. In rings and
  // the stacked tree, where a curve would cross other devices, the river keeps
  // to the lanes' own course.
  var GRAIN = [[2.5, 7, 2.5, 13, 2.5, 5, 2.5, 19], [2, 11, 2, 4, 2, 23, 2, 8], [3, 17, 3, 6, 3, 10]];
  var river = function (links, out) {
    var compact = svg.closest("[data-net-graph]").classList.contains("net-compact");
    var trunks = {};
    links.forEach(function (l) {
      var mid = function (i) { return [(l.down.pts[i][0] + l.up.pts[i][0]) / 2, (l.down.pts[i][1] + l.up.pts[i][1]) / 2]; };
      l.mid = l.down.pts.map(function (p, i) { return mid(i); });
      l.width = (l.down.w + l.up.w) * 1.15;
      l.bent = !compact && l.mid.length === 4;
      l.from = 0;
      if (l.bent) { var key = Math.round(l.mid[0][0]) + "," + Math.round(l.mid[0][1]); (trunks[key] = trunks[key] || []).push(l); }
    });
    Object.keys(trunks).forEach(function (key) {
      var all = trunks[key].sort(function (p, q) { return p.mid[3][0] - q.mid[3][0]; });
      var total = all.reduce(function (sum, l) { return sum + l.width; }, 0), fit = Math.min(1, 96 / total), left = -total / 2;
      all.forEach(function (l) { l.from = (left + l.width / 2) * fit; left += l.width; });
    });
    links.forEach(function (l) {
      var line = l.mid;
      if (l.bent) {
        var a = l.mid[0], z = l.mid[3], ax = a[0] + l.from, ay = a[1], middle = (ay + z[1]) / 2;
        line = [];
        for (var i = 0; i <= 32; i++) {
          var t = i / 32, u = 1 - t;
          line.push([u * u * u * ax + 3 * u * u * t * ax + 3 * u * t * t * z[0] + t * t * t * z[0],
                     u * u * u * ay + 3 * u * u * t * middle + 3 * u * t * t * middle + t * t * t * z[1]]);
        }
        var bent = "M" + line.map(function (p) { return p[0].toFixed(1) + "," + p[1].toFixed(1); }).join("L");
        l.paths.forEach(function (path) { bend(path, bent); });
      }
      // The line moved sideways by `by`: less than nothing is left of the way down.
      var beside = function (by) {
        return line.map(function (p, i) {
          var before = line[Math.max(0, i - 1)], after = line[Math.min(line.length - 1, i + 1)];
          var turn = function (a, b) { var dx = b[0] - a[0], dy = b[1] - a[1], n = Math.hypot(dx, dy) || 1; return [dy / n, -dx / n]; };
          var n1 = i ? turn(before, p) : turn(p, after), n2 = i < line.length - 1 ? turn(p, after) : n1;
          var k = by / Math.max(0.35, 1 + n1[0] * n2[0] + n1[1] * n2[1]);
          return [p[0] + (n1[0] + n2[0]) * k, p[1] + (n1[1] + n2[1]) * k];
        });
      };
      var downWide = l.width * l.down.w / (l.down.w + l.up.w);
      [[l.down, true, downWide, (downWide - l.width) / 2], [l.up, false, l.width - downWide, downWide / 2]].forEach(function (half) {
        var d = half[0], toDevice = half[1], wide = half[2], off = half[3];
        var middle = beside(off), path = rounded(middle, 14), round = Math.round(wide * 2) / 2;
        out.still({ c: d.c, w: round + 9, o: d.o * 0.07, dash: [] }, path);
        out.still({ c: d.c, w: round + 4, o: d.o * 0.12, dash: [] }, path);
        out.still({ c: d.c, w: round, o: d.o * 0.34, dash: l.wifi ? [10, 6] : [] }, path);
        // Where the river keeps straight to the lanes' course, one row of grains
        // is enough, and keeps it no dearer to draw than the lanes.
        var rows = wide < 5 || !l.bent ? 1 : 2, bright = out.onPale ? d.c : d.light || d.c;
        for (var i = 0; i < rows; i++) {
          var grain = GRAIN[(i + (toDevice ? 0 : 1)) % 3];
          out.flow({ c: i % 2 ? bright : d.c, w: wide < 9 ? 2.6 : 3.2, o: d.o, cap: "butt", dash: grain,
                     sign: toDevice ? -1 : 1, speed: [40, 65, 100][d.pace] * [1, 0.78][i], base: i * 7,
                     period: grain.reduce(function (sum, v) { return sum + v; }, 0) },
                   rounded(beside(off + ((i + 0.5) / rows - 0.5) * wide), 14));
        }
        if (out.moves) return;
        // Still: an arrowhead on each half says which way it runs.
        var p = at(middle, lengthOf(middle) * (toDevice ? 0.6 : 0.4)), way = toDevice ? 1 : -1;
        var tx = p.tx * way, ty = p.ty * way, size = Math.max(4, wide * 0.7), mark = new Path2D();
        mark.moveTo(p.x - tx * size - ty * size, p.y - ty * size + tx * size);
        mark.lineTo(p.x, p.y);
        mark.lineTo(p.x - tx * size + ty * size, p.y - ty * size - tx * size);
        out.flow({ c: bright, w: Math.round(Math.max(2, l.width * 0.14)), o: d.o, cap: "round", dash: [] }, mark);
      });
    });
  };

  var place = function (c) {
    var r = svg.getBoundingClientRect(), o = stage.getBoundingClientRect(), k = window.devicePixelRatio || 1;
    var w = Math.round(r.width * k), h = Math.round(r.height * k);
    if (c.width !== w || c.height !== h) { c.width = w; c.height = h; }
    c.style.left = (r.left - o.left - stage.clientLeft) + "px";
    c.style.top = (r.top - o.top - stage.clientTop) + "px";
    c.style.width = r.width + "px";
    c.style.height = r.height + "px";
  };
  var paint = function (c, list, t) {
    var x = c.getContext("2d"), k = window.devicePixelRatio || 1;
    x.setTransform(1, 0, 0, 1, 0, 0);
    x.clearRect(0, 0, c.width, c.height);
    var m = /translate\(([-\d.e]+)[ ,]+([-\d.e]+)\)\s*scale\(([\d.e]+)\)/.exec(view);
    if (!m) return;
    x.setTransform(k * m[3], 0, 0, k * m[3], k * m[1], k * m[2]);
    list.forEach(function (one) {
      x.globalAlpha = one.o;
      x.strokeStyle = one.c;
      x.lineWidth = one.w;
      x.lineCap = one.cap || "butt";
      x.setLineDash(one.dash);
      if (one.period) {
        x.lineDashOffset = one.base + (one.moves ? one.sign * ((t / 1000 * one.speed) % one.period) : 0);
      } else {
        var turn = one.moves ? (t / 1000 / one.dur) % 1 : 0;
        x.lineDashOffset = (one.shift || 0) * -1 + (one.rev ? 10 : -10) * turn;
      }
      x.stroke(one.p);
    });
  };

  var drawnStill = false;
  var frame = function (t) {
    var g = svg.querySelector(":scope > g");
    var now = g ? (g.getAttribute("transform") || "") : "";
    var moved = now !== view || svg.clientWidth !== base.clientWidth || svg.clientHeight !== base.clientHeight;
    view = now;
    var changed = stale;
    if (stale) { stale = false; read(); }
    if (changed || moved) { place(base); place(top); paint(base, still, t); }
    var alive = moving.some(function (one) { return one.moves; });
    if (alive || changed || moved || !drawnStill) { paint(top, moving, t); drawnStill = !alive; }
    window.requestAnimationFrame(frame);
  };
  var soon = function () { stale = true; drawnStill = false; };
  new MutationObserver(function (all) {
    if (all.some(function (m) { return m.type === "childList" || m.attributeName === "class"; })) soon();
  }).observe(svg.closest("[data-net-graph]"), { subtree: true, childList: true, attributes: true, attributeFilter: ["class"] });
  // Colours change with the theme and its settings.
  new MutationObserver(soon).observe(document.documentElement, { attributes: true });
  window.matchMedia("(prefers-reduced-motion: reduce)").addEventListener("change", soon);
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", soon);
  window.requestAnimationFrame(frame);
})();
