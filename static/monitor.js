/*
 * Status (UI overhaul S2-S6). With no script the page works as drawn: each
 * check's pulse is a still drawing, and opening one shows it beside the
 * list. With it:
 *  - each pulse becomes a live trace like a heart monitor: one beat for each
 *    of the check's own last results (data-checks), in the theme's --beat-*
 *    colours; a check that is down is a flat line that does nothing (S2, S3);
 *  - opening a check grows it across the whole row while the others stay a
 *    grid and move aside; Close, Escape, Back or a click outside shut it (S4);
 *  - once a minute the list is read again and a change of state is said
 *    once, politely (S6).
 * Less motion asked for: a still trace and no animation.
 * (Allowed by the page's rules because it is Bottleship's own file.)
 */
(function () {
  "use strict";
  var split = document.querySelector(".monitor-split");
  if (!split) return;
  var root = document.documentElement;
  var still = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  var said = document.getElementById("monitor-said");

  function words(name, value) {
    return (split.getAttribute("data-" + name) || "{}").replace("{}", value);
  }
  function say(text) {
    if (!said) return;
    said.textContent = "";
    // A moment later, so a screen reader hears the same sentence twice.
    setTimeout(function () { said.textContent = text; }, 50);
  }
  function addressOf(row) {
    var box = row.querySelector("input[name=address]");
    return box ? box.value : "";
  }
  function nameOf(row) {
    var name = row.querySelector(".monitor-row-name");
    return name ? name.textContent.trim() : "";
  }
  function token(name, fallback) {
    return getComputedStyle(root).getPropertyValue(name).trim() || fallback;
  }

  // ----- S2, S3: live traces ------------------------------------------------
  // The heartbeat of 2026-12-14: one beat for each real check, in its own
  // shape and colour. The last checks play again and again, oldest to newest,
  // about one a second; the line breaks where they start over, and where
  // Bottleship has no results. Points are [across, up], smoothed between.
  var SHAPES = {
    s: [[0, 0], [0.1, 0], [0.17, 0.12], [0.24, 0], [0.3, 0], [0.34, -0.11], [0.397, 1], [0.451, -0.3],
      [0.51, 0], [0.55, 0], [0.665, 0.23], [0.795, 0], [1, 0]],
    w: [[0, 0], [0.17, 0], [0.39, 0.4], [0.65, 0], [1, 0]],
    b: [[0, 0], [0.32, 0], [0.44, 0.18], [0.56, 0], [1, 0]],
    f: [[0, 0], [1, 0]],
  };
  var GAP = 0.16; // how much of a beat the line is broken for
  var COLOURS = { s: "--beat-up", w: "--beat-slow", b: "--beat-retry", f: "--beat-down" };
  var paint = null; // the theme's colours, read once
  var traces = [];

  function colours(canvas) {
    if (paint) return paint;
    paint = { glow: parseFloat(getComputedStyle(root).getPropertyValue("--beat-glow")) || 0 };
    Object.keys(COLOURS).forEach(function (mark) {
      // Through a real property, so a mixed colour arrives worked out.
      canvas.style.color = "var(" + COLOURS[mark] + ")";
      paint[mark] = getComputedStyle(canvas).color;
    });
    canvas.style.color = "";
    paint.quiet = token("--muted", "grey");
    return paint;
  }
  function checksOf(row) {
    var word = (row.getAttribute("data-checks") || "").slice(-48);
    return /^[swbf]+$/i.test(word) ? word : "f";
  }
  function hashOf(text) {
    var h = 0;
    for (var i = 0; i < text.length; i += 1) h = (h * 31 + text.charCodeAt(i)) >>> 0;
    return h;
  }
  function traceRow(row) {
    var pulse = row.querySelector(".pulse");
    if (!pulse || !row.querySelector("svg.pulse-line")) return;
    var canvas = document.createElement("canvas");
    canvas.className = "pulse-live";
    canvas.setAttribute("aria-hidden", "true");
    pulse.classList.add("is-live");
    pulse.insertBefore(canvas, pulse.firstChild);
    var h = hashOf(nameOf(row));
    var checks = checksOf(row);
    traces.push({
      row: row,
      canvas: canvas,
      checks: checks,
      down: row.classList.contains("monitor-down"),
      paused: pulse.classList.contains("pulse-paused-line"),
      // Not all in step: each check has its own pace and its own start.
      perSecond: 0.85 + (h % 30) / 100,
      start: checks.length + (h % 997) / 997,
      shift: 0,
      seen: true,
      drawnStill: false,
    });
    if (observer) observer.observe(canvas);
  }
  var observer = window.IntersectionObserver ? new IntersectionObserver(function (entries) {
    entries.forEach(function (entry) {
      traces.forEach(function (trace) { if (trace.canvas === entry.target) trace.seen = entry.isIntersecting; });
    });
  }) : null;

  // One beat as far as `end` (0 to 1) of it; gives back where the pen is.
  function beat(pen, shape, left, width, base, height, end) {
    var y = base;
    for (var k = 1; k < shape.length; k += 1) {
      var a = shape[k - 1];
      var b = shape[k];
      var steps = a[1] === b[1] ? 1 : 12;
      for (var j = 1; j <= steps; j += 1) {
        var u = Math.min(end, a[0] + (b[0] - a[0]) * j / steps);
        var t = (u - a[0]) / (b[0] - a[0]);
        y = base - height * (a[1] + (b[1] - a[1]) * t * t * (3 - 2 * t));
        pen.lineTo(left + u * width, y);
        if (u >= end) return y;
      }
    }
    return y;
  }
  function draw(trace, now) {
    var canvas = trace.canvas;
    var ratio = window.devicePixelRatio || 1;
    var w = canvas.clientWidth;
    var h = canvas.clientHeight;
    if (!w || !h) return;
    if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(h * ratio)) {
      canvas.width = Math.round(w * ratio);
      canvas.height = Math.round(h * ratio);
      trace.drawnStill = false;
    }
    var resting = still || trace.down || trace.paused;
    if (resting && trace.drawnStill) return;
    trace.drawnStill = resting;
    var ink = colours(canvas);
    var pen = canvas.getContext("2d");
    pen.setTransform(canvas.width / w, 0, 0, canvas.height / h, 0, 0);
    pen.clearRect(0, 0, w, h);
    pen.lineWidth = h < 60 ? 1.55 : 2.25;
    pen.lineCap = pen.lineJoin = "round";
    pen.shadowBlur = ink.glow * ratio;
    var base = h * 0.72;
    var dot = Math.min(4.5, h * 0.075);
    var tip = w - Math.max(2.6 * dot, w * 0.03);
    function colour(mark) { pen.strokeStyle = pen.fillStyle = pen.shadowColor = ink[mark]; }
    if (trace.down || trace.paused) {
      // Down: a flat line that does nothing. Paused: the same, quieter.
      colour(trace.down ? "f" : "quiet");
      if (trace.paused) pen.shadowBlur = 0;
      pen.beginPath();
      pen.moveTo(0, base);
      pen.lineTo(tip, base);
      pen.stroke();
      if (trace.down) {
        pen.beginPath();
        pen.arc(tip, base, dot, 0, 2 * Math.PI);
        pen.fill();
      }
      return;
    }
    var count = trace.checks.length;
    var span = tip / Math.max(4, Math.min(10, Math.round(w / 80)));
    // How many beats have been drawn so far; standing still, all of them.
    var progress = still ? count : trace.start + now * trace.perSecond;
    var newest = still ? count - 1 : Math.floor(progress);
    var first = Math.max(0, newest - Math.ceil(tip / span));
    var open = "";
    var y = base;
    var broken = false;
    for (var i = first; i <= newest; i += 1) {
      var at = (((i + trace.shift) % count) + count) % count;
      var letter = trace.checks[at];
      var mark = letter.toLowerCase();
      var left = tip - (progress - i) * span;
      var end = i === newest ? progress - i : 1;
      var gap = letter !== mark || (at === 0 && !still) ? GAP : 0;
      broken = end <= gap;
      if (gap || open !== mark) {
        if (open) pen.stroke();
        open = "";
      }
      if (broken) continue;
      if (!open) {
        colour(mark);
        pen.beginPath();
        pen.moveTo(left + gap * span, base);
        open = mark;
      }
      y = beat(pen, SHAPES[mark], left + gap * span, span * (1 - gap), base, h * 0.62, (end - gap) / (1 - gap));
      if (mark === "f" && end >= 0.5) {
        // Each failed check has its own notch, even in a long outage.
        pen.moveTo(left + span / 2, base - 3);
        pen.lineTo(left + span / 2, base + 3);
        pen.moveTo(left + end * span, y);
      }
    }
    if (open) pen.stroke();
    if (!broken) {
      pen.beginPath();
      pen.arc(tip, y, dot, 0, 2 * Math.PI);
      pen.fill();
    }
  }
  // New results push old ones out: keep the beats on screen where they are.
  function takeChecks(trace, next) {
    var old = trace.checks;
    if (old.length === next.length) {
      for (var k = 1; k < 8 && old !== next; k += 1) {
        if (old.slice(k) === next.slice(0, next.length - k)) {
          trace.shift -= k;
          break;
        }
      }
    }
    trace.checks = next;
    trace.drawnStill = false;
  }
  function frame(ms) {
    var now = ms / 1000;
    traces.forEach(function (trace) { if (trace.seen) draw(trace, now); });
    if (!still && !document.hidden) requestAnimationFrame(frame);
  }
  document.querySelectorAll(".monitor-row").forEach(traceRow);
  requestAnimationFrame(frame);
  document.addEventListener("visibilitychange", function () {
    if (!document.hidden && !still) requestAnimationFrame(frame);
  });
  if (still) {
    window.addEventListener("resize", function () { requestAnimationFrame(frame); });
  }
  // Light turns dark: read the colours again.
  if (window.matchMedia) {
    window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", function () {
      paint = null;
      traces.forEach(function (trace) { trace.drawnStill = false; });
      if (still) requestAnimationFrame(frame);
    });
  }

  // ----- The bars: say what one was ----------------------------------------
  function barOf(event) {
    return event.target.closest ? event.target.closest(".beats-bars > li") : null;
  }
  function tellBar(bar, latest) {
    var line = bar.closest(".beats").querySelector(".beats-said");
    if (line) line.textContent = latest ? line.getAttribute("data-latest") : bar.getAttribute("aria-label");
  }
  ["pointerover", "focusin"].forEach(function (kind) {
    document.addEventListener(kind, function (event) {
      var bar = barOf(event);
      if (bar) tellBar(bar, false);
    });
  });
  ["pointerout", "focusout"].forEach(function (kind) {
    document.addEventListener(kind, function (event) {
      var bar = barOf(event);
      if (bar) tellBar(bar, true);
    });
  });
  document.addEventListener("keydown", function (event) {
    var bar = barOf(event);
    if (!bar || (event.key !== "ArrowLeft" && event.key !== "ArrowRight")) return;
    var next = event.key === "ArrowLeft" ? bar.previousElementSibling : bar.nextElementSibling;
    if (!next) return;
    event.preventDefault();
    bar.tabIndex = -1;
    next.tabIndex = 0;
    next.focus();
  });

  // ----- S4: a check opens across its row ----------------------------------
  var opened = null;
  var listAddress = location.pathname + location.search.replace(/([?&])address=[^&]*&?/, "$1").replace(/[?&]$/, "");
  function change(work) {
    if (document.startViewTransition && !still) document.startViewTransition(work);
    else work();
  }
  function nameRows() {
    document.querySelectorAll(".monitor-row").forEach(function (row, index) {
      row.style.viewTransitionName = "monitor-" + index;
    });
  }
  function shut(goBack) {
    if (!opened) return;
    var row = opened;
    opened = null;
    change(function () {
      row.classList.remove("is-open");
      var box = row.querySelector(".monitor-opened");
      if (box) box.remove();
    });
    if (goBack && history.state && history.state.monitor) history.back();
    var link = row.querySelector(".monitor-row-link");
    if (link) link.focus();
  }
  function fill(row, detail, href) {
    var box = document.createElement("div");
    box.className = "monitor-opened";
    var bar = document.createElement("div");
    bar.className = "monitor-opened-bar";
    var own = document.createElement("a");
    // `own`: this one stays on the check's own page (see fromSplit).
    own.href = href + (href.indexOf("?") < 0 ? "?" : "&") + "own=1";
    own.textContent = words("own-page", "");
    var close = document.createElement("button");
    close.type = "button";
    close.className = "button button-secondary";
    close.textContent = words("close", "");
    close.addEventListener("click", function () { shut(true); });
    bar.appendChild(own);
    bar.appendChild(close);
    box.appendChild(bar);
    if (detail) {
      detail.classList.add("monitor-opened-detail");
      box.appendChild(detail);
    }
    return box;
  }
  // Brings an opened check into view, its name first when it is taller than
  // the screen.
  function bringIntoView(row, calm) {
    var tall = row.offsetHeight > window.innerHeight - 160;
    row.scrollIntoView({ block: tall || calm ? "start" : "nearest", behavior: still || calm ? "auto" : "smooth" });
  }
  function open(row, push) {
    var link = row.querySelector(".monitor-row-link");
    if (!link) return;
    fetch(link.href, { credentials: "same-origin" }).then(function (reply) {
      return reply.text();
    }).then(function (html) {
      var page = new DOMParser().parseFromString(html, "text/html");
      var detail = page.querySelector(".monitor-detail");
      if (!detail) { location.href = link.href; return; }
      var box = fill(row, document.importNode(detail, true), link.href);
      nameRows();
      change(function () {
        if (opened && opened !== row) {
          opened.classList.remove("is-open");
          var old = opened.querySelector(".monitor-opened");
          if (old) old.remove();
        }
        row.classList.add("is-open");
        row.appendChild(box);
        opened = row;
      });
      if (push) history.pushState({ monitor: link.href }, "", link.href);
      else history.replaceState({ monitor: link.href }, "", link.href);
      setTimeout(function () {
        bringIntoView(row, false);
      }, 300);
      say(words("said-open", nameOf(row)));
    }).catch(function () { location.href = link.href; });
  }
  // A link to one check (?address=) opens the page beside the list; with
  // this script it opens in place instead, in the full grid. Not from "Open
  // on its own page" (own=1): that is the page asked for.
  function fromSplit() {
    if (/[?&]own=1(&|$)/.test(location.search)) return;
    var chosen = split.querySelector(".monitor-row-link[aria-current]");
    if (!split.classList.contains("has-selection") || !chosen) return;
    fetch(listAddress, { credentials: "same-origin" }).then(function (reply) {
      return reply.text();
    }).then(function (html) {
      var next = new DOMParser().parseFromString(html, "text/html").querySelector(".monitor-split");
      if (!next) return;
      var detail = split.querySelector(".monitor-detail");
      var address = addressOf(chosen.closest(".monitor-row"));
      var fresh = document.importNode(next, true);
      split.replaceWith(fresh);
      split = fresh;
      traces = [];
      split.querySelectorAll(".monitor-row").forEach(traceRow);
      var row = Array.prototype.find.call(split.querySelectorAll(".monitor-row"), function (r) {
        return addressOf(r) === address;
      });
      if (!row || !detail) return;
      row.classList.add("is-open");
      row.appendChild(fill(row, detail, location.href));
      opened = row;
      history.replaceState({ monitor: location.href }, "", location.href);
      bringIntoView(row, true);
    }).catch(function () {});
  }
  document.addEventListener("click", function (event) {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    var link = event.target.closest && event.target.closest(".monitor-row-link");
    if (link && link.closest(".monitor-split") && !split.classList.contains("has-selection")) {
      event.preventDefault();
      var row = link.closest(".monitor-row");
      if (opened === row) shut(true);
      else open(row, !opened);
      return;
    }
    if (opened && !event.target.closest(".monitor-row, .bell-menu, .account-menu")) shut(true);
  });
  document.addEventListener("keydown", function (event) {
    if (event.key !== "Escape" || !opened) return;
    if (document.querySelector(".bell-menu[open], .account-menu[open], dialog[open]")) return;
    shut(true);
  });
  window.addEventListener("popstate", function () {
    if (opened) shut(false);
  });
  fromSplit();

  // ----- S6: read the list again once a minute; say what changed -----------
  function refresh() {
    if (document.hidden || split.classList.contains("has-selection")) return;
    fetch(listAddress, { credentials: "same-origin" }).then(function (reply) {
      return reply.ok ? reply.text() : null;
    }).then(function (html) {
      if (!html) return;
      var next = new DOMParser().parseFromString(html, "text/html");
      var changes = [];
      next.querySelectorAll(".monitor-row").forEach(function (fresh) {
        var address = addressOf(fresh);
        var row = Array.prototype.find.call(split.querySelectorAll(".monitor-row"), function (r) {
          return addressOf(r) === address;
        });
        if (!row) return;
        var wasDown = row.classList.contains("monitor-down");
        var isDown = fresh.classList.contains("monitor-down");
        if (wasDown !== isDown) {
          row.classList.toggle("monitor-down", isDown);
          changes.push(words(isDown ? "said-down" : "said-up", nameOf(row)));
        }
        row.setAttribute("data-checks", fresh.getAttribute("data-checks") || "");
        var top = row.querySelector(".monitor-row-top");
        var freshTop = fresh.querySelector(".monitor-row-top");
        if (top && freshTop) top.replaceWith(document.importNode(freshTop, true));
        traces.forEach(function (trace) {
          if (trace.row !== row) return;
          takeChecks(trace, checksOf(row));
          trace.down = isDown;
        });
      });
      [".monitor-counts", ".monitor-round"].forEach(function (part) {
        var now = split.querySelector(part);
        var fresh = next.querySelector(part);
        if (now && fresh) now.replaceWith(document.importNode(fresh, true));
      });
      if (changes.length) say(changes.join(" "));
      if (!still) requestAnimationFrame(frame);
    }).catch(function () {});
  }
  setInterval(refresh, 60000);
})();
