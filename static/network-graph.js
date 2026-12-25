// The Network page's drawn map (Network plan, 2026-12-12): the internet at
// the top, then the router, switches and access points, and each device
// under the one it hangs from, as a tree that grows downward. Laid out here
// so a branch can fold; the page's list is the map without this script.
//
// Devices come from a JSON block the server writes (never HTML), and every
// piece of text goes in with textContent, so a device named "<b>" is just
// text. Moving around works with the mouse (drag; the wheel scrolls the page,
// it does not zoom), touch (drag, pinch), the Zoom buttons and the keyboard
// (arrow keys, + and -, 0 to fit). A click on a device grows its box into a
// tall card with all that is known about it; the card's "Open details" is the
// device's real link, which the page's side-panel script opens (middle and
// ctrl clicks go to the page).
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
    noReading: root.getAttribute("data-no-reading") || "no reading",
    internet: root.getAttribute("data-internet") || "Internet",
    noRates: root.getAttribute("data-no-rates") || "",
    events: root.getAttribute("data-events") || "{} events",
    went: root.getAttribute("data-went") || "{} went away",
    came: root.getAttribute("data-came") || "{} came back",
    historyOff: root.getAttribute("data-off") || "",
    none: root.getAttribute("data-none") || "",
    viewing: root.getAttribute("data-viewing") || "{}",
    nobody: root.getAttribute("data-nobody") || "",
    settings: root.getAttribute("data-settings-word") || "",
    via: root.getAttribute("data-via") || "{}",
    openDetails: root.getAttribute("data-open-details") || "Open details",
    escHint: root.getAttribute("data-esc-hint") || "Esc"
  };
  var cardWords = {};
  try { cardWords = JSON.parse(root.getAttribute("data-card") || "{}"); } catch (e) { cardWords = {}; }
  var kinds = {};
  try { kinds = JSON.parse(root.getAttribute("data-kinds") || "{}"); } catch (e) { kinds = {}; }
  // The device whose card is open. It lives here, outside draw(), because the
  // map is drawn again for every rate refresh, fold and scrub.
  var selectedId = null;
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
  data.nodes.forEach(function (n) {
    n.kids = []; byId[n.id] = n;
    n.trail = typeof n.down === "number" || typeof n.up === "number" ? [[n.down || 0, n.up || 0]] : [];
  });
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
  // An address says which device it is at its end, a name at its start.
  var leafName = function (name) {
    if (name.length <= 15) return name;
    return /^[0-9a-f]{0,4}(:[0-9a-f]{0,4}){3,}$/i.test(name) ? "…" + name.slice(-8) : name.slice(0, 14) + "…";
  };
  var clip = function (name) { return name.length > 32 ? name.slice(0, 31) + "…" : name; };
  var hasRate = function (n) { return typeof n.down === "number" || typeof n.up === "number"; };
  var rateOf = function (n) {
    if (n === internet) n = gateway || n;
    return [n.down || 0, n.up || 0];
  };
  var trafficOn = function () { return !!root.querySelector("[data-net-traffic]").checked; };

  var route = function (n, k, o) {
    // The cable from n down to k, shifted by o so two lanes run side by side.
    if (rings) {
      var dx = k.x - n.x, dy = k.y - n.y, len = Math.sqrt(dx * dx + dy * dy) || 1;
      var ux = dx / len, uy = dy / len, px = -uy * o, py = ux * o, cut = Math.min(28, len / 3);
      return "M" + (n.x + ux * cut + px) + "," + (n.y + uy * cut + py) + "L" + (k.x - ux * cut + px) + "," + (k.y - uy * cut + py);
    }
    if (compact && typeof k.spine === "number") {
      var top = n.y + 76, across = n.y + 112, row = k.y - HALF - 8, end = k.y - HALF - 2;
      var way = [[n.x, top], [n.x, across], [k.spine, across], [k.spine, row], [k.x, row], [k.x, end]];
      return way.map(function (p, i) { return (i ? "L" : "M") + (p[0] + o) + "," + (p[1] + (i === 0 || i === way.length - 1 ? 0 : o)); }).join("");
    }
    if (compact) {
      var t0 = n.y + 76, mid = n.y + 112, t1 = k.y - HALF - 6;
      var q = [[n.x, t0], [n.x, mid], [k.x, mid], [k.x, t1]];
      return q.map(function (p, i) { return (i ? "L" : "M") + (p[0] + o) + "," + (p[1] + (i === 0 || i === q.length - 1 ? 0 : o)); }).join("");
    }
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

  // ---- the card a click opens -------------------------------------------
  // The device's own box grows into a tall card holding all that is known
  // about it. The card is HTML over the drawing, in screen pixels, so its
  // words keep their size at any zoom, and it outlives each redraw.
  var CARD_W = 322, CARD_H = 456, CARD_EDGE = 14, GROW = 360;
  var card = null;
  var calm = function () {
    return !!(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  };
  var part = function (body, cls) {
    var p = textEl("div", "net-tall-part" + (cls ? " " + cls : ""));
    body.appendChild(p);
    return p;
  };
  var row = function (list, label, value, cls) {
    if (value === null || value === undefined || value === "") return;
    list.appendChild(textEl("dt", "", label));
    list.appendChild(textEl("dd", cls || "", String(value)));
  };
  var rows = function (body) { return part(body).appendChild(textEl("dl", "net-tall-rows")); };
  // Down and up since the page was opened, or a dashed line until there are
  // two readings (and while the map shows the past).
  var spark = function (n) {
    var W = 286, H = 30;
    var art = document.createElementNS(NS, "svg");
    art.setAttribute("class", "net-tall-spark");
    art.setAttribute("viewBox", "0 0 " + W + " " + H);
    art.setAttribute("aria-hidden", "true");
    var seen = viewAt === null && n.online ? (n.trail || []) : [];
    if (seen.length < 2) {
      el("path", { d: "M0," + H / 2 + "H" + W, "class": "net-tall-flat" }, art);
      return art;
    }
    var high = 1;
    seen.forEach(function (at) { high = Math.max(high, at[0], at[1]); });
    [[0, "net-spark-down"], [1, "net-spark-up"]].forEach(function (lane) {
      var d = seen.map(function (at, i) {
        return (i ? "L" : "M") + (i * W / (seen.length - 1)).toFixed(1) + "," + (H - 2 - (H - 4) * at[lane[0]] / high).toFixed(1);
      }).join("");
      el("path", { d: d, "class": lane[1] }, art);
    });
    return art;
  };
  var cardBody = function (n) {
    var w = cardWords, f = n.facts || {};
    var body = textEl("div", "net-tall-body");
    var head = part(body, "net-tall-head");
    var names = head.appendChild(textEl("div", ""));
    names.appendChild(textEl("p", "net-tall-name", n.name));
    names.appendChild(textEl("p", "net-tall-kind", [kinds[n.kind] || w.unknown, [n.maker, n.model].filter(Boolean).join(" ")].filter(Boolean).join(" · ")));
    var here = n.online && !n.unknown;
    head.appendChild(textEl("p", "net-tall-state" + (here ? "" : " net-tall-away"), n.unknown ? words.noReading : n.online ? w.online : w.offline));

    var who = rows(body), ips = n.ips || [];
    ips.forEach(function (ip, i) { row(who, i ? "" : ips.length > 1 ? w.addresses : w.address, ip, "net-tall-mono"); });
    row(who, w.host, n.host);
    row(who, w.mac, n.id, "net-tall-mono");

    var on = rows(body);
    var up = n.parent && byId[n.parent] ? byId[n.parent].name : words.internet;
    row(on, w.via, n.port ? up + ", " + fill(w.port, n.port) : up);
    row(on, w.link, n.wifi ? [w.wifi, n.ssid].filter(Boolean).join(" · ") : w.wired);
    if (typeof n.signal === "number") row(on, w.signal, fill(w.dbm, n.signal));
    if (n.vlan) row(on, w.vlan, n.network ? n.vlan + " (" + n.network + ")" : n.vlan);
    else row(on, w.network, n.network);
    row(on, w.firmware, n.firmware);
    if (typeof n.experience === "number") row(on, w.experience, n.experience + " %");
    if (typeof n.clients === "number") row(on, w.clients, n.clients);

    var moving = part(body);
    var line = moving.appendChild(textEl("p", "net-tall-now"));
    line.appendChild(textEl("span", "net-tall-label", w.traffic));
    if (here && hasRate(n)) {
      line.appendChild(textEl("span", "net-tall-down", fill(words.down, size(n.down || 0))));
      line.appendChild(textEl("span", "net-tall-up", fill(words.up, size(n.up || 0))));
    } else {
      line.appendChild(textEl("span", "net-tall-none", here ? w.unread : "—"));
    }
    moving.appendChild(spark(n));

    var seen = rows(body);
    row(seen, w.first, f.first);
    row(seen, w.last, f.last || (n.online ? w.now : null));
    row(seen, n.wifi ? w.connected : w.up, f.up);

    var open = part(body);
    open.appendChild(textEl("p", "net-tall-label", w.ports));
    var chips = open.appendChild(textEl("p", "net-tall-ports"));
    if (f.ports && f.ports.length) {
      f.ports.forEach(function (one) { chips.appendChild(textEl("span", "net-tall-port", (one[0] + " " + one[1]).trim())); });
    } else {
      chips.textContent = w.none;
    }
    var foot = open.appendChild(textEl("p", "net-tall-foot"));
    var go = foot.appendChild(textEl("a", "net-tall-open", words.openDetails));
    if (n.href) go.setAttribute("href", n.href);
    foot.appendChild(textEl("span", "net-tall-hint", words.escHint));
    return body;
  };
  // Puts what `to` says into `from`, changing only what differs, so focus and
  // a selection in the card outlast the five-second refresh.
  var patch = function (from, to) {
    if (from.nodeType === 3 && to.nodeType === 3) {
      if (from.nodeValue !== to.nodeValue) from.nodeValue = to.nodeValue;
      return;
    }
    if (from.nodeName !== to.nodeName || from.childNodes.length !== to.childNodes.length) {
      from.parentNode.replaceChild(to, from);
      return;
    }
    Array.prototype.forEach.call(to.attributes || [], function (a) {
      if (from.getAttribute(a.name) !== a.value) from.setAttribute(a.name, a.value);
    });
    Array.prototype.slice.call(to.childNodes).forEach(function (child, i) { patch(from.childNodes[i], child); });
  };
  // Where the open card sits: about the middle of its device, slid inward to
  // stay on the map.
  var openRect = function (n) {
    var w = Math.min(CARD_W, stage.clientWidth - 16);
    card.body.style.width = (w - 2) + "px";
    var h = Math.min(stage.clientHeight - 16, Math.max(CARD_H, card.body.offsetHeight + 2));
    var inside = function (at, side, room) { return Math.max(CARD_EDGE, Math.min(room - side - CARD_EDGE, at)); };
    return [inside(view.x + n.x * view.s - w / 2, w, stage.clientWidth),
      inside(view.y + n.y * view.s - h / 2, h, stage.clientHeight), w, h];
  };
  var box = function (r) { return { left: r[0] + "px", top: r[1] + "px", width: r[2] + "px", height: r[3] + "px" }; };
  var placeCard = function () {
    var n = card && byId[card.id];
    if (!n) return;
    var at = box(openRect(n));
    for (var key in at) card.el.style[key] = at[key];
  };
  // The box grows from the device's tile (or shrinks back into it) and the
  // icon rides between the tile's middle and the card's corner.
  var grow = function (n, c, to, back) {
    var side = TILE * view.s;
    var tile = [view.x + n.x * view.s - side / 2, view.y + n.y * view.s - side / 2, side, side];
    var frames = [box(tile), box(to)];
    var icon = c.icon, at = icon.offsetWidth / 2;
    var ride = [{ transform: "translate(" + (side / 2 - icon.offsetLeft - at) + "px," + (side / 2 - icon.offsetTop - at) + "px) scale(" + (side * 0.6 / icon.offsetWidth) + ")" }, { transform: "none" }];
    var how = { duration: GROW, easing: "cubic-bezier(.65,0,.35,1)", fill: back ? "forwards" : "none" };
    if (back) { frames.reverse(); ride.reverse(); }
    icon.animate(ride, how);
    return c.el.animate(frames, how);
  };
  var dropCard = function () {
    if (!card) return;
    var c = card, n = byId[c.id];
    var drawn = !!svg.querySelector('[data-id="' + String(c.id).replace(/["\\]/g, "") + '"]');
    if (calm() || !c.el.animate || !n || !drawn) { card = null; c.el.remove(); return; }
    var to = openRect(n);
    card = null;
    c.el.classList.remove("net-tall-new");
    c.el.classList.add("net-tall-closing");
    var shrink = grow(n, c, to, true);
    shrink.onfinish = shrink.oncancel = function () { c.el.remove(); };
  };
  var showCard = function (n) {
    if (card && card.id !== n.id) dropCard();
    var body = cardBody(n);
    if (card) {
      var had = card.el.contains(document.activeElement);
      patch(card.body, body);
      card.body = card.el.lastChild;
      placeCard();
      var link = card.el.querySelector("a");
      if (had && link && !card.el.contains(document.activeElement)) link.focus({ preventScroll: true });
      return;
    }
    var shell = textEl("div", "net-tall net-k-" + n.kind);
    shell.setAttribute("role", "group");
    shell.setAttribute("aria-label", n.name);
    var icon = shell.appendChild(textEl("div", "net-tall-icon"));
    var art = el("svg", { viewBox: "0 0 24 24", "aria-hidden": "true" }, icon);
    el("path", { d: GLYPH[n.kind] || GLYPH.unknown }, art);
    shell.appendChild(body);
    // A second click closes it, except on its link or at the end of a drag
    // that selected some of its words.
    shell.addEventListener("click", function (e) {
      if (e.target.closest("a") || String(window.getSelection())) return;
      pick(n.id);
    });
    stage.insertBefore(shell, svg.nextSibling);
    card = { el: shell, body: body, icon: icon, id: n.id };
    placeCard();
    // A map scrolled partly away must not hide part of the card.
    var intoView = function () {
      if (shell.isConnected) shell.scrollIntoView({ block: "nearest", inline: "nearest", behavior: calm() ? "auto" : "smooth" });
    };
    if (!calm() && shell.animate) {
      shell.classList.add("net-tall-new");
      grow(n, card, openRect(n), false).onfinish = intoView;
      window.setTimeout(function () { shell.classList.remove("net-tall-new"); }, GROW + 200);
    } else {
      intoView();
    }
  };

  // ---- rings around the router, and the stacked tree (#591) --------------
  var rings = root.getAttribute("data-layout") === "rings";
  // Compact drawing, for both: only a name under a device, larger, and no
  // two boxes on the same place.
  var CW = 150, CH = 72, compact = false, ringLines = [];
  var isGear = function (n) { return viewKids(n).length > 0 || n.kids.length > 0; };
  var placeRings = function () {
    var centre = gateway || internet;
    var box = svg.getBoundingClientRect();
    var aspect = Math.max(1, Math.min(2.4, (box.width || 1600) / (box.height || 824)));
    // The ellipse's perimeter, so equal shares of it are equal lengths.
    var T = 1440, len = [0], start = -Math.PI / 2;
    for (var i = 1; i <= T; i++) {
      var p = start + (i - 1) / T * 2 * Math.PI, q = start + i / T * 2 * Math.PI;
      len.push(len[i - 1] + Math.hypot(aspect * (Math.cos(q) - Math.cos(p)), Math.sin(q) - Math.sin(p)));
    }
    var angle = function (share) {
      var want = share * len[T], lo = 0, hi = T;
      while (lo < hi) { var mid = (lo + hi) >> 1; if (len[mid] < want) lo = mid + 1; else hi = mid; }
      return start + lo / T * 2 * Math.PI;
    };
    var placed = [];
    // Whatever hangs from the internet beside the router (devices nobody can
    // place, a second router) is set around it with the router's own.
    var under = function (n) {
      if (n !== centre || centre === internet) return viewKids(n);
      return viewKids(centre).concat(viewKids(internet).filter(function (k) { return k !== centre; }));
    };
    var free = function (x, y, w, h) {
      return placed.every(function (o) { return Math.abs(o[0] - x) >= (o[2] + w) / 2 || Math.abs(o[1] - y) >= (o[3] + h) / 2; });
    };
    var put = function (n, x, y, w, h) { n.x = x; n.y = y; n.grid = false; placed.push([x, y, w, h]); };
    put(centre, 0, 0, 190, 130);
    if (centre !== internet) put(internet, 0, -115, 150, 90);
    // Every piece of gear gets a wedge, its own children's wedges beside it.
    var wedges = [];
    var walk = function (n, depth) {
      // Folded gear has nothing under it on show, but still needs gear's room.
      var leaves = under(n).filter(function (k) { return !isGear(k); });
      var gear = under(n).filter(isGear);
      wedges.push({ node: n, depth: depth, leaves: leaves });
      gear.forEach(function (k) { walk(k, depth + 1); });
    };
    walk(centre, 0);
    var total = wedges.reduce(function (sum, w) { return sum + w.leaves.length + 3; }, 0);
    // The top is left to the internet, so no line from the router runs
    // through its box.
    var gap = centre === internet ? 0 : 0.045;
    var at = gap, R1 = 230;
    wedges.forEach(function (w) {
      w.from = at; at += (w.leaves.length + 3) / total * (1 - 2 * gap); w.to = at;
    });
    wedges.forEach(function (w) {
      if (w.node === centre) return;
      var a = angle((w.from + w.to) / 2), r = R1 + (w.depth - 1) * 90;
      while (!free(r * aspect * Math.cos(a), r * Math.sin(a), 230, 122)) r += 20;
      put(w.node, r * aspect * Math.cos(a), r * Math.sin(a), 230, 122);
    });
    ringLines = [];
    var used = {};
    wedges.forEach(function (w) {
      var i = 0, ring = 0;
      while (i < w.leaves.length && ring < 60) {
        var r = R1 + 120 + ring * (CH + 14);
        for (var share = w.from; share < w.to && i < w.leaves.length; share += 0.0008) {
          var a = angle(share), x = r * aspect * Math.cos(a), y = r * Math.sin(a);
          if (free(x, y, CW, CH)) { put(w.leaves[i++], x, y, CW, CH); used[ring] = r; }
        }
        ring++;
      }
    });
    ringLines = Object.keys(used).map(function (k) { return [used[k] * aspect, used[k]]; });
  };

  // ---- the tree, stacked so it fits the screen ----------------------------
  var LEVEL = 150;
  var placeStacked = function () {
    var box = svg.getBoundingClientRect();
    var W = Math.max(400, (box.width || 1600) - 72), H = Math.max(300, (box.height || 824) - 40);
    var tryRows = function (rows) {
      var size = function (n) {
        var kids = viewKids(n);
        n.leaves = kids.filter(function (k) { return !isGear(k); });
        n.gear = kids.filter(isGear);
        n.gear.forEach(size);
        n.cols = n.leaves.length ? Math.ceil(n.leaves.length / rows) : 0;
        n.gw = n.cols ? n.cols * CW + 24 : 0;
        n.tw = Math.max(230, n.gw + n.gear.reduce(function (sum, k) { return sum + k.tw; }, 0));
        var down = n.cols ? Math.ceil(n.leaves.length / n.cols) * CH + 30 : 0;
        n.th = LEVEL + Math.max(down, n.gear.reduce(function (most, k) { return Math.max(most, k.th); }, 0));
      };
      size(internet);
      return Math.min(W / internet.tw, H / internet.th);
    };
    var best = 1, most = 0;
    for (var rows = 2; rows <= 40; rows++) {
      var s = tryRows(rows);
      if (s > most + 0.001) { most = s; best = rows; }
    }
    tryRows(best);
    var put = function (n, x0, y) {
      n.y = y; n.x = x0 + n.tw / 2; n.grid = false; n.spine = null;
      var inner = n.gw + n.gear.reduce(function (sum, k) { return sum + k.tw; }, 0);
      var x = x0 + (n.tw - inner) / 2;
      var mine = function () {
        n.leaves.forEach(function (k, i) {
          k.x = x + 24 + (i % n.cols) * CW + CW / 2;
          k.y = y + LEVEL + Math.floor(i / n.cols) * CH;
          k.spine = x + 16;
          k.grid = false;
        });
        x += n.gw;
      };
      // The clients sit among the gear, in the middle.
      var half = Math.floor(n.gear.length / 2);
      n.gear.forEach(function (k, i) { if (i === half) mine(); put(k, x, y + LEVEL); x += k.tw; });
      if (!n.gear.length || half >= n.gear.length) mine();
    };
    put(internet, 0, 60);
  };

  var draw = function () {
    layout(internet);
    place(internet, 0, 60);
    // A tree that would be too small to read is stacked instead.
    var r0 = svg.getBoundingClientRect(), wide = data.nodes.length > 24 && internet.tw > (r0.width || 1600) * 1.4;
    compact = rings || wide;
    if (rings) placeRings(); else if (wide) placeStacked();
    root.classList.toggle("net-compact", compact);
    while (svg.firstChild) svg.removeChild(svg.firstChild);
    var g = layer = el("g", {}, svg);
    var guides = el("g", {}, g), links = el("g", {}, g), nodes = el("g", {}, g);
    if (rings) ringLines.forEach(function (one) { el("ellipse", { "class": "net-ring", cx: 0, cy: 0, rx: one[0], ry: one[1] }, guides); });
    var traffic = trafficOn(), max = 1;
    data.nodes.forEach(function (n) { max = Math.max(max, (n.down || 0) + (n.up || 0)); });
    var walk = function (n) {
      viewKids(n).forEach(function (k) {
        var r = rateOf(k), off = !k.online, unk = !!k.unknown;
        if (traffic && !off && !unk && (r[0] || r[1])) {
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
          if ((share >= 3 || !all) && (!compact || k.kids.length)) {
            var badge = el("text", { "class": "net-badge", x: k.x, y: k.y - HALF - 14, "text-anchor": "middle" }, links);
            badge.textContent = size(total);
          }
        } else {
          el("path", { d: route(n, k, 0), "class": "net-link" + (unk ? " net-link-unknown" : off ? " net-link-off" : "") + (k.wifi ? " net-link-wifi" : ""), "data-to": k.id }, links);
        }
        walk(k);
      });
    };
    walk(internet);
    var later = null, lastPass = false;
    var drawNode = function (n) {
      // The picked device is drawn last, so Tab goes from it into its card.
      if (n.id === selectedId && !lastPass) { later = n; return; }
      var sel = n.id === selectedId;
      var unk = !!n.unknown && n !== internet;
      var off = !unk && !n.online && n !== internet;
      var state = unk ? words.noReading : off ? words.offline : "";
      var label = n.name + (state ? ", " + state : "");
      var g2;
      var more = (off ? " net-gnode-off" : "") + (unk ? " net-gnode-unknown" : "") + (sel ? " net-sel" : "");
      if (n.href) {
        g2 = el("a", { "class": "net-gnode net-k-" + n.kind + more, href: n.href, "aria-label": label, "aria-expanded": sel ? "true" : "false", "data-id": n.id }, nodes);
      } else {
        g2 = el("g", { "class": "net-gnode net-k-" + n.kind + more, role: "img", "aria-label": label }, nodes);
      }
      var glyph = GLYPH[n.kind] || GLYPH.unknown;
      el("rect", { "class": "net-sq", x: n.x - HALF, y: n.y - HALF, width: TILE, height: TILE, rx: 8 }, g2);
      el("path", { d: glyph, "class": "net-glyph", transform: "translate(" + (n.x - 10.8) + "," + (n.y - 10.8) + ") scale(0.9)" }, g2);
      var leaf = compact && !isGear(n) && n !== internet;
      var t = text(g2, "net-nm", n.x, n.y + HALF + 16, leaf ? leafName(n.name) : clip(n.name));
      var tt = el("title", {}, t); tt.textContent = n.name;
      var line = n.y + HALF + 30;
      if (!compact && n.wifi && (n.ssid || typeof n.signal === "number")) {
        text(g2, "net-sub", n.x, line, [n.ssid, typeof n.signal === "number" ? n.signal + " dBm" : null].filter(Boolean).join(" · "));
        line += 14;
      }
      if (leaf) {
        if (off || unk) text(g2, "net-sub", n.x, line - 1, state);
      } else if (off || unk) {
        // State in words, with a dot: never colour alone (style guide).
        var w = 14 + state.length * 6.4;
        el("rect", { "class": "net-pill" + (unk ? " net-pill-unknown" : ""), x: n.x - w / 2, y: line - 12, width: w, height: 18, rx: 9 }, g2);
        el("circle", { "class": "net-pill-dot", cx: n.x - w / 2 + 10, cy: line - 3, r: 3 }, g2);
        text(g2, "net-pill-text", n.x + 5, line, state);
      } else if (traffic) {
        var r = rateOf(n);
        if (n === internet ? (gateway && hasRate(gateway)) : hasRate(n)) {
          // Both rates on one line under the name, as UniFi does.
          var rt = text(g2, "net-rate", n.x, line + (compact ? 10 : 0), "");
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
          transform: "translate(" + n.x + "," + (n.y + (compact ? 77 : FOOT + 16)) + ")" }, nodes);
        // Drawn small, easy to hit: an unseen, wider circle takes the press (24 px on a fitted map).
        el("circle", { "class": "net-fold-hit", r: 22 }, f);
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
    if (later) { lastPass = true; drawNode(later); lastPass = false; }
    // Folded away or gone: nothing is picked any more.
    else selectedId = null;
    if (later) showCard(later); else dropCard();
    svg.classList.toggle("net-picked", !!selectedId);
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
    placeCard();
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
  var OPENING_LEAST = 0.5;
  var tooWide = false;
  var fit = function (all) {
    var r = svg.getBoundingClientRect();
    if (!r.width || !r.height) return;
    var b = bounds();
    // Room for the zoom buttons at the right and a margin top and bottom.
    var W = Math.max(200, r.width - 72), H = Math.max(120, r.height - 40);
    var s = Math.min(W / (b[1] - b[0]), H / (b[3] - b[2]), 1.6);
    // Down to three quarters of READABLE the whole tree is shown (names stay near
    // 9 px and nothing is cut); only a much wider tree opens at READABLE,
    // centred on the middle of the tree so neither side is cut more than
    // the other, with the rest a drag away.
    tooWide = false;
    if (!compact && all !== true && s < READABLE * 0.75 && r.width >= 600) {
      tooWide = true;
      // As much of it as still reads: the smallest the names stay clear of
      // each other at, centred clear of the zoom buttons.
      var open = Math.max(s, OPENING_LEAST);
      view.s = open;
      view.x = W / 2 + 8 - ((b[0] + b[1]) / 2) * open;
      view.y = 16 - b[2] * open;
      apply();
      return;
    }
    view.s = s;
    view.x = (W - (b[1] - b[0]) * s) / 2 - b[0] * s + 8;
    view.y = 16 - b[2] * s;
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
    if (e.button !== 0 || (e.target.closest && e.target.closest(".net-fold"))) return;
    pointers[e.pointerId] = [e.clientX, e.clientY];
    count++;
    moved = 0;
  });
  svg.addEventListener("pointermove", function (e) {
    var p = pointers[e.pointerId];
    if (!p) return;
    moved += Math.abs(e.clientX - p[0]) + Math.abs(e.clientY - p[1]);
    // Held only once it is a drag, so a plain click still reaches its device.
    if (moved > 6 && !svg.hasPointerCapture(e.pointerId)) {
      svg.setPointerCapture(e.pointerId);
      svg.classList.add("net-dragging");
    }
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
  svg.addEventListener("dragstart", function (e) { e.preventDefault(); });
  svg.addEventListener("pointerup", release);
  svg.addEventListener("pointercancel", release);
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
    if (moved > 6) { e.preventDefault(); e.stopPropagation(); moved = 0; return; }
    var hit = e.target.closest ? e.target : null;
    if (!hit) return;
    // The fold buttons do what they always did.
    if (hit.closest(".net-fold")) return;
    var node = hit.closest("a.net-gnode");
    if (node) {
      // A click with a key held or another button is the browser's: it goes
      // to the device's page.
      if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
      e.preventDefault(); e.stopPropagation();
      pick(node.getAttribute("data-id"));
      return;
    }
    if (selectedId) pick(null);
  }, true);
  // Pick a device (a second pick of the same one puts it back); the place
  // in the tab order goes with it.
  var focusNode = function (id) {
    var again = id && svg.querySelector('[data-id="' + String(id).replace(/["\\]/g, "") + '"]');
    if (again && again.focus) again.focus({ preventScroll: true });
  };
  var pick = function (id) {
    var was = selectedId;
    selectedId = id && id !== was ? id : null;
    draw();
    if (selectedId) focusNode(selectedId); else if (id) focusNode(id);
  };
  // For `network-find.js` (#594): whether a device is on the map as drawn (not
  // one the past didn't have yet), and bringing it to the middle, open.
  var onMap = function (id) {
    var found = false;
    var walk = function (n) { if (n.id === id) found = true; else n.kids.forEach(walk); };
    walk(internet);
    return found;
  };
  root.netFind = {
    has: onMap,
    online: function (id) { return !!(byId[id] && byId[id].online); },
    show: function (id) {
      var n = byId[id];
      if (!n || !onMap(id)) return;
      // Whatever it is folded away under is unfolded.
      for (var up = n.parent && byId[n.parent], steps = 0; up && steps++ < data.nodes.length; up = up.parent && byId[up.parent]) folded[up.id] = false;
      selectedId = null;
      draw();
      var r = svg.getBoundingClientRect();
      view.x = r.width / 2 - n.x * view.s;
      view.y = r.height / 2 - n.y * view.s;
      apply();
      selectedId = id;
      draw();
    }
  };
  // Wherever focus is; an open side panel takes the key first.
  document.addEventListener("keydown", function (e) {
    if (e.key !== "Escape" || !selectedId || document.querySelector("dialog[open]")) return;
    var id = selectedId;
    e.preventDefault();
    selectedId = null;
    draw();
    focusNode(id);
  });

  // ---- switches ---------------------------------------------------------
  var remembered = function (key, fallback) {
    try { var v = window.localStorage.getItem(key); return v === null ? fallback : v === "1"; } catch (e) { return fallback; }
  };
  var remember = function (key, on) {
    try { window.localStorage.setItem(key, on ? "1" : "0"); } catch (e) { /* private mode */ }
  };
  var traffic = root.querySelector("[data-net-traffic]");
  var motion = root.querySelector("[data-net-motion]");
  // The flow is on unless it is switched off now. The keys carry v2 because a
  // saved "off" from before the chip and the toolbar switch existed was set
  // behind the options panel and left the map with no flow and no hint, so
  // those old values are not read.
  traffic.checked = remembered("net-traffic-v2", true);
  motion.checked = remembered("net-motion-v2", true);
  root.classList.toggle("net-still", !motion.checked);
  // The same switch from the map itself: a toolbar button, and a chip that
  // says so while the flow is off.
  var flowChip = root.querySelector("[data-net-flow-chip]");
  var flowToggle = root.querySelector("[data-net-flow-toggle]");
  var syncFlow = function () {
    if (flowChip) flowChip.hidden = traffic.checked;
    if (flowToggle) flowToggle.setAttribute("aria-pressed", traffic.checked ? "true" : "false");
  };
  var setFlow = function (on) {
    traffic.checked = on;
    remember("net-traffic-v2", on);
    syncFlow();
    draw();
  };
  syncFlow();
  traffic.addEventListener("change", function () { remember("net-traffic-v2", traffic.checked); syncFlow(); draw(); });
  if (flowToggle) flowToggle.addEventListener("click", function () { setFlow(!traffic.checked); });
  var flowOn = root.querySelector("[data-net-flow-on]");
  if (flowOn) flowOn.addEventListener("click", function () { setFlow(true); });
  // The options panel can be put away so the map takes the width; the stage
  // resizing refits the map (the observer below).
  var sideBtn = root.querySelector("[data-net-side-toggle]");
  var sideChosen = false;
  if (sideBtn) {
    var setSide = function (hidden) {
      root.classList.toggle("net-side-off", hidden);
      sideBtn.setAttribute("aria-expanded", hidden ? "false" : "true");
      sideBtn.textContent = hidden ? sideBtn.getAttribute("data-show") : sideBtn.getAttribute("data-hide");
    };
    sideBtn.hidden = false;
    try { sideChosen = window.localStorage.getItem("net-side-off") !== null; } catch (e) { /* private mode */ }
    setSide(remembered("net-side-off", false));
    sideBtn.addEventListener("click", function () {
      var hidden = !root.classList.contains("net-side-off");
      remember("net-side-off", hidden);
      setSide(hidden);
    });
  }
  motion.addEventListener("change", function () {
    remember("net-motion-v2", motion.checked);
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
    bar.hidden = false;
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
    if (viewAt !== null && viewAt >= from) {
      var at = Math.max(0, Math.min(SLOTS, (viewAt - from) / step));
      el("rect", { x: at - 1, y: -1, width: 2.4, height: 12, "class": "net-h-mark" }, barSvg);
    }
    if (!hist.series.length && !hist.events.length) readout.textContent = words.none;
    renderUse();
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
    return window.fetch(histUrl + (at ? "?at=" + Math.floor(at) + "&from=" + Math.floor(at - 600) + "&to=" + Math.floor(at) : ""), { credentials: "same-origin", headers: { Accept: "application/json" } })
      .then(function (answer) { return answer.ok ? answer.json() : null; })
      .then(function (body) { if (body && mine === asked) { if (!at) hist = body; renderHist(); if (at && body.then) showThen(body.then, at); } })
      .catch(function () { /* the next look will do */ });
  };
  // How things were connected: the server says only what differs from now.
  // A device not here yet is left out, and what hung from it moves up.
  var tree = function (moved, later) {
    var all = data.nodes;
    all.forEach(function (n) {
      if (n.liveParent === undefined) n.liveParent = n.parent || null;
      n.parent = n.liveParent;
      n.moved = false;
    });
    all.forEach(function (n) {
      var to = moved[n.id];
      if (!to || !byId[to] || to === n.id) return;
      // Never a ring: skip a connection that would lead back to itself.
      var at = byId[to], steps = 0;
      while (at && at !== n && steps++ < all.length) at = at.parent && byId[at.parent];
      if (at) return;
      n.parent = to; n.moved = true;
    });
    all.concat([internet]).forEach(function (n) { n.kids = []; });
    all.forEach(function (n) {
      if (later[n.id]) return;
      var p = n.parent && byId[n.parent], steps = 0;
      while (p && later[p.id] && steps++ < all.length) p = p.parent && byId[p.parent];
      (p && !later[p.id] ? p : internet).kids.push(n);
    });
  };
  var pastBack = document.querySelector("[data-net-past-back]");
  var pastNote = document.querySelector("[data-net-past-note]");
  var sayPast = function (then, later, at) {
    if (!pastNote) return;
    var w = function (key) { return pastNote.getAttribute("data-" + key) || ""; };
    var gone = data.nodes.filter(function (n) { return later[n.id]; });
    var moved = data.nodes.filter(function (n) { return n.moved && !later[n.id]; });
    var said = [];
    var count = function (list, one, many) {
      if (list.length) said.push(list.length === 1 ? fill(w(one), list[0].name) : fill(w(many), String(list.length)));
    };
    count(gone, "later", "laters");
    if (moved.length === 1 && byId[moved[0].parent]) said.push(fill(fill(w("moved"), moved[0].name), byId[moved[0].parent].name));
    else count(moved, "moveds", "moveds");
    if (!then.links) said.push(w("no-links"));
    if (!said.length) said.push(w("same"));
    pastNote.textContent = "";
    pastNote.appendChild(textEl("strong", "", when(at) + ". "));
    pastNote.appendChild(document.createTextNode(said.join(". ") + "."));
    pastNote.hidden = false;
    if (pastBack) pastBack.hidden = false;
  };
  var keepLive = function () {
    data.nodes.forEach(function (n) { if (!n.was) n.was = { online: n.online, down: n.down, up: n.up }; });
  };
  var countsLive = document.querySelector("[data-net-counts-live]");
  var showThen = function (then, at) {
    keepLive();
    var away = {}, known = {};
    (then.away || []).forEach(function (id) { away[id] = true; });
    (then.known || []).forEach(function (id) { known[id] = true; });
    data.nodes.forEach(function (n) {
      // Away only if the history says it was then, not because it is now;
      // a device the history says nothing about then has no reading.
      n.online = !away[n.id];
      n.unknown = !away[n.id] && !known[n.id];
      var r = then.rates && then.rates[n.id];
      n.down = r ? r[0] : undefined; n.up = r ? r[1] : undefined;
    });
    var later = {};
    (then.later || []).forEach(function (id) { later[id] = true; });
    tree(then.moved || {}, later);
    sayPast(then, later, at);
    if (selectedId && later[selectedId]) { selectedId = null; dropCard(); }
    viewAt = at;
    viewLabel.textContent = fill(words.viewing, when(at));
    viewLabel.hidden = false; liveBtn.hidden = false;
    if (countsLive) countsLive.hidden = false;
    draw(); renderHist();
  };
  var goLive = function () {
    data.nodes.forEach(function (n) {
      if (n.was) { n.online = n.was.online; n.down = n.was.down; n.up = n.was.up; n.was = null; }
      n.unknown = false;
    });
    tree({}, {});
    if (pastNote) pastNote.hidden = true;
    if (pastBack) pastBack.hidden = true;
    viewAt = null; viewLabel.hidden = true; liveBtn.hidden = true;
    if (countsLive) countsLive.hidden = true;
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

  // Any date the history covers, and the moments saved with a name.
  var past = document.querySelector("[data-net-past]");
  if (past) {
    document.querySelector("[data-net-past-box]").hidden = false;
    pastBack.addEventListener("click", goLive);
    var dateBox = past.querySelector("[data-net-past-at]");
    var picks = past.querySelector("[data-net-past-moments]");
    var saveAt = past.querySelector("[data-net-past-save]");
    var removeForm = past.querySelector("[data-net-past-remove]");
    var pad = function (n) { return (n < 10 ? "0" : "") + n; };
    // As the box wants it: this browser's own time, no zone.
    var local = function (t) {
      var d = new Date(t * 1000);
      return d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate()) + "T" + pad(d.getHours()) + ":" + pad(d.getMinutes());
    };
    var nowAt = parseInt(past.getAttribute("data-now"), 10);
    var oldest = nowAt - 86400 * parseInt(past.getAttribute("data-days"), 10);
    dateBox.value = local(nowAt - 86400);
    var goTo = function (t) {
      if (!(t >= oldest)) {
        pastNote.textContent = pastNote.getAttribute("data-too-old");
        pastNote.hidden = false;
        return;
      }
      // Nothing is known of what is still to come: that is now.
      if (t >= Date.now() / 1000) { goLive(); return; }
      scrubTo(t);
    };
    past.querySelector("[data-net-past-show]").addEventListener("click", function () {
      var t = Math.floor(new Date(dateBox.value).getTime() / 1000);
      if (isFinite(t)) goTo(t); else dateBox.focus();
    });
    if (picks) {
      picks.addEventListener("change", function () {
        var chosen = picks.options[picks.selectedIndex];
        removeForm.hidden = !picks.value;
        if (!picks.value) return;
        removeForm.elements.id.value = chosen.getAttribute("data-id");
        dateBox.value = local(parseInt(picks.value, 10));
        goTo(parseInt(picks.value, 10));
      });
    }
    // The moment on the map, or now.
    saveAt.addEventListener("submit", function () {
      saveAt.elements.at.value = String(Math.floor(viewAt === null ? Date.now() / 1000 : viewAt));
    });
  }

  // ---- the internet's history as chart cards --------------------------------
  // The server draws them (shared chart piece, `/static/chart.js` shows the
  // values under the pointer). Pressing a chart here shows the map as it was
  // at that moment, as the history bar does.
  var chartBox = document.querySelector("[data-net-history]");
  if (chartBox) {
    chartBox.querySelectorAll("figure.chart-card").forEach(function (card) {
      var plot = card.querySelector(".chart-plot"), cs = card.querySelector("svg.chart-svg");
      if (!plot || !cs) return;
      var from = parseInt(card.getAttribute("data-from"), 10), to = parseInt(card.getAttribute("data-to"), 10);
      var at = function (share) { return Math.round(from + Math.max(0, Math.min(1, share)) * (to - from)); };
      plot.addEventListener("click", function (e) {
        var box = cs.getBoundingClientRect();
        if (box.width > 0) scrubTo(at((e.clientX - box.left) / box.width));
      });
    });
  }

  // ---- go ---------------------------------------------------------------
  root.hidden = false;
  var list = document.querySelector("details.net-list-view");
  if (list) list.open = false;
  draw();
  fit();
  // A tree too wide for the stage with the panel beside it, or a page too
  // narrow to give the map half its width (a theme with art beside the
  // content): until the visitor has chosen, put the panel away so the map
  // gets the width.
  if ((tooWide || root.clientWidth < 928) && sideBtn && !sideChosen && !root.classList.contains("net-side-off") && window.matchMedia("(min-width: 70rem)").matches) {
    setSide(true);
    fit();
  }
  loadHistory();
  window.setInterval(function () { if (viewAt === null && !document.hidden) { loadHistory(); } }, 300000);
  if (window.ResizeObserver) {
    var last = stage.clientWidth;
    new window.ResizeObserver(function () {
      if (stage.clientWidth !== last) {
        last = stage.clientWidth;
        if (compact) draw();
        fit();
      }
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
        n.trail.push([n.down, n.up]);
        if (n.trail.length > 40) n.trail.shift();
      }
      // Steady rates draw nothing again, but the open card's history grows.
      if (!changed) { if (selectedId && byId[selectedId]) showCard(byId[selectedId]); return; }
      if (gateway && hasRate(gateway)) { trail.push([0, gateway.down || 0, gateway.up || 0]); if (trail.length > 40) trail.shift(); }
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


  // ---- tree or rings (#591) ----------------------------------------------
  var shapes = stage.querySelectorAll("[data-net-layout]");
  var press = function () {
    shapes.forEach(function (b) { b.setAttribute("aria-pressed", String((b.getAttribute("data-net-layout") === "rings") === rings)); });
  };
  // Saves are sent one after the other, so two quick ones can't cross.
  var saving = Promise.resolve();
  shapes.forEach(function (b) {
    b.addEventListener("click", function () {
      var word = b.getAttribute("data-net-layout");
      if ((word === "rings") === rings) return;
      rings = word === "rings";
      press();
      draw();
      fit();
      saving = saving.then(function () {
        return fetch(root.getAttribute("data-layout-save"), {
          method: "POST",
          credentials: "same-origin",
          redirect: "manual",
          headers: { "Content-Type": "application/x-www-form-urlencoded" },
          body: new URLSearchParams({ layout: word }).toString()
        });
      }).then(function (answer) {
        // Only "204 No Content" means it was saved.
        if (answer.status !== 204) throw new Error("not saved");
      }).catch(function () {
        var p = root.querySelector("[data-net-note]");
        p.textContent = root.getAttribute("data-layout-failed");
        p.hidden = false;
      });
    });
  });
})();
