// The Network page's drawn map (Network plan, 2026-12-12): the internet at
// the top, then the router, switches and access points, and each device
// under the one it hangs from, as a tree that grows downward. Laid out here
// so a branch can fold; the page's list is the map without this script.
//
// Devices come from a JSON block the server writes (never HTML), and every
// piece of text goes in with textContent, so a device named "<b>" is just
// text. Moving around works with the mouse (drag, wheel), touch (drag,
// pinch) and the keyboard (arrow keys, + and -, 0 to fit). A click on a
// device is left to the page's side-panel script: nodes are ordinary links.
//
// "Show internet traffic" draws each link as two lanes, download and
// upload, as thick as the rate on it (square-root scale, so a quiet device
// doesn't vanish next to a busy one), and writes the rates under each name.
// Colour is never the only sign: the numbers are there, with arrows.
(function () {
  "use strict";
  var root = document.querySelector("[data-net-graph]");
  var dataEl = root && root.querySelector("[data-net-graph-data]");
  var svg = root && root.querySelector("[data-net-svg]");
  if (!root || !dataEl || !svg || !svg.createSVGMatrix) return;
  var data;
  try { data = JSON.parse(dataEl.textContent); } catch (e) { return; }
  var NS = "http://www.w3.org/2000/svg";
  var NW = 150, GY = 190, FOOT = 80, COLS = 4, ROWH = 130, TILE = 36, HALF = TILE / 2;
  var stage = svg.parentNode;
  var words = {
    down: root.getAttribute("data-down") || "↓ {}",
    up: root.getAttribute("data-up") || "↑ {}",
    fold: root.getAttribute("data-fold") || "Fold {}",
    unfold: root.getAttribute("data-unfold") || "Unfold {}",
    offline: root.getAttribute("data-offline") || "offline",
    internet: root.getAttribute("data-internet") || "Internet",
    noRates: root.getAttribute("data-no-rates") || "",
    events: root.getAttribute("data-events") || "{} events",
    went: root.getAttribute("data-went") || "{} went away",
    came: root.getAttribute("data-came") || "{} came back",
    historyOff: root.getAttribute("data-off") || "",
    none: root.getAttribute("data-none") || "",
    viewing: root.getAttribute("data-viewing") || "{}",
    nobody: root.getAttribute("data-nobody") || "",
    settings: root.getAttribute("data-settings-word") || ""
  };
  var GLYPH = {
    router: "M4 15h16v5H4zM8 12l4-4 4 4",
    "switch": "M3 8h18v8H3zM6 12h2M10 12h2M14 12h2",
    ap: "M12 18v-2M6 12a8 8 0 0112 0M9 15a4 4 0 016 0",
    wireless: "M8 4h8v16H8zM11 17h2",
    wired: "M4 5h16v10H4zM9 19h6",
    unknown: "M12 7v6M12 17h.01",
    internet: "M12 3a9 9 0 100 18 9 9 0 000-18zM3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18"
  };

  // ---- the tree ---------------------------------------------------------
  var byId = {}, top = [];
  var internet = { id: "internet", name: words.internet, kind: "internet", online: true, kids: [] };
  data.nodes.forEach(function (n) { n.kids = []; byId[n.id] = n; });
  data.nodes.forEach(function (n) {
    var p = n.parent && byId[n.parent];
    (p || internet).kids.push(n);
  });
  // The internet's own rate is its gateway's uplink: the line to the world.
  var gateway = internet.kids[0];
  var folded = {};
  if (window.matchMedia && window.matchMedia("(max-width: 47.99rem)").matches) {
    data.nodes.forEach(function (n) {
      if (n.kids.length && n.parent) folded[n.id] = true;
    });
  }
  var viewKids = function (n) { return folded[n.id] ? [] : n.kids; };

  var layout = function (n) {
    var kids = viewKids(n);
    kids.forEach(layout);
    n.grid = false;
    if (!kids.length) { n.tw = NW; return; }
    var leaves = kids.every(function (k) { return !viewKids(k).length; });
    if (leaves && kids.length > COLS) {
      n.grid = true;
      n.tw = Math.min(COLS, kids.length) * NW;
    } else {
      n.tw = kids.reduce(function (sum, k) { return sum + k.tw; }, 0);
    }
  };
  var place = function (n, x0, y) {
    n.y = y;
    n.x = x0 + n.tw / 2;
    var kids = viewKids(n);
    if (n.grid) {
      var cols = Math.min(COLS, kids.length);
      kids.forEach(function (k, i) {
        k.x = x0 + (i % cols) * NW + NW / 2;
        k.y = y + GY + Math.floor(i / cols) * ROWH;
        k.row = Math.floor(i / cols);
      });
      return;
    }
    var x = x0;
    kids.forEach(function (k) { place(k, x, y + GY); x += k.tw; });
  };

  // ---- drawing ----------------------------------------------------------
  var view = { x: 0, y: 0, s: 1 };
  var layer;
  var el = function (name, attrs, parent) {
    var e = document.createElementNS(NS, name);
    for (var k in attrs) e.setAttribute(k, attrs[k]);
    if (parent) parent.appendChild(e);
    return e;
  };
  var text = function (parent, cls, x, y, value) {
    var t = el("text", { "class": cls, x: x, y: y, "text-anchor": "middle" }, parent);
    t.textContent = value;
    return t;
  };
  var size = function (bytes) {
    var units = ["B", "KB", "MB", "GB", "TB"], a = bytes, u = 0;
    while (a >= 1024 && u < units.length - 1) { a /= 1024; u++; }
    if (Math.round(a) >= 1024 && u < units.length - 1) { a = 1; u++; return "1.0 " + units[u] + "/s"; }
    var tenths = Math.round(a * 10);
    var shown = (u === 0 || tenths >= 1000) ? String(Math.round(a)) : Math.floor(tenths / 10) + "." + (tenths % 10);
    return shown + " " + units[u] + "/s";
  };
  var fill = function (template, value) { return template.replace("{}", value); };
  var clip = function (name) { return name.length > 22 ? name.slice(0, 21) + "…" : name; };
  var hasRate = function (n) { return typeof n.down === "number" || typeof n.up === "number"; };
  var rateOf = function (n) {
    if (n === internet) n = gateway || n;
    return [n.down || 0, n.up || 0];
  };
  var trafficOn = function () { return !!root.querySelector("[data-net-traffic]").checked; };

  var route = function (n, k, o) {
    // The cable from n down to k, shifted by o so two lanes run side by side.
    var y0 = n.y + FOOT, bus = n.y + (FOOT + GY - HALF - 6) / 2, y1 = k.y - HALF - 6;
    var pts;
    if (n.grid) {
      var spine = n.x - n.tw / 2 + 10;
      var by = k.row ? k.y - 44 : bus;
      pts = [[n.x, y0], [n.x, bus], [spine, bus], [spine, by], [k.x, by], [k.x, y1]];
    } else {
      pts = [[n.x, y0], [n.x, bus], [k.x, bus], [k.x, y1]];
    }
    var d = pts.map(function (p, i) { return (i ? "L" : "M") + (p[0] + o) + "," + (p[1] + (i === 0 || i === pts.length - 1 ? 0 : o)); });
    return d.join("");
  };

  var draw = function () {
    layout(internet);
    place(internet, 0, 60);
    while (svg.firstChild) svg.removeChild(svg.firstChild);
    var g = layer = el("g", {}, svg);
    var links = el("g", {}, g), nodes = el("g", {}, g);
    var traffic = trafficOn(), max = 1;
    data.nodes.forEach(function (n) { max = Math.max(max, (n.down || 0) + (n.up || 0)); });
    var walk = function (n) {
      viewKids(n).forEach(function (k) {
        var r = rateOf(k), off = !k.online;
        if (traffic && !off && (r[0] || r[1])) {
          // How much a link carries is its width and its pace: the busiest
          // link is the thickest and the fastest, a trickle is a thread.
          var wd = 1.5 + 11 * Math.pow(r[0] / max, 0.55), wu = 1.5 + 11 * Math.pow(r[1] / max, 0.55);
          var o = Math.max(wd, wu) / 2 + 0.8;
          var pace = function (v) { var f = v / max; return f > 0.4 ? " net-f3" : f > 0.08 ? " net-f2" : " net-f1"; };
          // A soft glow and band, then rows of small square pixels streaming
          // along it (download towards the device, upload back up).
          var lane = function (which, rate, w, centre) {
            var rev = which === "up" ? " net-px-rev" : "";
            el("path", { d: route(n, k, centre), "class": "net-lane net-glow net-glow-" + which, "stroke-width": w * 2 + 2, "data-to": k.id }, links);
            el("path", { d: route(n, k, centre), "class": "net-lane net-band net-band-" + which, "stroke-width": w, "stroke-dasharray": k.wifi ? "10 6" : "none", "data-to": k.id }, links);
            var rows = Math.max(1, Math.min(3, Math.round(w / 4))), rw = w / rows;
            for (var i = 0; i < rows; i++) {
              var at = centre + (i - (rows - 1) / 2) * rw;
              el("path", { d: route(n, k, at), "class": "net-px net-px-" + which + rev + pace(rate), "stroke-width": Math.max(1.5, rw - 1), "data-to": k.id }, links);
              el("path", { d: route(n, k, at), "class": "net-px net-px-b net-px-" + which + "-b" + rev + pace(rate), "stroke-width": Math.max(1.5, rw - 1), "data-to": k.id }, links);
            }
          };
          lane("down", r[0], wd, -o);
          lane("up", r[1], wu, o);
          // The amount on the cable itself, in a size that stays the same on
          // screen however far the map is zoomed out, with its share of the
          // line to the world on hover. Quiet links (under 3 %) stay bare.
          var total = r[0] + r[1], world = rateOf(internet), all = world[0] + world[1];
          var share = all > 0 ? Math.round(100 * total / all) : 0;
          var tip = el("title", {}, links.lastChild);
          tip.textContent = k.name + ": " + fill(words.down, size(r[0])) + " " + fill(words.up, size(r[1])) + (share ? " (" + share + " %)" : "");
          if (share >= 3 || !all) {
            var badge = el("text", { "class": "net-badge", x: k.x, y: k.y - HALF - 14, "text-anchor": "middle" }, links);
            badge.textContent = size(total);
          }
        } else {
          el("path", { d: route(n, k, 0), "class": "net-link" + (off ? " net-link-off" : "") + (k.wifi ? " net-link-wifi" : ""), "data-to": k.id }, links);
        }
        walk(k);
      });
    };
    walk(internet);
    var drawNode = function (n) {
      var off = !n.online && n !== internet;
      var label = n.name + (off ? ", " + words.offline : "");
      var g2;
      if (n.href) {
        g2 = el("a", { "class": "net-gnode net-k-" + n.kind + (off ? " net-gnode-off" : ""), href: n.href, "aria-label": label, "data-id": n.id }, nodes);
      } else {
        g2 = el("g", { "class": "net-gnode net-k-" + n.kind + (off ? " net-gnode-off" : ""), role: "img", "aria-label": label }, nodes);
      }
      var glyph = GLYPH[n.kind] || GLYPH.unknown;
      el("rect", { "class": "net-sq", x: n.x - HALF, y: n.y - HALF, width: TILE, height: TILE, rx: 8 }, g2);
      el("path", { d: glyph, "class": "net-glyph", transform: "translate(" + (n.x - 10.8) + "," + (n.y - 10.8) + ") scale(0.9)" }, g2);
      var t = text(g2, "net-nm", n.x, n.y + HALF + 16, clip(n.name));
      var tt = el("title", {}, t); tt.textContent = n.name;
      var line = n.y + HALF + 30;
      if (n.wifi && (n.ssid || typeof n.signal === "number")) {
        text(g2, "net-sub", n.x, line, [n.ssid, typeof n.signal === "number" ? n.signal + " dBm" : null].filter(Boolean).join(" · "));
        line += 14;
      }
      if (off) {
        // State in words, with a dot: never colour alone (style guide).
        var w = 14 + words.offline.length * 6.4;
        el("rect", { "class": "net-pill", x: n.x - w / 2, y: line - 12, width: w, height: 18, rx: 9 }, g2);
        el("circle", { "class": "net-pill-dot", cx: n.x - w / 2 + 10, cy: line - 3, r: 3 }, g2);
        text(g2, "net-pill-text", n.x + 5, line, words.offline);
      } else if (traffic) {
        var r = rateOf(n);
        if (n === internet ? (gateway && hasRate(gateway)) : hasRate(n)) {
          // Both rates on one line under the name, as UniFi does.
          var rt = text(g2, "net-rate", n.x, line, "");
          var da = el("tspan", { "class": "net-dn" }, rt); da.textContent = fill(words.down, size(r[0]));
          var ub = el("tspan", { "class": "net-up", dx: 8 }, rt); ub.textContent = fill(words.up, size(r[1]));
        }
      }
    };
    var drawAll = function (n) {
      drawNode(n);
      viewKids(n).forEach(drawAll);
      if (n.kids.length && n !== internet) {
        var f = el("g", { "class": "net-fold", "data-id": "fold:" + n.id, tabindex: 0, role: "button", "aria-expanded": folded[n.id] ? "false" : "true",
          // With what is drawn on it, so it can be said to a program that listens.
          "aria-label": fill(folded[n.id] ? words.unfold : words.fold, n.name) + (folded[n.id] ? " (+" + n.kids.length + ")" : ""),
          transform: "translate(" + n.x + "," + (n.y + FOOT + 16) + ")" }, nodes);
        if (folded[n.id]) {
          el("rect", { x: -17, y: -10, width: 34, height: 20, rx: 10 }, f);
          var c = el("text", { y: 4.5 }, f); c.textContent = "+" + n.kids.length;
        } else {
          el("circle", { r: 9 }, f);
          var m = el("text", { y: 4.5 }, f); m.textContent = "−";
        }
        var flip = function () { folded[n.id] = !folded[n.id]; draw(); fit(); };
        f.addEventListener("click", function (e) { e.stopPropagation(); flip(); });
        f.addEventListener("keydown", function (e) {
          if (e.key === "Enter" || e.key === " ") { e.preventDefault(); flip(); }
        });
      }
    };
    drawAll(internet);
    apply();
    note(traffic);
    renderTop();
    renderUse();
    if (hotId) highlight(hotId, true);
  };

  var note = function (traffic) {
    var p = root.querySelector("[data-net-note]");
    var any = data.nodes.some(hasRate);
    if (traffic && !any && words.noRates) { p.textContent = words.noRates; p.hidden = false; } else { p.hidden = true; }
  };

  // ---- moving around ----------------------------------------------------
  // However far it is dragged or zoomed, part of the tree stays in sight: an
  // outermost device never passes the opposite edge (less EDGE).
  var EDGE = 40;
  var hold = function () {
    var r = svg.getBoundingClientRect();
    if (!r.width || !r.height || !internet) return;
    var b = bounds();
    if (!b.every(isFinite)) return;
    var within = function (at, from, to, room) {
      return Math.max(EDGE - to * view.s, Math.min(room - EDGE - from * view.s, at));
    };
    view.x = within(view.x, b[0] + 90, b[1] - 90, r.width);
    view.y = within(view.y, b[2] + 60, b[3] - 130, r.height);
  };
  var apply = function () {
    hold();
    if (layer) layer.setAttribute("transform", "translate(" + view.x + "," + view.y + ") scale(" + view.s + ")");
    svg.style.setProperty("--net-inv", String(1 / view.s));
  };
  var bounds = function () {
    var a = Infinity, b = -Infinity, c = Infinity, d = -Infinity;
    var go = function (n) {
      a = Math.min(a, n.x); b = Math.max(b, n.x); c = Math.min(c, n.y); d = Math.max(d, n.y);
      viewKids(n).forEach(go);
    };
    go(internet);
    return [a - 90, b + 90, c - 60, d + 130];
  };
  // Names are about 15 px at a scale of 1. A wide network fitted whole
  // would shrink them to 8 px, so on a stage wide enough to read, the
  // opening view stops at READABLE (10 px names) and the rest is a drag away;
  // the Fit button and the 0 key still show everything. A phone's narrow
  // stage keeps the whole tree to pinch into (review: tiny labels).
  var READABLE = 0.7;
  var fit = function (all) {
    var r = svg.getBoundingClientRect();
    if (!r.width || !r.height) return;
    var b = bounds();
    var s = Math.min(r.width / (b[1] - b[0]), r.height / (b[3] - b[2]), 1.4);
    // Down to three quarters of READABLE the whole tree is shown (names stay near
    // 9 px and nothing is cut); only a much wider tree opens at READABLE,
    // centred on the middle of the tree so neither side is cut more than
    // the other, with the rest a drag away.
    if (all !== true && s < READABLE * 0.75 && r.width >= 600) {
      view.s = READABLE;
      view.x = r.width / 2 - ((b[0] + b[1]) / 2) * READABLE;
      view.y = 8 - b[2] * READABLE;
      apply();
      return;
    }
    view.s = s;
    view.x = (r.width - (b[1] - b[0]) * s) / 2 - b[0] * s;
    view.y = 8 - b[2] * s;
    apply();
  };
  var zoom = function (factor, cx, cy) {
    var r = svg.getBoundingClientRect(), x = cx - r.left, y = cy - r.top;
    var s = Math.min(3, Math.max(0.2, view.s * factor));
    factor = s / view.s;
    view.x = x - (x - view.x) * factor;
    view.y = y - (y - view.y) * factor;
    view.s = s;
    apply();
  };
  var pointers = {}, count = 0, moved = 0;
  svg.addEventListener("pointerdown", function (e) {
    if (e.target.closest && e.target.closest(".net-gnode, .net-fold")) return;
    pointers[e.pointerId] = [e.clientX, e.clientY];
    count++;
    moved = 0;
    svg.setPointerCapture(e.pointerId);
    svg.classList.add("net-dragging");
  });
  svg.addEventListener("pointermove", function (e) {
    var p = pointers[e.pointerId];
    if (!p) return;
    moved += Math.abs(e.clientX - p[0]) + Math.abs(e.clientY - p[1]);
    if (count === 1) {
      view.x += e.clientX - p[0];
      view.y += e.clientY - p[1];
      apply();
    } else if (count === 2) {
      var other;
      for (var id in pointers) if (Number(id) !== e.pointerId) other = pointers[id];
      var before = Math.hypot(p[0] - other[0], p[1] - other[1]);
      var after = Math.hypot(e.clientX - other[0], e.clientY - other[1]);
      if (before > 0) zoom(after / before, (e.clientX + other[0]) / 2, (e.clientY + other[1]) / 2);
    }
    pointers[e.pointerId] = [e.clientX, e.clientY];
  });
  var release = function (e) {
    if (pointers[e.pointerId]) { delete pointers[e.pointerId]; count--; }
    if (!count) svg.classList.remove("net-dragging");
  };
  svg.addEventListener("pointerup", release);
  svg.addEventListener("pointercancel", release);
  svg.addEventListener("wheel", function (e) {
    e.preventDefault();
    // By how far it was turned, as d3-zoom has it: a trackpad sends many small
    // steps, a mouse wheel few large ones, and a pinch comes with ctrlKey set.
    // With a limit for each, as Ctrl and a mouse wheel make a large one ten
    // times larger.
    var turned = -e.deltaY * (e.deltaMode === 1 ? 0.05 : e.deltaMode ? 1 : 0.002) * (e.ctrlKey ? 10 : 1);
    if (turned) zoom(Math.pow(2, Math.max(-0.5, Math.min(0.5, turned))), e.clientX, e.clientY);
  }, { passive: false });
  stage.setAttribute("tabindex", "0");
  // A device reached with the keyboard is brought into view.
  svg.addEventListener("focusin", function (e) {
    var one = e.target.closest && e.target.closest(".net-gnode, .net-fold");
    if (!one || !one.matches(":focus-visible")) return;
    var r = svg.getBoundingClientRect(), n = one.getBoundingClientRect();
    // How far it is past the near edge, or past the far one.
    var past = function (from, to, start, end) {
      return from < start + EDGE ? start + EDGE - from : Math.min(0, end - EDGE - to);
    };
    var dx = past(n.left, n.right, r.left, r.right), dy = past(n.top, n.bottom, r.top, r.bottom);
    if (dx || dy) { view.x += dx; view.y += dy; apply(); }
  });
  stage.addEventListener("keydown", function (e) {
    if (e.target !== stage) return;
    var r = svg.getBoundingClientRect(), cx = r.left + r.width / 2, cy = r.top + r.height / 2, step = 60;
    var used = true;
    if (e.key === "ArrowLeft") view.x += step;
    else if (e.key === "ArrowRight") view.x -= step;
    else if (e.key === "ArrowUp") view.y += step;
    else if (e.key === "ArrowDown") view.y -= step;
    else if (e.key === "+" || e.key === "=") zoom(1.25, cx, cy);
    else if (e.key === "-") zoom(1 / 1.25, cx, cy);
    else if (e.key === "0") fit(true);
    else used = false;
    if (used) { e.preventDefault(); apply(); }
  });
  root.querySelectorAll("[data-zoom]").forEach(function (b) {
    b.addEventListener("click", function () {
      var r = svg.getBoundingClientRect(), cx = r.left + r.width / 2, cy = r.top + r.height / 2;
      var how = b.getAttribute("data-zoom");
      if (how === "in") zoom(1.3, cx, cy); else if (how === "out") zoom(1 / 1.3, cx, cy); else fit(true);
    });
  });
  // A drag that ends over a device must not open it.
  svg.addEventListener("click", function (e) {
    if (moved > 6) { e.preventDefault(); e.stopPropagation(); moved = 0; }
  }, true);

  // ---- switches ---------------------------------------------------------
  var remembered = function (key, fallback) {
    try { var v = window.localStorage.getItem(key); return v === null ? fallback : v === "1"; } catch (e) { return fallback; }
  };
  var remember = function (key, on) {
    try { window.localStorage.setItem(key, on ? "1" : "0"); } catch (e) { /* private mode */ }
  };
  var traffic = root.querySelector("[data-net-traffic]");
  var motion = root.querySelector("[data-net-motion]");
  traffic.checked = remembered("net-traffic", true);
  motion.checked = remembered("net-motion", true);
  root.classList.toggle("net-still", !motion.checked);
  traffic.addEventListener("change", function () { remember("net-traffic", traffic.checked); draw(); });
  motion.addEventListener("change", function () {
    remember("net-motion", motion.checked);
    root.classList.toggle("net-still", !motion.checked);
  });


  // ---- who is using the internet -----------------------------------------
  var GEAR = { router: 1, "switch": 1, ap: 1 };
  var sparkSvg = root.querySelector("[data-net-spark]");
  if (sparkSvg) sparkSvg.setAttribute("viewBox", "0 0 120 32");
  var histSvg = root.querySelector("[data-net-hist-svg]");
  if (histSvg) histSvg.setAttribute("viewBox", "0 0 288 10");
  var hotId = null;
  var highlight = function (id, on) {
    hotId = on ? id : null;
    var chain = {};
    for (var n = byId[id]; on && n; n = n.parent && byId[n.parent]) chain[n.id] = true;
    svg.classList.toggle("net-spot", !!on);
    svg.querySelectorAll("path[data-to]").forEach(function (p) {
      p.classList.toggle("net-chain", !!on && !!chain[p.getAttribute("data-to")]);
    });
    svg.querySelectorAll(".net-gnode").forEach(function (g) {
      g.classList.toggle("net-hot", !!on && g.getAttribute("data-id") === id);
    });
  };
  var textEl = function (tag, cls, value) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    e.textContent = value;
    return e;
  };
  var renderTop = function () {
    var box = root.querySelector("[data-net-top]"), list = root.querySelector("[data-net-top-list]");
    if (!box || !list) return;
    if (!trafficOn()) { box.hidden = true; return; }
    var users = data.nodes.filter(function (n) {
      return !GEAR[n.kind] && n.online && (n.down || 0) + (n.up || 0) > 0;
    });
    users.sort(function (a, b) { return ((b.down || 0) + (b.up || 0)) - ((a.down || 0) + (a.up || 0)); });
    var total = users.reduce(function (sum, n) { return sum + (n.down || 0) + (n.up || 0); }, 0);
    while (list.firstChild) list.removeChild(list.firstChild);
    box.hidden = false;
    if (!users.length) {
      list.appendChild(textEl("li", "net-top-none", viewAt !== null ? words.none : words.nobody));
      return;
    }
    var topShare = Math.max(1, Math.round(100 * ((users[0].down || 0) + (users[0].up || 0)) / total));
    users.slice(0, 8).forEach(function (n) {
      var share = Math.round(100 * ((n.down || 0) + (n.up || 0)) / total);
      var li = document.createElement("li");
      var name = document.createElement("a");
      name.className = "net-top-name";
      name.href = n.href || "#";
      name.textContent = n.name;
      var bar = document.createElement("progress");
      bar.max = topShare; bar.value = share; bar.className = "net-top-bar";
      bar.setAttribute("aria-label", n.name);
      li.appendChild(name);
      li.appendChild(bar);
      li.appendChild(textEl("span", "net-dn", fill(words.down, size(n.down || 0))));
      li.appendChild(textEl("span", "net-up", fill(words.up, size(n.up || 0))));
      li.appendChild(textEl("span", "net-top-share", share + "%"));
      var on = function () { highlight(n.id, true); }, off = function () { highlight(n.id, false); };
      li.addEventListener("mouseenter", on); li.addEventListener("mouseleave", off);
      name.addEventListener("focus", on); name.addEventListener("blur", off);
      list.appendChild(li);
    });
  };

  // ---- the line to the world: its rate now and a little trail -------------
  var trail = [];
  var renderUse = function () {
    var card = root.querySelector("[data-net-use]");
    if (!card) return;
    var g = gateway;
    if (!trafficOn() || !g || !hasRate(g)) { card.hidden = true; return; }
    card.hidden = false;
    root.querySelector("[data-net-use-down]").textContent = fill(words.down, size(g.down || 0));
    root.querySelector("[data-net-use-up]").textContent = fill(words.up, size(g.up || 0));
    var spark = root.querySelector("[data-net-spark]");
    while (spark.firstChild) spark.removeChild(spark.firstChild);
    var points = (hist && hist.series ? hist.series.slice(-96) : []).concat(trail);
    if (points.length < 2) return;
    var top = 1;
    points.forEach(function (p) { top = Math.max(top, p[1], p[2]); });
    [[1, "net-spark-down"], [2, "net-spark-up"]].forEach(function (lane) {
      var d = points.map(function (p, i) {
        return (i ? "L" : "M") + (i * 120 / (points.length - 1)).toFixed(1) + "," + (30 - 28 * p[lane[0]] / top).toFixed(1);
      }).join("");
      el("path", { d: d, "class": lane[1] }, spark);
    });
  };

  // ---- history: the last day in one bar, and back in time ----------------
  var histUrl = root.getAttribute("data-history");
  var hist = null, viewAt = null;
  var histBox = root.querySelector("[data-net-hist]");
  var bar = root.querySelector("[data-net-hist-bar]");
  var barSvg = root.querySelector("[data-net-hist-svg]");
  var readout = root.querySelector("[data-net-hist-read]");
  var liveBtn = root.querySelector("[data-net-live]");
  var viewLabel = root.querySelector("[data-net-hist-view]");
  var SLOTS = 288;
  var when = function (t) {
    try { return new Date(t * 1000).toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }); }
    catch (e) { return String(t); }
  };
  var nameOf = function (id) { return byId[id] ? byId[id].name : id; };
  var eventWords = function (e) { return fill(e[2] ? words.came : words.went, nameOf(e[1])); };
  var renderHist = function () {
    if (!histBox) return;
    var count = root.querySelector("[data-net-hist-count]");
    if (!hist) { histBox.hidden = true; return; }
    histBox.hidden = false;
    if (!hist.days) {
      bar.hidden = true; count.textContent = "";
      readout.textContent = "";
      var a = document.createElement("a");
      a.href = root.getAttribute("data-settings") || "#";
      a.textContent = words.settings;
      readout.appendChild(document.createTextNode(words.historyOff + " "));
      readout.appendChild(a);
      return;
    }
    bar.hidden = !!chartBox;
    makeChart();
    count.textContent = fill(words.events, String(hist.events.length));
    while (barSvg.firstChild) barSvg.removeChild(barSvg.firstChild);
    var from = hist.to - 86400, step = hist.step || 300;
    var seen = {}, bad = {}, back = {};
    hist.series.forEach(function (p) { seen[Math.floor((p[0] - from) / step)] = true; });
    hist.events.forEach(function (e) { (e[2] ? back : bad)[Math.floor((e[0] - from) / step)] = true; });
    for (var i = 0; i < SLOTS; i++) {
      if (seen[i]) el("rect", { x: i, y: 0, width: 1.05, height: 10, "class": "net-h-ok" }, barSvg);
      else el("rect", { x: i, y: 3, width: 1.05, height: 4, "class": "net-h-gap" }, barSvg);
      if (bad[i]) el("rect", { x: i - 0.5, y: 0, width: 2, height: 10, "class": "net-h-warn" }, barSvg);
      else if (back[i]) el("rect", { x: i - 0.5, y: 0, width: 2, height: 10, "class": "net-h-back" }, barSvg);
    }
    if (viewAt !== null) {
      var at = Math.max(0, Math.min(SLOTS, (viewAt - from) / step));
      el("rect", { x: at - 1, y: -1, width: 2.4, height: 12, "class": "net-h-mark" }, barSvg);
    }
    if (!hist.series.length && !hist.events.length) readout.textContent = words.none;
    renderUse();
    if (chartBox && chartBox.chart && chartData) drawChart();
  };
  var timeAt = function (x) {
    var r = bar.getBoundingClientRect();
    var f = r.width ? Math.max(0, Math.min(1, (x - r.left) / r.width)) : 1;
    return (hist.to - 86400) + f * 86400;
  };
  var readAt = function (t) {
    var step = hist.step || 300, text = when(t);
    var near = hist.events.filter(function (e) { return Math.abs(e[0] - t) <= step; });
    if (near.length) text += ": " + near.slice(0, 3).map(eventWords).join(", ");
    readout.textContent = text;
    bar.setAttribute("aria-valuetext", text);
  };
  var asked = 0;
  var loadHistory = function (at) {
    if (!histUrl || !window.fetch) return Promise.resolve();
    // Only the newest question counts: a late answer to an older one (a scrub
    // the visitor has since left) is dropped.
    var mine = ++asked;
    return window.fetch(histUrl + (at ? "?at=" + Math.floor(at) + "&from=" + Math.floor(at - 600) : ""), { credentials: "same-origin", headers: { Accept: "application/json" } })
      .then(function (answer) { return answer.ok ? answer.json() : null; })
      .then(function (body) { if (body && mine === asked) { if (!at) hist = body; renderHist(); if (at && body.then) showThen(body.then, at); } })
      .catch(function () { /* the next look will do */ });
  };
  var keepLive = function () {
    data.nodes.forEach(function (n) { if (!n.was) n.was = { online: n.online, down: n.down, up: n.up }; });
  };
  var showThen = function (then, at) {
    keepLive();
    var away = {};
    (then.away || []).forEach(function (id) { away[id] = true; });
    data.nodes.forEach(function (n) {
      // Away only if the history says it was then, not because it is now.
      n.online = !away[n.id];
      var r = then.rates && then.rates[n.id];
      n.down = r ? r[0] : undefined; n.up = r ? r[1] : undefined;
    });
    viewAt = at;
    viewLabel.textContent = fill(words.viewing, when(at));
    viewLabel.hidden = false; liveBtn.hidden = false;
    draw(); renderHist();
  };
  var goLive = function () {
    data.nodes.forEach(function (n) {
      if (n.was) { n.online = n.was.online; n.down = n.was.down; n.up = n.was.up; n.was = null; }
    });
    viewAt = null; viewLabel.hidden = true; liveBtn.hidden = true;
    draw(); loadHistory();
  };
  var scrubTo = function (t) {
    if (!hist || !hist.days) return;
    if (t >= hist.to - 600) { if (viewAt !== null) goLive(); return; }
    loadHistory(t);
  };
  if (bar && liveBtn) {
    bar.addEventListener("mousemove", function (e) { if (hist && hist.days) readAt(timeAt(e.clientX)); });
    bar.addEventListener("click", function (e) { if (hist && hist.days) scrubTo(timeAt(e.clientX)); });
    bar.addEventListener("keydown", function (e) {
      if (!hist || !hist.days) return;
      var step = (hist.step || 300) * (e.shiftKey ? 12 : 1), t = viewAt === null ? hist.to : viewAt, to = null;
      if (e.key === "ArrowLeft" || e.key === "ArrowDown") to = t - step;
      else if (e.key === "ArrowRight" || e.key === "ArrowUp") to = t + step;
      else if (e.key === "Home") to = hist.to - 86400 + step;
      else if (e.key === "End") to = hist.to;
      if (to === null) return;
      e.preventDefault();
      to = Math.max(hist.to - 86400 + step, Math.min(hist.to, to));
      bar.setAttribute("aria-valuenow", String(Math.round(100 * (to - (hist.to - 86400)) / 86400)));
      readAt(to); scrubTo(to);
    });
    liveBtn.addEventListener("click", goLive);
  }

  // ---- the internet's history as a chart ------------------------------------
  // Download and upload as two lines over 1 hour, a day, a week or a month,
  // with latency and packet loss from a Status ping check when there is one:
  // amounts at the left, milliseconds at the right, a status strip under it
  // (online, slow or lossy, offline), a small summary panel beside it, and a
  // readout of the nearest reading under the pointer. Pressing the chart, or
  // the arrow keys on it, shows the map as it was then. A week or a month is
  // asked for in averaged buckets (with their peaks), so it stays a few
  // hundred points.
  var chartBox = root.querySelector("[data-net-chart]");
  var RANGES = [
    { key: "r1", span: 3600, bucket: 300 },
    { key: "r2", span: 86400, bucket: 300 },
    { key: "r3", span: 604800, bucket: 1800 },
    { key: "r4", span: 2592000, bucket: 7200 }
  ];
  var CW = 600, CH = 160, SLOW_MS = 150;
  var chartRange = 1, chartData = null, chartAsked = 0, chartMade = false;
  var showLat = true, showLoss = true;
  var cword = function (key, fallback) { return (chartBox && chartBox.getAttribute("data-" + key)) || fallback; };
  var chartWords = { avg: cword("avg", "{}"), peak: cword("peak", "{}") };
  var clock = function (t, span) {
    try {
      return span > 86400 * 2
        ? new Date(t * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric" })
        : new Date(t * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
    } catch (e) { return String(t); }
  };
  var ms = function (v) { return Math.round(v) + " ms"; };
  var niceTop = function (v) {
    // The next 1, 2 or 5 times a power of ten, so the top gridline is a round
    // amount and the lines use most of the height.
    var mag = Math.pow(10, Math.floor(Math.log(Math.max(v, 1)) / Math.LN10));
    var m = v / mag;
    return (m <= 1 ? 1 : m <= 2 ? 2 : m <= 5 ? 5 : 10) * mag;
  };
  var div = function (cls, parent, tag) {
    var e = document.createElement(tag || "div");
    e.className = cls;
    if (parent) parent.appendChild(e);
    return e;
  };
  var makeChart = function () {
    if (!chartBox || chartMade) return;
    chartMade = true;
    try { var r = parseInt(window.localStorage.getItem("net-range"), 10); if (r >= 0 && r < RANGES.length) chartRange = r; } catch (e) { /* private mode */ }
    var c = chartBox.chart = {};
    chartBox.hidden = false;
    var wrap = div("net-chart-wrap", chartBox);
    // The small summary beside the chart, like the router's own.
    // `net-inet-panel` is the one stable hook: everything the panel shows is
    // inside it, and nothing here looks at its parent, so the page can move
    // it (into a side menu, say) without touching this script.
    c.panel = div("net-chart-panel net-inet-panel", wrap, "aside");
    // The page's side panel takes it when there is one (UI overhaul N1);
    // the chart then has the whole width.
    var side = root.querySelector("[data-net-side-inet]");
    if (side) {
      side.appendChild(c.panel);
      wrap.classList.add("net-chart-wrap-alone");
    }
    c.panel.appendChild(textEl("h4", "net-chart-panel-title", cword("panel", "")));
    c.rows = div("net-chart-rows", c.panel, "dl");
    c.spark = document.createElementNS(NS, "svg");
    c.spark.setAttribute("class", "net-spark");
    c.spark.setAttribute("viewBox", "0 0 120 32");
    c.spark.setAttribute("preserveAspectRatio", "none");
    c.spark.setAttribute("aria-hidden", "true");
    c.panel.appendChild(c.spark);
    var main = c.main = div("net-chart-main", wrap);
    var head = div("net-chart-head", main);
    c.toggles = div("net-chart-toggles", head);
    [["lat", "latency", function () { return showLat; }, function (v) { showLat = v; }],
     ["loss", "loss", function () { return showLoss; }, function (v) { showLoss = v; }]].forEach(function (t) {
      var b = div("net-chart-toggle", c.toggles, "button");
      b.type = "button";
      div("net-swatch net-swatch-" + t[0], b, "span");
      b.appendChild(document.createTextNode(cword(t[1], t[1])));
      b.setAttribute("aria-pressed", t[2]() ? "true" : "false");
      b.addEventListener("click", function () {
        t[3](!t[2]());
        b.setAttribute("aria-pressed", t[2]() ? "true" : "false");
        drawChart();
      });
    });
    var seg = div("net-chart-seg", head);
    RANGES.forEach(function (rg, i) {
      var b = textEl("button", "net-chart-segbtn", cword(rg.key, rg.key));
      b.type = "button";
      b.setAttribute("aria-pressed", i === chartRange ? "true" : "false");
      b.addEventListener("click", function () {
        chartRange = i;
        try { window.localStorage.setItem("net-range", String(i)); } catch (e) { /* private mode */ }
        seg.querySelectorAll("button").forEach(function (x, j) { x.setAttribute("aria-pressed", j === i ? "true" : "false"); });
        loadChart();
      });
      seg.appendChild(b);
    });
    c.note = textEl("p", "net-chart-note", cword("no-latency", ""));
    c.note.hidden = true;
    main.appendChild(c.note);
    c.plot = div("net-chart-plot", main);
    c.plot.tabIndex = 0;
    c.plot.setAttribute("role", "slider");
    c.plot.setAttribute("aria-label", cword("label", ""));
    c.plot.setAttribute("aria-valuemin", "0");
    c.plot.setAttribute("aria-valuemax", "100");
    c.plot.setAttribute("aria-valuenow", "100");
    c.svg = document.createElementNS(NS, "svg");
    c.svg.setAttribute("class", "net-chart-svg");
    c.svg.setAttribute("viewBox", "0 0 " + CW + " " + CH);
    c.svg.setAttribute("preserveAspectRatio", "none");
    c.svg.setAttribute("aria-hidden", "true");
    c.plot.appendChild(c.svg);
    c.left = div("net-chart-axis net-chart-axis-l", c.plot);
    c.right = div("net-chart-axis net-chart-axis-r", c.plot);
    c.tip = div("net-chart-tip", c.plot);
    c.tip.hidden = true;
    c.ends = div("net-chart-ends", main);
    c.strip = document.createElementNS(NS, "svg");
    c.strip.setAttribute("class", "net-chart-strip");
    c.strip.setAttribute("viewBox", "0 0 " + CW + " 10");
    c.strip.setAttribute("preserveAspectRatio", "none");
    c.strip.setAttribute("aria-hidden", "true");
    main.appendChild(c.strip);
    var legend = div("net-chart-legend", main);
    [["ok", "ok"], ["slow", "slow"], ["off", "off"]].forEach(function (l) {
      var item = div("net-chart-key", legend, "span");
      div("net-chart-dot net-chart-dot-" + l[0], item, "span");
      item.appendChild(document.createTextNode(cword(l[1], l[1])));
    });
    c.plot.addEventListener("mousemove", function (e) { chartHover(e.clientX); });
    c.plot.addEventListener("mouseleave", function () {
      c.tip.hidden = true;
      var cur = c.svg.querySelector(".net-chart-cursor");
      if (cur) cur.setAttribute("opacity", "0");
    });
    c.plot.addEventListener("click", function (e) { var t = chartTime(e.clientX); if (t !== null) scrubTo(t); });
    c.plot.addEventListener("keydown", function (e) {
      var d = chartData;
      if (!d || !hist || !hist.days) return;
      var step = (RANGES[chartRange].bucket || 300) * (e.shiftKey ? 12 : 1), t = viewAt === null ? d.to : viewAt, to = null;
      if (e.key === "ArrowLeft" || e.key === "ArrowDown") to = t - step;
      else if (e.key === "ArrowRight" || e.key === "ArrowUp") to = t + step;
      else if (e.key === "Home") to = d.from + step;
      else if (e.key === "End") to = d.to;
      if (to === null) return;
      e.preventDefault();
      to = Math.max(d.from + step, Math.min(d.to, to));
      c.plot.setAttribute("aria-valuetext", when(to));
      c.plot.setAttribute("aria-valuenow", String(Math.round(100 * (to - d.from) / Math.max(1, d.to - d.from))));
      readAt(to); scrubTo(to);
    });
    loadChart();
  };
  var chartX = function (t) { return CW * (t - chartData.from) / Math.max(1, chartData.to - chartData.from); };
  var chartTime = function (clientX) {
    var c = chartBox.chart, d = chartData;
    if (!c || !d) return null;
    var r = c.plot.getBoundingClientRect();
    if (!r.width) return null;
    return d.from + Math.max(0, Math.min(1, (clientX - r.left) / r.width)) * (d.to - d.from);
  };
  // The summary beside the chart: now, and over the chosen time.
  var fillPanel = function () {
    var c = chartBox && chartBox.chart, d = chartData;
    if (!c) return;
    while (c.rows.firstChild) c.rows.removeChild(c.rows.firstChild);
    while (c.spark.firstChild) c.spark.removeChild(c.spark.firstChild);
    // The last stretch of readings, as a little picture under the rows.
    var recent = d ? d.series.slice(-96) : [];
    if (recent.length > 1) {
      var sTop = 1;
      recent.forEach(function (p) { sTop = Math.max(sTop, p[1], p[2]); });
      [[1, "net-spark-down"], [2, "net-spark-up"]].forEach(function (lane) {
        var path = recent.map(function (p, i) {
          return (i ? "L" : "M") + (i * 120 / (recent.length - 1)).toFixed(1) + "," + (30 - 28 * p[lane[0]] / sTop).toFixed(1);
        }).join("");
        el("path", { d: path, "class": lane[1] }, c.spark);
      });
    }
    var row = function (label) {
      var wrapRow = div("net-chart-row", c.rows);
      wrapRow.appendChild(textEl("dt", "", label));
      return wrapRow.appendChild(document.createElement("dd"));
    };
    if (gateway && hasRate(gateway)) {
      var dd = row(cword("through", ""));
      dd.appendChild(textEl("span", "net-dn", fill(words.down, size(gateway.down || 0))));
      dd.appendChild(textEl("span", "net-up", fill(words.up, size(gateway.up || 0))));
    }
    var lat = d && d.latency;
    if (lat && lat.points.length) {
      var avgs = lat.points.filter(function (p) { return p[1] !== null; });
      var mean = avgs.length ? avgs.reduce(function (s, p) { return s + p[1]; }, 0) / avgs.length : null;
      var peak = lat.points.reduce(function (m, p) { return p[2] !== null ? Math.max(m, p[2]) : m; }, 0);
      var lossMean = lat.points.reduce(function (s, p) { return s + p[3]; }, 0) / lat.points.length;
      var l = row(fill(cword("latency-to", "{}"), lat.host));
      l.textContent = mean === null ? "–" : fill(chartWords.avg, ms(mean)) + " · " + fill(chartWords.peak, ms(peak));
      row(cword("loss", "")).textContent = fill(cword("percent", "{}"), String(Math.round(lossMean)));
    }
  };
  var drawChart = function () {
    var c = chartBox.chart, d = chartData;
    if (!c || !d) return;
    [c.svg, c.strip, c.left, c.right, c.ends].forEach(function (n) { while (n.firstChild) n.removeChild(n.firstChild); });
    var pts = d.series, top = 1, lat = d.latency && d.latency.points.length ? d.latency : null;
    c.toggles.hidden = !lat;
    c.main.classList.toggle("net-chart-dual", !!(lat && showLat));
    c.note.hidden = !!lat || !pts.length;
    pts.forEach(function (p) { top = Math.max(top, p[3] !== undefined ? p[3] : p[1], p[4] !== undefined ? p[4] : p[2]); });
    top = niceTop(top);
    var y = function (v) { return CH - 4 - (CH - 12) * v / top; };
    var span = d.to - d.from, slot = RANGES[chartRange].bucket || d.step || 300;
    var latTop = 1;
    if (lat) lat.points.forEach(function (p) { latTop = Math.max(latTop, p[2] || 0); });
    latTop = niceTop(latTop);
    [0, 0.5, 1].forEach(function (f) {
      el("line", { "class": "net-chart-grid", x1: 0, x2: CW, y1: y(top * f), y2: y(top * f) }, c.svg);
      var lab = textEl("span", "net-chart-ylab", size(top * f));
      lab.style.insetBlockStart = (100 * y(top * f) / CH) + "%";
      c.left.appendChild(lab);
      if (lat && showLat) {
        var rl = textEl("span", "net-chart-ylab", ms(latTop * f));
        rl.style.insetBlockStart = (100 * y(top * f) / CH) + "%";
        c.right.appendChild(rl);
      }
    });
    [0, 0.25, 0.5, 0.75, 1].forEach(function (f) {
      c.ends.appendChild(textEl("span", "", clock(d.from + f * span, span)));
    });
    var gap = slot * 2.5;
    var line = function (value, cls, scale) {
      var dd = "", prev = null;
      pts.forEach(function (p) {
        var v = value(p);
        if (v === null) { prev = null; return; }
        dd += (prev === null || p[0] - prev > gap ? "M" : "L") + chartX(p[0]).toFixed(1) + "," + scale(v).toFixed(1);
        prev = p[0];
      });
      if (dd) el("path", { "class": cls, d: dd, fill: "none" }, c.svg);
    };
    // Packet loss first (bars at the bottom), so the lines draw over it.
    if (lat && showLoss) {
      lat.points.forEach(function (p) {
        if (!p[3]) return;
        var h = Math.max(3, (CH - 12) * 0.4 * Math.min(100, p[3]) / 100);
        el("rect", { "class": "net-chart-loss", x: chartX(p[0]), width: Math.max(2, CW * slot / span), y: CH - 4 - h, height: h }, c.svg);
      });
    }
    line(function (p) { return p[1]; }, "net-chart-line net-chart-down", y);
    line(function (p) { return p[2]; }, "net-chart-line net-chart-up", y);
    if (lat && showLat) {
      var yl = function (v) { return CH - 4 - (CH - 12) * v / latTop; };
      var dd = "", prev = null;
      lat.points.forEach(function (p) {
        if (p[1] === null) { prev = null; return; }
        dd += (prev === null || p[0] - prev > gap ? "M" : "L") + chartX(p[0]).toFixed(1) + "," + yl(p[1]).toFixed(1);
        prev = p[0];
      });
      if (dd) el("path", { "class": "net-chart-line net-chart-lat", d: dd, fill: "none" }, c.svg);
    }
    if (viewAt !== null && viewAt >= d.from && viewAt <= d.to) {
      el("line", { "class": "net-chart-mark", x1: chartX(viewAt), x2: chartX(viewAt), y1: 0, y2: CH }, c.svg);
    }
    el("line", { "class": "net-chart-cursor", x1: 0, x2: 0, y1: 0, y2: CH, opacity: 0 }, c.svg);
    // The strip: each slot online, slow or lossy, or offline (no reading
    // after the first one).
    var seen = {}, first = null, bad = {};
    pts.forEach(function (p) { var s = Math.floor(p[0] / slot) * slot; seen[s] = true; if (first === null || s < first) first = s; });
    if (lat) lat.points.forEach(function (p) { if (p[3] > 0 || (p[1] !== null && p[1] > SLOW_MS)) bad[p[0]] = true; });
    if (first !== null) {
      for (var s = Math.floor(d.from / slot) * slot; s <= d.to; s += slot) {
        if (s < first) continue;
        var x0 = Math.max(0, chartX(s)), x1 = Math.min(CW, chartX(s + slot));
        var kind = !seen[s] ? "off" : bad[s] ? "slow" : "ok";
        el("rect", { "class": "net-chart-seg-" + kind, x: x0, y: 0, width: Math.max(0.6, x1 - x0 + 0.3), height: 10 }, c.strip);
      }
    }
    fillPanel();
  };
  var chartHover = function (clientX) {
    var c = chartBox.chart, d = chartData;
    var t = chartTime(clientX);
    if (!c || !d || t === null || !d.series.length) return;
    var r = c.plot.getBoundingClientRect(), best = null;
    d.series.forEach(function (p) { if (best === null || Math.abs(p[0] - t) < Math.abs(best[0] - t)) best = p; });
    var slot = RANGES[chartRange].bucket || d.step || 300;
    if (!best || Math.abs(best[0] - t) > slot * 1.5) { c.tip.hidden = true; return; }
    var cur = c.svg.querySelector(".net-chart-cursor");
    if (cur) { cur.setAttribute("x1", chartX(best[0])); cur.setAttribute("x2", chartX(best[0])); cur.setAttribute("opacity", "1"); }
    while (c.tip.firstChild) c.tip.removeChild(c.tip.firstChild);
    c.tip.appendChild(textEl("strong", "", when(best[0])));
    var row = function (cls, label, sub) {
      var p = document.createElement("div");
      p.appendChild(textEl("span", cls, label));
      if (sub) p.appendChild(textEl("span", "net-chart-sub", sub));
      c.tip.appendChild(p);
    };
    var both = function (now, peak) { return peak === undefined ? "" : fill(chartWords.avg, size(now)) + " · " + fill(chartWords.peak, size(peak)); };
    row("net-dn", fill(words.down, size(best[1])), both(best[1], best[3]));
    row("net-up", fill(words.up, size(best[2])), both(best[2], best[4]));
    var lp = d.latency && d.latency.points.filter(function (p) { return p[0] === Math.floor(best[0] / slot) * slot; })[0];
    if (lp && lp[1] !== null) row("net-lat", cword("latency", ""), fill(chartWords.avg, ms(lp[1])) + " · " + fill(chartWords.peak, ms(lp[2] || lp[1])));
    if (lp) row("net-loss", cword("loss", ""), fill(cword("percent", "{}"), String(lp[3])));
    c.tip.hidden = false;
    var x = (chartX(best[0]) / CW) * r.width;
    c.tip.style.insetInlineStart = Math.max(0, Math.min(r.width - c.tip.offsetWidth, x - c.tip.offsetWidth / 2)) + "px";
    if (hist && hist.days) readAt(best[0]);
  };
  var loadChart = function () {
    if (!chartBox || !chartBox.chart || !histUrl || !window.fetch) return;
    var rg = RANGES[chartRange], mine = ++chartAsked, to = Math.floor(Date.now() / 1000);
    window.fetch(histUrl + "?from=" + (to - rg.span) + "&to=" + to + "&bucket=" + rg.bucket, { credentials: "same-origin", headers: { Accept: "application/json" } })
      .then(function (answer) { return answer.ok ? answer.json() : null; })
      .then(function (body) { if (body && body.days && mine === chartAsked) { chartData = body; drawChart(); } })
      .catch(function () { /* the next look will do */ });
  };

  // ---- go ---------------------------------------------------------------
  root.hidden = false;
  var list = document.querySelector("details.net-list-view");
  if (list) list.open = false;
  draw();
  fit();
  loadHistory();
  window.setInterval(function () { if (viewAt === null && !document.hidden) { loadHistory(); loadChart(); } }, 300000);
  if (window.ResizeObserver) {
    var last = stage.clientWidth;
    new window.ResizeObserver(function () {
      if (stage.clientWidth !== last) { last = stage.clientWidth; fit(); }
    }).observe(stage);
  }
  // Live numbers: while the traffic switch is on and this page is showing,
  // ask the server every few seconds what each device is moving now. A
  // failed or slow answer is skipped; the next one catches up. Never more
  // than one question at a time.
  var liveUrl = root.getAttribute("data-live");
  var asking = false;
  var ask = function () {
    if (!liveUrl || asking || viewAt !== null || !traffic.checked || document.hidden || !window.fetch) return;
    asking = true;
    window.fetch(liveUrl, { credentials: "same-origin", headers: { Accept: "application/json" } })
      .then(function (answer) { return answer.ok ? answer.json() : null; })
      .then(function (body) { if (body && body.rates) window.netGraph.setRates(body.rates); })
      .catch(function () { /* the next one will do */ })
      .then(function () { asking = false; });
  };
  window.setInterval(ask, 5000);
  traffic.addEventListener("change", ask);
  document.addEventListener("visibilitychange", ask);
  ask();
  window.netGraph = {
    setRates: function (rates) {
      if (viewAt !== null) return;
      var changed = false;
      for (var id in rates) {
        var n = byId[id];
        if (!n || !rates[id] || typeof rates[id][0] !== "number" || typeof rates[id][1] !== "number") continue;
        if (n.down !== rates[id][0] || n.up !== rates[id][1]) changed = true;
        n.down = rates[id][0]; n.up = rates[id][1];
      }
      if (!changed) return;
      if (gateway && hasRate(gateway)) { trail.push([0, gateway.down || 0, gateway.up || 0]); if (trail.length > 40) trail.shift(); }
      if (chartBox && chartBox.chart && chartData) fillPanel();
      // Drawing again replaces every shape, so a keyboard user keeps their
      // place: find what had focus and give it back.
      var had = document.activeElement && document.activeElement.getAttribute
        ? document.activeElement.getAttribute("data-id") : null;
      draw();
      if (had) {
        var again = svg.querySelector('[data-id="' + had.replace(/["\\]/g, "") + '"]');
        if (again && again.focus) again.focus({ preventScroll: true });
      }
    }
  };
})();
