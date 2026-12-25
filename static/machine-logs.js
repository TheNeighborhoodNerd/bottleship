// ---- merge:start (no page in it: tests/js/log_merge.test.mjs runs just this part)
// Several logs read together, each loaded older in pages. Times are nanoseconds kept as text
// (a number this big loses digits): the longer is the later.
var bsLogMerge = (function () {
  "use strict";
  function order(x, y) { return x.length - y.length || (x < y ? -1 : x > y ? 1 : 0); }
  // state: per source { oldest: the oldest time it holds, more: whether older lines may exist }.
  // results: per source nothing (not asked), { failed: true }, or { lines: [{ at }], more }
  // (all older than that source's oldest). Gives the lines to show, oldest first, and the
  // new state. Nothing older than the page that reaches back least is shown, so no log looks
  // empty over a stretch it only has not loaded yet; what a page held below that line is asked
  // for again, from where the source now stops, so a source's oldest never moves forward and
  // no line is lost or shown twice. A failure changes nothing for its source and holds the
  // others back to where it stops.
  function mergeOlder(state, results) {
    var reach = state.map(function (one, from) {
      var result = results[from];
      if (!result || result.failed) { return one.more ? one.oldest : "0"; }
      var lines = result.lines || [];
      if (!result.more || !lines.length) { return "0"; }
      return lines.reduce(function (least, line) { return order(line.at, least) < 0 ? line.at : least; }, lines[0].at);
    });
    var floor = reach.reduce(function (most, at) { return order(at, most) > 0 ? at : most; }, "0");
    var shown = [];
    var failed = false;
    var next = state.map(function (one, from) {
      var result = results[from];
      if (!result) { return { oldest: one.oldest, more: one.more }; }
      if (result.failed) { failed = true; return { oldest: one.oldest, more: one.more }; }
      var lines = result.lines || [];
      var kept = lines.filter(function (line) { return order(line.at, floor) >= 0; });
      var oldest = one.oldest;
      kept.forEach(function (line) {
        shown.push({ from: from, entry: line });
        if (order(line.at, oldest) < 0) { oldest = line.at; }
      });
      var below = kept.length < lines.length;
      return { oldest: oldest, more: (!!result.more && lines.length > 0) || below };
    });
    shown.sort(function (a, b) { return order(a.entry.at, b.entry.at) || a.from - b.from; });
    return { shown: shown, state: next, failed: failed };
  }
  return { mergeOlder: mergeOlder, order: order };
}());
// ---- merge:end

// Settings → Hosts → a container's logs (step 44c, C6 Task 8): asks for new lines every
// 5 seconds while the page is open, and copies lines or the view's link. Without it, the
// Refresh button does the same. Text only (textContent): nothing from a log becomes HTML.
// The compact bar over a container page's log (Stage 5): a choice applies at once, so the
// Apply button (for the page without a script) goes away. Typing a search still ends with Enter.
(function () {
  "use strict";
  var bar = document.querySelector(".ct-logbar .ct-logform");
  if (!bar) { return; }
  var apply = bar.querySelector("[data-apply]");
  if (apply) { apply.hidden = true; }
  bar.addEventListener("change", function (event) {
    if (event.target.matches("select, input[type=checkbox]")) { bar.submit(); }
  });
}());

(function () {
  "use strict";
  var lists = document.querySelectorAll("ol.log-lines");
  if (!lists.length && !document.querySelector(".lr")) { return; }

  // Copy lines (as shown, one per line) or this view's address. Shown when the page can copy (window.bsCopy, shell.js).
  var copied = document.querySelector(".logs-copied");
  var toast = null;
  var toastTimer = 0;
  function said() {
    if (copied) { copied.textContent = copied.getAttribute("data-copied") || ""; return; }
    // The Logs screen has no place for it: a short note that screen readers say too.
    var holder = document.querySelector("[data-copied-word]");
    var words = holder ? holder.getAttribute("data-copied-word") : "";
    if (!words) { return; }
    if (!toast) {
      toast = document.createElement("div");
      toast.className = "lr-toast";
      toast.setAttribute("role", "status");
      document.body.appendChild(toast);
    }
    toast.textContent = words;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(function () { toast.textContent = ""; }, 1500);
  }
  // The list a button belongs to: its pane's, or the page's one.
  function listFor(button) {
    var pane = button.closest("[data-pane]");
    return pane ? pane.querySelector("ol.log-lines") : lists[0];
  }
  if (window.bsCopy) {
    Array.prototype.forEach.call(document.querySelectorAll("[data-copy]"), function (button) {
      button.hidden = false;
      button.addEventListener("click", function () {
        var list = listFor(button);
        var text = button.getAttribute("data-copy") === "link" || !list
          ? window.location.href
          : Array.prototype.map.call(list.children, function (item) {
            return item.innerText.replace(/\s+$/, "");
          }).join("\n");
        window.bsCopy(text).then(function (copied) { if (copied) { said(); } });
      });
    });
  }

  // One "copy this line" button, moved onto the line under the pointer (or the one that has
  // keyboard focus inside it): no copy of it on every line, and no text of its own, so a
  // copied log never holds it. The whole log's button stays the way to copy by keyboard.
  if (window.bsCopy) {
    Array.prototype.forEach.call(document.querySelectorAll("ol.log-lines[data-copy-line]"), function (list) {
      var one = document.createElement("button");
      one.type = "button";
      one.className = "log-line-copy";
      one.setAttribute("aria-label", list.getAttribute("data-copy-line") || "");
      one.title = list.getAttribute("data-copy-line") || "";
      one.addEventListener("click", function (event) {
        event.stopPropagation();
        var item = one.parentNode;
        if (!item || item.nodeName !== "LI") { return; }
        var text = Array.prototype.map.call(item.childNodes, function (node) {
          return node === one ? "" : (node.innerText !== undefined ? node.innerText : node.textContent);
        }).join("").replace(/\s+$/, "");
        window.bsCopy(text).then(function (copied) { if (copied) { said(); } });
      });
      function put(event) {
        var item = event.target.closest ? event.target.closest("li") : null;
        if (item && item.parentNode === list && one.parentNode !== item) { item.appendChild(one); }
      }
      list.addEventListener("mouseover", put);
      list.addEventListener("focusin", put);
      list.addEventListener("mouseleave", function () { if (one.parentNode) { one.parentNode.removeChild(one); } });
    });
  }

  // Ctrl F (⌘ F) goes to the log search, as in Dozzle; a second press is the browser's own.
  var search = document.getElementById("logs-search") || document.getElementById("ct-search");
  document.addEventListener("keydown", function (event) {
    if (!search || !(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "f") { return; }
    if (document.activeElement === search) { return; }
    event.preventDefault();
    search.focus();
    search.select();
  });

  function follow(list) {
  // A merged view follows several containers into one list.
  var given = list.getAttribute("data-source");
  if (!given) { return; }
  var sources = given.split(" ");
  var names = (list.getAttribute("data-names") || "").split(" ");
  var classes = (list.getAttribute("data-classes") || "").split("|");
  var pane = list.closest("[data-pane]");

  // Live: the newest line is at the bottom, so open there and stay pinned
  // to it while new lines come, unless the person scrolled up to read.
  function atBottom() {
    var box = list.scrollHeight - list.scrollTop - list.clientHeight < 40;
    var page = window.innerHeight + window.scrollY >= document.body.scrollHeight - 80;
    return list.scrollHeight > list.clientHeight ? box : page;
  }
  function toBottom() {
    list.scrollTop = list.scrollHeight;
    if (!pane && list.scrollHeight <= list.clientHeight) { window.scrollTo(0, document.body.scrollHeight); }
  }
  toBottom();
  // The list can still be growing after this (Safari gives it its height in
  // steps), so stay at the newest line until it settles, or the reader does
  // something.
  (function () {
    var height = list.scrollHeight, until = Date.now() + 3000, theirs = false;
    ["wheel", "touchstart", "pointerdown", "keydown"].forEach(function (kind) {
      window.addEventListener(kind, function () { theirs = true; }, { once: true, passive: true, capture: true });
    });
    (function settle() {
      if (theirs || Date.now() > until) { return; }
      if (list.scrollHeight !== height) { height = list.scrollHeight; toBottom(); }
      requestAnimationFrame(settle);
    }());
  }());
  var stopped = pane ? pane.querySelector("[data-stopped]") : document.getElementById("log-stopped");
  // Nanoseconds, kept as text (too big for a JavaScript number).
  var since = (list.getAttribute("data-since") || "0").split(" ");
  var fold = given.indexOf("&fold=0") < 0;
  var busy = false;
  var failures = 0;
  var active = true;

  function span(className, text) {
    var part = document.createElement("span");
    part.className = className;
    part.textContent = text;
    return part;
  }
  // One line's pieces: as written, or readable (message, then dimmed key=value).
  function pieces(into, line) {
    if (line.text !== undefined) { into.appendChild(document.createTextNode(line.text)); return; }
    if (line.prefix) { into.appendChild(span("log-prefix", line.prefix)); into.appendChild(document.createTextNode(" ")); }
    if (line.method) { into.appendChild(span("log-method", line.method)); into.appendChild(document.createTextNode(" ")); }
    if (line.message) { into.appendChild(span("log-message", line.message)); }
    if (line.status) {
      var bad = line.status >= 500 ? " log-status-bad" : line.status >= 400 ? " log-status-warn" : "";
      into.appendChild(document.createTextNode(" "));
      into.appendChild(span("log-status" + bad, String(line.status)));
    }
    (line.fields || []).forEach(function (pair) {
      into.appendChild(document.createTextNode(" "));
      var field = span("log-field", "");
      field.appendChild(span("log-key", pair[0] + "="));
      field.appendChild(document.createTextNode(pair[1]));
      into.appendChild(field);
    });
  }
  function make(entry, from) {
    var key = JSON.stringify([from, entry.err, entry.lines]);
    var item = document.createElement("li");
    item.className = entry["class"];
    item.setAttribute("data-key", key);
    if (entry.at) { item.setAttribute("data-at", entry.at); }
    item.setAttribute("data-repeats", String(entry.repeats || 1));
    if (sources.length > 1) {
      item.appendChild(span(classes[from] || "", names[from] || ""));
      item.appendChild(document.createTextNode(" "));
    }
    item.appendChild(span("log-time", entry.time));
    if (entry.err) {
      item.appendChild(document.createTextNode(" "));
      item.appendChild(span("log-stream", "err"));
    }
    item.appendChild(document.createTextNode(" "));
    var text = span("log-text", "");
    pieces(text, entry.lines[0] || { text: "" });
    item.appendChild(text);
    if (entry.repeats > 1) { item.appendChild(span("log-repeats", "×" + entry.repeats)); }
    entry.lines.slice(1).forEach(function (line) {
      var more = span("log-more", "");
      pieces(more, line);
      item.appendChild(more);
    });
    // What a known line means (#31), as the page draws it. Text only.
    if (entry.help) {
      var help = document.createElement("details");
      help.className = "log-help";
      var summary = document.createElement("summary");
      summary.textContent = (list.getAttribute("data-help-summary") || "") + " " + entry.help.title;
      help.appendChild(summary);
      var means = document.createElement("p");
      means.textContent = entry.help.means;
      help.appendChild(means);
      var tryIt = document.createElement("p");
      var label = document.createElement("strong");
      label.textContent = list.getAttribute("data-help-try") || "";
      tryIt.appendChild(label);
      tryIt.appendChild(document.createTextNode(" " + entry.help.try));
      help.appendChild(tryIt);
      item.appendChild(help);
    }
    return item;
  }
  function add(entry, from) {
    var key = JSON.stringify([from, entry.err, entry.lines]);
    var last = list.lastElementChild;
    // The same entry again: one more on its "×N" (Dozzle's folding).
    if (fold && last && last.getAttribute("data-key") === key) {
      var count = (parseInt(last.getAttribute("data-repeats"), 10) || 1) + (entry.repeats || 1);
      last.setAttribute("data-repeats", String(count));
      var badge = last.querySelector(".log-repeats");
      if (!badge) {
        badge = span("log-repeats", "");
        last.querySelector(".log-text").after(badge);
      }
      badge.textContent = "×" + count;
      last.querySelector(".log-time").textContent = entry.time;
      return;
    }
    var item = make(entry, from);
    list.appendChild(item);
  }
  function stop(why) {
    active = false;
    if (stopped) {
      stopped.textContent = stopped.textContent + why;
      stopped.hidden = false;
    }
  }
  // One container after another: Ghostship reads one log at a time.
  function ask(from, got) {
    return fetch(sources[from] + "&since=" + encodeURIComponent(since[from] || "0"), { credentials: "same-origin", cache: "no-store" })
      .then(function (answer) {
        // Not JSON (signed out, say): counts as a failed try.
        var json = (answer.headers.get("content-type") || "").indexOf("application/json") === 0;
        return answer.ok && json ? answer.json() : { error: "" };
      })
      .then(function (data) {
        if (data.error !== undefined) {
          // A passing problem (busy, a moment offline, the container being recreated:
          // it is looked up by name each time, so its new copy is followed) is tried
          // again for a minute before giving up.
          failures += 1;
          if (failures >= 12 * sources.length) { stop(data.error); }
          return;
        }
        failures = 0;
        (data.lines || []).forEach(function (entry) { got.push({ entry: entry, from: from }); });
        if (data.since) { since[from] = data.since; }
      })
      // A fetch that fails outright (the network) must not throw away the
      // lines the other containers already answered with.
      .catch(function () {});
  }
  function tick() {
    if (!active || busy || document.hidden || list.getAttribute("data-paused")) { return Promise.resolve(); }
    busy = true;
    var nearBottom = atBottom();
    var got = [];
    return sources.reduce(function (before, source, from) {
      return before.then(function () { return ask(from, got); });
    }, Promise.resolve())
      .then(function () {
        // By time (nanoseconds as text: the longer is the later).
        got.sort(function (a, b) {
          var x = a.entry.at || "", y = b.entry.at || "";
          return x.length - y.length || (x < y ? -1 : x > y ? 1 : 0);
        });
        got.forEach(function (one) { add(one.entry, one.from); });
        while (list.children.length > 1000 + olderLoaded) { list.removeChild(list.firstChild); }
        if (nearBottom && got.length) { toBottom(); }
      })
      .catch(function () {})
      .then(function () { busy = false; });
  }
  // Scrolling up: older lines come in pages, the reader's place kept, up to a limit
  // (then a time range reaches further). One source after another, and none while the
  // tab is hidden, like new lines. Only logs the page marked (the Logs screen's).
  var oldest = (list.getAttribute("data-oldest") || "").split(" ");
  var more = (list.getAttribute("data-more") || "").split(" ");
  var held = sources.map(function (_, from) { return { oldest: oldest[from] || "0", more: more[from] === "1" && (oldest[from] || "0") > "0" }; });
  var olderLoaded = 0;
  var MOST_OLDER = 2000;
  var loadingOlder = false;
  var retryAt = 0;
  var failures = 0;
  function loadOlder() {
    if (loadingOlder || busy || document.hidden || !active || olderLoaded >= MOST_OLDER) { return Promise.resolve(); }
    if (Date.now() < retryAt || failures >= 5) { return Promise.resolve(); }
    if (!held.some(function (one) { return one.more; })) { return Promise.resolve(); }
    loadingOlder = true;
    var results = [];
    return sources.reduce(function (before, source, from) {
      return before.then(function () {
        if (!held[from].more) { return; }
        return fetch(source + "&before=" + encodeURIComponent(held[from].oldest), { credentials: "same-origin", cache: "no-store" })
          .then(function (answer) {
            var json = (answer.headers.get("content-type") || "").indexOf("application/json") === 0;
            return answer.ok && json ? answer.json() : { error: "" };
          })
          .then(function (data) {
            if (data.error !== undefined) { results[from] = { failed: true }; return; }
            results[from] = { lines: data.lines || [], more: !!data.more };
          })
          .catch(function () { results[from] = { failed: true }; });
      });
    }, Promise.resolve()).then(function () {
      var merged = bsLogMerge.mergeOlder(held, results);
      held = merged.state;
      if (merged.failed) {
        // Try again on a later scroll up, not at once; a few failures in a row end it.
        failures += 1;
        retryAt = Date.now() + 5000;
      } else {
        failures = 0;
      }
      if (merged.shown.length) {
        var keep = list.scrollHeight - list.scrollTop;
        // Put each line in by time: the opening view can hold a quiet log's older lines
        // among a busy one's newer ones.
        var node = list.firstChild;
        merged.shown.forEach(function (one) {
          while (node && bsLogMerge.order(node.getAttribute("data-at") || "0", one.entry.at || "0") <= 0) { node = node.nextSibling; }
          list.insertBefore(make(one.entry, one.from), node);
        });
        olderLoaded += merged.shown.length;
        list.scrollTop = list.scrollHeight - keep;
      }
    }).catch(function () {}).then(function () { loadingOlder = false; });
  }
  if (held.some(function (one) { return one.more; })) {
    list.addEventListener("scroll", function () {
      if (list.scrollTop < 120 && list.scrollHeight > list.clientHeight) { loadOlder(); }
    });
  }
  return { tick: tick };
  }
  // One loop for every log on the page, one after another (Ghostship reads one log at a
  // time), and none at all while the tab is hidden; coming back asks at once.
  var followers = [];
  Array.prototype.forEach.call(lists, function (list) {
    var one = follow(list);
    if (one) { followers.push(one); }
  });
  if (followers.length) {
    var running = false;
    var round = function () {
      if (running || document.hidden) { return; }
      running = true;
      followers.reduce(function (before, one) {
        return before.then(function () { return one.tick(); });
      }, Promise.resolve()).catch(function () {}).then(function () { running = false; });
    };
    setInterval(round, 5000);
    document.addEventListener("visibilitychange", round);
  }
}());

// The log viewer under Containers: what needs no new page.
(function () {
  "use strict";
  var room = document.querySelector(".lr");
  if (!room) { return; }
  function each(selector, run) { Array.prototype.forEach.call(room.querySelectorAll(selector), run); }

  var form = room.querySelector(".lr-tools");
  var holder = room.querySelector(".lr-panes");
  var form0 = form;

  // The log fills the window to its bottom edge (two rows of two when four are open).
  function fit() {
    if (!holder || window.innerWidth < 1120) { if (holder) { holder.style.blockSize = ""; } return; }
    var top = holder.getBoundingClientRect().top + window.scrollY;
    holder.style.blockSize = Math.max(320, window.innerHeight - top - 16) + "px";
  }
  fit();
  window.addEventListener("resize", fit);
  window.addEventListener("load", fit);
  if (document.fonts && document.fonts.ready) { document.fonts.ready.then(fit); }
  if (form0 && window.ResizeObserver) { new ResizeObserver(fit).observe(form0); }

  // A choice applies at once, so Apply (for the page without a script) goes away.
  // Typing a search still ends with Enter.
  if (form) {
    var apply = form.querySelector("[data-apply]");
    if (apply) { apply.hidden = true; }
    var windowBox = form.querySelector("[data-lr-window]");
    var range = form.querySelector("[data-lr-range]");
    var from = form.querySelector("[name=from]");
    function showRange() {
      if (range && windowBox) { range.hidden = windowBox.value !== "custom"; }
    }
    showRange();
    form.addEventListener("change", function (event) {
      var target = event.target;
      if (target === windowBox) {
        showRange();
        if (windowBox.value === "custom") { if (from) { from.focus(); } return; }
        form.submit();
      } else if (target === from || target.name === "to") {
        if (from && from.value) { form.submit(); }
      } else if (target.matches("[data-lr-auto], [data-lr-box=regex]")) {
        form.submit();
      }
    });
  }

  // The Display menu. Looks that need no new lines apply to every log at once, at once; the
  // ones that change which lines are read (fold, line style, stream, hide) send the form. All
  // are kept in this browser, as a small cookie the server reads (the form says remember=1 for
  // the same, without the script).
  function chosen(name) {
    var one = form && form.querySelector('[data-lr-opt="' + name + '"]:checked');
    return one ? one.value : "";
  }
  function flag(name) { return chosen(name) === "1" ? "1" : "0"; }
  function looks() {
    return "t" + flag("times") + "w" + flag("wrap") + "f" + flag("fold") + "l" + flag("labels") +
      "h" + flag("highlight") + "c" + flag("compact") + "r" + (chosen("style") === "raw" ? "1" : "0") +
      "z" + ({ s: "0", n: "1", l: "2" }[chosen("size")] || "1") + "k" + flag("keys");
  }
  var remembering = Promise.resolve();
  function remember() {
    var body = new URLSearchParams({ lrview: looks() });
    remembering = remembering.then(function () {
      return fetch("/account/view", {
        method: "POST", body: body, credentials: "same-origin", redirect: "manual", keepalive: true,
        headers: { "Content-Type": "application/x-www-form-urlencoded" }
      }).catch(function () {});
    });
  }
  var LOOKS = {
    wrap: { name: "log-lines-wrap", when: true },
    times: { name: "log-lines-no-times", when: false },
    labels: { name: "lr-no-streams", when: false },
    highlight: { name: "lr-plain", when: false },
    compact: { name: "lr-compact", when: true }
  };
  var RELOADS = { fold: true, style: true, stream: true, hide: true };
  if (form) {
    form.addEventListener("change", function (event) {
      var target = event.target;
      var name = target && target.getAttribute ? target.getAttribute("data-lr-opt") : null;
      if (!name) { return; }
      event.stopPropagation();
      if (RELOADS[name]) { form.submit(); return; }
      each("ol.log-lines", function (list) {
        if (LOOKS[name]) { list.classList.toggle(LOOKS[name].name, target.checked === LOOKS[name].when); }
        if (name === "size") {
          list.classList.remove("lr-size-s", "lr-size-l");
          if (target.value === "s") { list.classList.add("lr-size-s"); }
          if (target.value === "l") { list.classList.add("lr-size-l"); }
        }
      });
      if (name === "keys") { keysOn = target.checked; }
      remember();
    }, true);
  }

  // Single-letter keys, only while no field has focus and only when switched on in the menu:
  // D download, C copy, I details, for the log last pointed at or used (the first by default).
  var keysOn = !form || chosen("keys") === "1";
  var current = null;
  each("[data-pane]", function (pane) {
    pane.addEventListener("pointerenter", function () { current = pane; });
    pane.addEventListener("focusin", function () { current = pane; });
  });
  var KEYS = { d: "[data-lr-key=download]", c: '[data-copy="log"]', i: "[data-lr-key=details]" };
  document.addEventListener("keydown", function (event) {
    if (!keysOn || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) { return; }
    var selector = KEYS[event.key];
    if (!selector) { return; }
    var focus = document.activeElement;
    if (focus && (focus.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(focus.nodeName))) { return; }
    var pane = current || room.querySelector("[data-pane]");
    var target = pane && pane.querySelector(selector);
    // A stack read as one log has its download in the toolbar.
    if (!target && event.key === "d" && form) { target = form.querySelector("a[download]"); }
    if (!target || target.hidden) { return; }
    event.preventDefault();
    target.click();
  });

  // Live follows every log; paused stops them all.
  var live = room.querySelector("[data-lr-live]");
  if (live) {
    live.hidden = false;
    live.addEventListener("click", function () {
      var on = live.getAttribute("aria-pressed") !== "true";
      live.setAttribute("aria-pressed", on ? "true" : "false");
      each("ol.log-lines", function (list) {
        if (on) { list.removeAttribute("data-paused"); } else { list.setAttribute("data-paused", "1"); }
      });
    });
  }

  // Clear (in a log's menu) empties that log on screen only.
  each("[data-lr=clear]", function (button) {
    var pane = button.closest("[data-pane]");
    var list = pane && pane.querySelector("ol.log-lines");
    if (!list) { return; }
    button.hidden = false;
    button.addEventListener("click", function () { list.textContent = ""; });
  });

  // A level applies at once.
  var level = room.querySelector("[data-lr-level]");
  if (level) {
    level.addEventListener("change", function () {
      each("ol.log-lines", function (list) {
        list.classList.remove("only-error", "only-warning", "only-info");
        if (level.value) { list.classList.add("only-" + (level.value === "warn" ? "warning" : level.value)); }
      });
    });
  }

  // Find a container in the side list; Ctrl K (⌘ K) goes there.
  var find = room.querySelector("[data-lr-find]");
  if (!find) { return; }
  find.hidden = false;
  find.addEventListener("input", function () {
    var wanted = find.value.trim().toLowerCase();
    each("[data-lr-name]", function (item) {
      item.hidden = item.getAttribute("data-lr-name").toLowerCase().indexOf(wanted) < 0;
    });
  });
  document.addEventListener("keydown", function (event) {
    if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "k") { return; }
    if (document.activeElement === find) { return; }
    event.preventDefault();
    event.stopPropagation();
    find.focus();
    find.select();
  }, true);
}());
