// A run of updates (#686). The server draws the whole page; this asks for it
// again every second while the run goes on and changes it in place, so bars
// move and what is open, focused, selected or scrolled stays. It also opens
// the block being worked on and folds the one before, unless a person opened
// or closed it, or is busy on the list. Without scripts, a reload does it.
(function () {
  "use strict";
  var run = document.querySelector("[data-run]");
  if (!run || run.hasAttribute("data-finished")) return;
  var EVERY = 1000, STILL = 2000;
  var button = document.querySelector("[data-run-pause]");
  var calm = window.matchMedia("(prefers-reduced-motion: reduce)");
  var mine = {};          // what a person opened or closed, by item
  var stirred = -STILL, pointer = "";
  var paused = false, busy = false, timer = 0, misses = 0, skipped = 0;

  function cards() {
    return Array.prototype.slice.call(run.querySelectorAll("details.run-card"));
  }
  function key(card) { return card.getAttribute("data-item"); }
  var first = cards().filter(function (card) { return card.open; })[0];
  var auto = first ? key(first) : null;

  function stir() { stirred = performance.now(); }
  // A pointer only resting on the list holds nothing up.
  run.addEventListener("pointermove", function (event) {
    var at = event.clientX + "," + event.clientY;
    if (at !== pointer) { pointer = at; stir(); }
  });
  ["pointerdown", "keydown", "wheel"].forEach(function (name) {
    run.addEventListener(name, stir, { passive: true });
  });
  // Opening or closing by hand (a key on a summary clicks it too). Reading
  // the details of a block is opening it by hand.
  run.addEventListener("click", function (event) {
    var summary = event.target.closest("summary");
    if (!summary) return;
    var card = summary.closest("details.run-card");
    if (!card) return;
    mine[key(card)] = summary.parentNode === card ? !card.open : true;
  });

  // Makes `was` read as `now`, keeping every node that can stay. Whether a
  // fold is open is the reader's (and the rule's below), never the server's.
  function same(was, now) {
    if (was.nodeName !== now.nodeName) {
      was.replaceWith(document.importNode(now, true));
      return;
    }
    if (was.nodeType !== 1) {
      if (was.nodeValue !== now.nodeValue) was.nodeValue = now.nodeValue;
      return;
    }
    var fold = was.nodeName === "DETAILS";
    Array.prototype.slice.call(was.attributes).forEach(function (a) {
      if (!now.hasAttribute(a.name) && !(fold && a.name === "open")) was.removeAttribute(a.name);
    });
    Array.prototype.slice.call(now.attributes).forEach(function (a) {
      if (fold && a.name === "open") return;
      if (was.getAttribute(a.name) !== a.value) was.setAttribute(a.name, a.value);
    });
    var old = Array.prototype.slice.call(was.childNodes);
    var fresh = Array.prototype.slice.call(now.childNodes);
    fresh.forEach(function (node, i) {
      if (old[i]) same(old[i], node);
      else was.appendChild(document.importNode(node, true));
    });
    old.slice(fresh.length).forEach(function (node) { node.remove(); });
  }

  function set(card, open) {
    if (card.open === open) return;
    var summary = card.querySelector("summary");
    // Folding must not drop the keyboard's place: it goes to the block's line.
    if (!open && card.contains(document.activeElement) && document.activeElement !== summary) {
      summary.focus({ preventScroll: true });
    }
    var from = card.offsetHeight;
    card.open = open;
    if (!calm.matches && card.animate) {
      card.animate([{ height: from + "px" }, { height: card.offsetHeight + "px" }], 200);
    }
  }

  // The block to have open: the one open now while it works, else the next
  // working one down the list. With none working, nothing changes.
  function arrange() {
    var all = cards();
    var works = all.filter(function (card) { return card.getAttribute("data-kind") === "working"; });
    if (performance.now() - stirred >= STILL && works.length) {
      var holds = works.some(function (card) { return key(card) === auto; });
      if (!holds) {
        var after = works.filter(function (card) { return Number(key(card)) > Number(auto); })[0];
        auto = key(after || works[0]);
      }
    }
    var still = performance.now() - stirred >= STILL;
    all.forEach(function (card) {
      var k = key(card);
      if (k in mine) return;
      if (still) set(card, k === auto);
    });
  }

  function show(page) {
    var fresh = page.querySelector("[data-run]");
    if (!fresh) return false;
    // A text the reader has at its end follows it.
    var ends = Array.prototype.filter.call(run.querySelectorAll("pre"), function (pre) {
      return pre.scrollHeight - pre.scrollTop - pre.clientHeight < 30;
    });
    same(run, fresh);
    arrange();
    ends.forEach(function (pre) { pre.scrollTop = pre.scrollHeight; });
    if (run.hasAttribute("data-finished")) stop();
    return true;
  }

  function note(words) {
    var line = document.querySelector("[data-run-note]");
    if (!line) {
      line = document.createElement("p");
      line.className = "notice notice-important";
      line.setAttribute("role", "status");
      line.setAttribute("data-run-note", "");
      run.before(line);
    }
    line.hidden = !words;
    if (line.textContent !== words) line.textContent = words;
  }

  function give(up) {
    stop();
    note(up);
  }

  function ask() {
    // Nobody looking, nothing asked; after failures, less often.
    if (paused || busy || document.hidden) return;
    if (misses >= 3 && ++skipped % 5) return;
    busy = true;
    fetch(window.location.href, { credentials: "same-origin", cache: "no-store" })
      .then(function (answer) {
        // Signed out, or no longer allowed: stop, and say to reload.
        if (answer.redirected || answer.status === 401 || answer.status === 403 || answer.status === 404) {
          give(run.getAttribute("data-failed"));
          return null;
        }
        if (!answer.ok) throw new Error("status " + answer.status);
        return answer.text();
      })
      .then(function (text) {
        if (text === null) return;
        // The run is forgotten, or this is another page.
        if (!show(new DOMParser().parseFromString(text, "text/html"))) {
          give(run.getAttribute("data-failed"));
          return;
        }
        misses = 0;
        note("");
      })
      .catch(function () {
        misses += 1;
        if (misses >= 3) note(run.getAttribute("data-failed"));
      })
      .then(function () { busy = false; });
  }

  function stop() {
    window.clearInterval(timer);
    if (button) button.hidden = true;
  }

  if (button) {
    button.hidden = false;
    button.addEventListener("click", function () {
      paused = !paused;
      button.textContent = run.getAttribute(paused ? "data-resume" : "data-pause");
      if (!paused) ask();
    });
  }
  timer = window.setInterval(ask, EVERY);
})();
