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
 * Less motion asked for, on the device or on the account page: a still trace
 * and no animation. Otherwise every trace on screen moves, however many
 * checks there are; a device that can't keep up draws fewer pictures a second.
 * (Allowed by the page's rules because it is Bottleship's own file.)
 */
(function () {
  "use strict";
  var split = document.querySelector(".monitor-split");
  if (!split) return;
  var root = document.documentElement;
  var still = root.classList.contains("a11y-calm") ||
    (window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);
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
  // about one every two seconds; the line breaks where they start over, and where
  // Bottleship has no results. Points are [across, up], smoothed between.
  var SHAPES = {
    s: [[0, 0], [0.1, 0], [0.17, 0.12], [0.24, 0], [0.3, 0], [0.34, -0.11], [0.397, 1], [0.451, -0.3],
      [0.51, 0], [0.55, 0], [0.665, 0.23], [0.795, 0], [1, 0]],
    w: [[0, 0], [0.17, 0], [0.39, 0.4], [0.65, 0], [1, 0]],
    b: [[0, 0], [0.32, 0], [0.44, 0.18], [0.56, 0], [1, 0]],
    f: [[0, 0], [1, 0]],
  };
  var GAP = 0.16; // how much of a beat the line is broken for
  // How fast every trace runs: 1 is about a beat a second, 0.5 one every two
  // seconds. The one number to turn (the owner's call).
  var BEAT_PACE = 0.5;
  var COLOURS = { s: "--beat-up", w: "--beat-slow", b: "--beat-retry", f: "--beat-down" };
  var paint = null; // the theme's colours, read once
  var traces = [];

  function colours(canvas) {
    if (paint) return paint;
    paint = { glow: parseFloat(getComputedStyle(root).getPropertyValue("--beat-glow")) || 0 };
    // Less motion gives everything a very short transition: the colour read
    // would still be the one before.
    canvas.style.transition = "none";
    Object.keys(COLOURS).forEach(function (mark) {
      // Through a real property, so a mixed colour arrives worked out.
      canvas.style.color = "var(" + COLOURS[mark] + ")";
      paint[mark] = getComputedStyle(canvas).color;
    });
    canvas.style.color = canvas.style.transition = "";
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
      perSecond: BEAT_PACE * (0.85 + (h % 30) / 100),
      start: checks.length + (h % 997) / 997,
      shift: 0,
      seen: true,
      drawnStill: false,
    });
    if (observer) observer.observe(canvas);
    if (sizes) sizes.observe(canvas);
  }
  var observer = window.IntersectionObserver ? new IntersectionObserver(function (entries) {
    entries.forEach(function (entry) {
      traces.forEach(function (trace) { if (trace.canvas === entry.target) trace.seen = entry.isIntersecting; });
    });
    wake();
  }) : null;
  // A still trace is drawn again when its size changes (a check opening, the
  // menu folding, the window).
  var sizes = window.ResizeObserver ? new ResizeObserver(function () { wake(); }) : null;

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
  // How high the line is at `end` (0 to 1) of a beat.
  function heightAt(shape, end, base, height) {
    var k = 1;
    while (k < shape.length - 1 && shape[k][0] < end) k += 1;
    var a = shape[k - 1];
    var b = shape[k];
    var t = (end - a[0]) / (b[0] - a[0]);
    return base - height * (a[1] + (b[1] - a[1]) * t * t * (3 - 2 * t));
  }
  // The beats from `first` up to `count`, the first check's at `left`.
  function line(pen, ink, trace, h, span, left, first, count, flat) {
    var base = h * 0.72;
    var open = "";
    for (var i = first; i < count; i += 1) {
      var letter = trace.checks[i];
      var mark = letter.toLowerCase();
      var at = left + i * span;
      var gap = letter !== mark || (i === 0 && !flat) ? GAP : 0;
      if (gap || open !== mark) {
        if (open) pen.stroke();
        pen.strokeStyle = pen.fillStyle = pen.shadowColor = ink[mark];
        pen.beginPath();
        pen.moveTo(at + gap * span, base);
        open = mark;
      }
      beat(pen, SHAPES[mark], at + gap * span, span * (1 - gap), base, h * 0.62, 1);
      if (mark === "f") {
        // Each failed check has its own notch, even in a long outage.
        pen.moveTo(at + span / 2, base - 3);
        pen.lineTo(at + span / 2, base + 3);
        pen.moveTo(at + span, base);
      }
    }
    if (open) pen.stroke();
  }
  // All of a check's beats on a picture of their own, drawn once: a moving
  // trace slides it along. Drawing the line and its glow afresh each time kept
  // a device without a graphics card busy with ten checks (#611).
  var EDGE = 12; // room for the glow at both ends
  function strip(trace, ink, h, span, ratio) {
    var key = [trace.checks, h, span, ratio].join(" ");
    if (trace.strip && trace.stripKey === key && trace.stripInk === ink) return trace.strip;
    var picture = trace.strip || document.createElement("canvas");
    var count = trace.checks.length;
    // Browsers draw nothing on a picture that is too wide.
    picture.width = Math.min(16000, Math.round((count * span + 2 * EDGE) * ratio));
    picture.height = Math.round(h * ratio);
    var pen = picture.getContext("2d");
    pen.setTransform(picture.width / (count * span + 2 * EDGE), 0, 0, picture.height / h, 0, 0);
    pen.lineWidth = h < 60 ? 1.55 : 2.25;
    pen.lineCap = pen.lineJoin = "round";
    pen.shadowBlur = ink.glow * ratio;
    line(pen, ink, trace, h, span, EDGE, 0, count, false);
    trace.strip = picture;
    trace.stripKey = key;
    trace.stripInk = ink;
    return picture;
  }
  // Gives back whether this trace moves, so needs the next frame too.
  function draw(trace, now) {
    var canvas = trace.canvas;
    var ratio = window.devicePixelRatio || 1;
    var w = canvas.clientWidth;
    var h = canvas.clientHeight;
    if (!w || !h) return false;
    if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(h * ratio)) {
      canvas.width = Math.round(w * ratio);
      canvas.height = Math.round(h * ratio);
      trace.drawnStill = false;
    }
    var resting = still || trace.down || trace.paused;
    if (resting && trace.drawnStill) return false;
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
      return false;
    }
    var count = trace.checks.length;
    var span = tip / Math.max(4, Math.min(10, Math.round(w / 80)));
    if (still) {
      // Standing still, all of the beats have been drawn.
      line(pen, ink, trace, h, span, tip - count * span, Math.max(0, count - 1 - Math.ceil(tip / span)), count, true);
      pen.beginPath();
      pen.arc(tip, base, dot, 0, 2 * Math.PI);
      pen.fill();
      return false;
    }
    // How many beats have been drawn so far.
    var progress = trace.start + now * trace.perSecond;
    var newest = Math.floor(progress);
    var picture = strip(trace, ink, h, span, ratio);
    var size = canvas.width / w;
    pen.save();
    pen.shadowBlur = 0; // the picture has its glow already
    pen.beginPath();
    pen.rect(0, 0, tip, h);
    pen.clip();
    var turn = count * span;
    for (var x = tip - (((progress + trace.shift) % count + count) % count) * span; x > -turn; x -= turn) {
      // On whole pixels: sharp, and a plain copy for the browser.
      pen.drawImage(picture, Math.round((x - EDGE) * size) / size, 0, turn + 2 * EDGE, h);
    }
    pen.restore();
    var letter = trace.checks[((newest + trace.shift) % count + count) % count];
    var mark = letter.toLowerCase();
    var gap = letter !== mark || ((newest + trace.shift) % count + count) % count === 0 ? GAP : 0;
    var done = progress - newest;
    if (done > gap) {
      colour(mark);
      pen.beginPath();
      pen.arc(tip, heightAt(SHAPES[mark], (done - gap) / (1 - gap), base, h * 0.62), dot, 0, 2 * Math.PI);
      pen.fill();
    }
    return true;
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
  // One drawing loop, however often it is asked for: it runs while something
  // moves and stops when nothing does.
  // Thirty pictures a second is smooth for a line this slow (as for the globe).
  var OFTEN = 32;
  var SELDOM = 250; // four a second, and never fewer by choice
  var wait = OFTEN;
  var cost = 0; // how long one picture keeps this device busy, evened out
  var drew = 0; // when the last moving picture was drawn, until it is timed
  // How much a device can take is measured, not guessed from the number of
  // checks (#611): the next frame comes late when a picture is hard work. It
  // gets a rest of half as long as each picture takes, so other things on the
  // page keep their turn. Up to 40 ms is no sign of trouble (some screens show
  // only thirty a second), and one long wait, such as a computer that slept,
  // counts for little.
  function pace(took) {
    took = Math.min(took, SELDOM);
    cost = cost ? cost + (took - cost) / 5 : took;
    wait = cost > 40 ? Math.min(SELDOM, cost * 1.5) : OFTEN;
  }
  var last = 0;
  var fresh = false; // asked for by something else than the last frame
  var queued = false;
  function wake() {
    fresh = true;
    next();
  }
  function next() {
    if (queued || document.hidden) return;
    queued = true;
    requestAnimationFrame(frame);
  }
  function frame(ms) {
    queued = false;
    if (drew) {
      pace(ms - drew);
      drew = 0;
    }
    if (!fresh && ms - last < wait - 2) return next();
    fresh = false;
    last = ms;
    var now = ms / 1000;
    var moving = false;
    traces.forEach(function (trace) { if (trace.seen && draw(trace, now)) moving = true; });
    if (!moving) return;
    drew = ms;
    next();
  }
  function repaint() {
    paint = null;
    traces.forEach(function (trace) { trace.drawnStill = false; });
    wake();
  }
  document.querySelectorAll(".monitor-row").forEach(traceRow);
  wake();
  document.addEventListener("visibilitychange", function () {
    drew = 0; // the time away says nothing about the device
    wake();
  });
  window.addEventListener("resize", wake);
  // Light turns dark, by the device or the button at the top: read the
  // colours again.
  if (window.matchMedia) {
    window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", repaint);
  }
  if (window.MutationObserver) {
    new MutationObserver(repaint).observe(root, { attributes: true, attributeFilter: ["data-mode"] });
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
    if (document.startViewTransition && !still && !document.documentElement.classList.contains("a11y-calm")) document.startViewTransition(work);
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
      wake();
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
        wake();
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
      wake();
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
          trace.drawnStill = false;
        });
      });
      [".monitor-counts", ".monitor-round"].forEach(function (part) {
        var now = split.querySelector(part);
        var fresh = next.querySelector(part);
        if (now && fresh) now.replaceWith(document.importNode(fresh, true));
      });
      if (changes.length) say(changes.join(" "));
      wake();
    }).catch(function () {});
  }
  setInterval(refresh, 60000);
})();
