// Keeps the Hosts pages' numbers fresh (#519, task 8). Every ten seconds
// it fetches the page it is on and swaps only the parts marked
// data-live="name", matched by name. The page is read with DOMParser, so
// nothing in it runs.
//
// It leaves a part alone while something in it is being typed into or it
// has an open "More", keeps focus where it was, never
// touches the scroll position, waits while the tab is hidden, and after a
// failed or redirected fetch (signed out, say) says so and tries again. A page can name
// another address to read instead of its own, with data-source on the controls.
// Updates also stop after ten minutes with nothing touched, so a page left
// open does not keep an idle sign-in alive. Screen readers are not told of
// number changes: the parts are not live regions.
(function () {
  "use strict";
  var controls = document.querySelector("[data-live-controls]");
  if (!controls || !window.fetch || !window.DOMParser) return;
  // A page may include the script twice (its own row and a tab's): one timer is enough.
  if (window.bottleshipLiveStarted) return;
  window.bottleshipLiveStarted = true;
  // How often: off, 10 s, 30 s or 1 min (C5 Task 15), kept in this browser.
  var CHOICES = [0, 10, 30, 60];
  var KEPT = "bottleship-live-every";
  var every = 10;
  try {
    var kept = parseInt(window.localStorage.getItem(KEPT) || "10", 10);
    if (CHOICES.indexOf(kept) !== -1) every = kept;
  } catch (e) { /* no storage: the usual 10 seconds */ }
  // The 1 minute view (data-rapid on the controls) asks every second, stops after two
  // minutes with nothing touched, and leaves the host alone for five seconds after a
  // failed answer. The choice of how often does not apply to it.
  var rapid = controls.hasAttribute("data-rapid");
  if (rapid) every = 1;
  var timer = null;
  var QUIET = (rapid ? 2 : 10) * 60 * 1000;
  var BACKOFF = 5000;
  var calmUntil = 0;
  var paused = false, busy = false, failed = false, idle = false;
  var lastTouched = Date.now();

  var status = document.createElement("span");
  status.className = "live-status";
  var button = document.createElement("button");
  button.type = "button";
  button.className = "button button-secondary";
  var word = function (name) { return controls.getAttribute("data-" + name) || ""; };
  var show = function () {
    button.textContent = paused || idle ? word("resume") : word("pause");
    status.textContent = idle ? word("idle") : failed ? word("failed") : "";
  };
  button.addEventListener("click", function () {
    if (paused || idle) { paused = false; idle = false; lastTouched = Date.now(); tick(); } else { paused = true; }
    show();
  });
  controls.append(button, document.createTextNode(" "), status);
  show();

  ["pointerdown", "keydown", "scroll", "touchstart", "mousemove"].forEach(function (name) {
    window.addEventListener(name, function () { lastTouched = Date.now(); }, { passive: true });
  });

  // A part is left alone while something in it is being typed into, a
  // container in it is ticked, or a "More" in it is open. Focus anywhere else in it is carried over to the
  // same element in the new copy, so a keyboard user keeps their place.
  var busyInside = function (region) {
    var now = document.activeElement;
    var typing = now && region.contains(now) && /^(INPUT|TEXTAREA|SELECT)$/.test(now.tagName);
    // Ticked containers (several at once, C2 task 13) stay ticked.
    var picked = region.querySelector('input[name="pick"]:checked') !== null;
    return typing || picked || region.querySelector("details[open]:not([data-keep])") !== null;
  };
  // A fold marked data-keep (a host's whole message) stays open in the new
  // copy, so the part around it still updates while it is read.
  var fold = function (part, key) {
    return Array.prototype.find.call(part.querySelectorAll("details[data-keep]"), function (one) {
      return one.getAttribute("data-keep") === key;
    });
  };
  var keepOpen = function (region, fresh) {
    region.querySelectorAll("details[data-keep][open]").forEach(function (was) {
      var same = fold(fresh, was.getAttribute("data-keep"));
      if (same) same.open = true;
    });
  };
  var swap = function (region, fresh) {
    var now = document.activeElement;
    var at = -1;
    if (now && region.contains(now)) at = Array.prototype.indexOf.call(region.querySelectorAll("*"), now);
    var copy = document.importNode(fresh, true);
    var kept = now && region.contains(now) && now.closest("details[data-keep]");
    region.replaceWith(copy);
    if (at >= 0) {
      // A fold is found by its name: something may have come in above it.
      var named = kept && fold(copy, kept.getAttribute("data-keep"));
      var pod = now.hasAttribute("data-pod") && Array.prototype.find.call(copy.querySelectorAll("[data-pod]"), function (one) {
        return one.getAttribute("data-pod") === now.getAttribute("data-pod");
      });
      var same = named ? named.querySelector("summary") : pod || copy.querySelectorAll("*")[at];
      if (same && same.tagName === now.tagName && typeof same.focus === "function") same.focus({ preventScroll: true });
    }
  };

  var tick = function () {
    if (paused || busy || document.hidden || Date.now() < calmUntil) return;
    if (Date.now() - lastTouched > QUIET) { idle = true; show(); return; }
    busy = true;
    fetch(controls.getAttribute("data-source") || window.location.href, { credentials: "same-origin", cache: "no-store", headers: { Accept: "text/html" } })
      .then(function (answer) {
        var html = (answer.headers.get("content-type") || "").indexOf("text/html") === 0;
        if (!answer.ok || answer.redirected || !html) throw new Error("not the page");
        return answer.text();
      })
      .then(function (text) {
        var page = new DOMParser().parseFromString(text, "text/html");
        document.querySelectorAll("[data-live]").forEach(function (region) {
          var name = region.getAttribute("data-live");
          var fresh = null;
          page.querySelectorAll("[data-live]").forEach(function (found) {
            if (found.getAttribute("data-live") === name) fresh = found;
          });
          if (!fresh || busyInside(region)) return;
          if (window.bottleshipPods) window.bottleshipPods(fresh);
          keepOpen(region, fresh);
          if (region.innerHTML !== fresh.innerHTML) swap(region, fresh);
        });
        failed = false;
      })
      .catch(function () { failed = true; calmUntil = Date.now() + BACKOFF; })
      .then(function () { busy = false; show(); start(); });
  };

  // A part marked data-live-fast (a container the engine is still stopping, say) is asked
  // about every two seconds, then the usual choice again once the mark is gone. Never when
  // the person turned updates off.
  var FAST = 2;
  var running = -1;
  var cadence = function () {
    if (!every) return 0;
    return document.querySelector("[data-live-fast]") ? Math.min(FAST, every) : every;
  };
  var start = function () {
    var seconds = cadence();
    if (seconds === running && (timer || !seconds)) return;
    if (timer) window.clearInterval(timer);
    running = seconds;
    timer = seconds ? window.setInterval(tick, seconds * 1000) : null;
  };
  var names = word("every-choices").split("|");
  if (!rapid && names.length === CHOICES.length) {
    var label = document.createElement("label");
    var pick = document.createElement("select");
    pick.id = "live-every";
    label.htmlFor = pick.id;
    label.textContent = word("every");
    CHOICES.forEach(function (seconds, at) {
      var option = document.createElement("option");
      option.value = String(seconds);
      option.textContent = names[at];
      option.selected = seconds === every;
      pick.appendChild(option);
    });
    pick.addEventListener("change", function () {
      every = parseInt(pick.value, 10) || 0;
      try { window.localStorage.setItem(KEPT, String(every)); } catch (e) { /* kept for this page only */ }
      start();
    });
    controls.append(document.createTextNode(" "), label, document.createTextNode(" "), pick);
  }
  start();
  document.addEventListener("visibilitychange", function () { if (!document.hidden) tick(); });
})();

// The ticks of a list: the box in its head ticks every row shown, a pod's box
// the pod's containers, and a pod opens and closes. Delegated, so it still works
// after a live update swaps the list. Without this script those two boxes stay
// hidden and every pod is open (the can-pick-all class says it runs).
(function () {
  "use strict";
  if (window.bottleshipPickAllStarted) return;
  window.bottleshipPickAllStarted = true;
  document.documentElement.classList.add("can-pick-all");
  var each = function (part, what, act) { Array.prototype.forEach.call(part.querySelectorAll(what), act); };
  var rowsOf = function (table, pod) {
    return Array.prototype.filter.call(table.querySelectorAll("tr[data-in-pod]"), function (row) { return row.getAttribute("data-in-pod") === pod; });
  };
  var boxesOf = function (rows) {
    return rows.map(function (row) { return row.querySelector("input.pick-box"); }).filter(Boolean);
  };

  // What the person opened or closed on this page, by pod: a new copy of the
  // list is given the same before it is shown.
  var chosen = {};
  var open = function (button, on) {
    button.setAttribute("aria-expanded", String(on));
    rowsOf(button.closest("table"), button.getAttribute("data-pod")).forEach(function (row) { row.classList.toggle("pod-shut", !on); });
  };
  window.bottleshipPods = function (part) {
    each(part, "[data-pod]", function (button) {
      var on = chosen[button.getAttribute("data-pod")];
      if (on !== undefined) open(button, on);
    });
  };

  // A box over several rows is ticked when all of them are, and dashed when
  // some are; a closed pod says how many.
  var over = function (box, boxes) {
    var on = boxes.filter(function (one) { return one.checked; }).length;
    box.checked = on > 0 && on === boxes.length;
    box.indeterminate = on > 0 && on < boxes.length;
    return on;
  };
  var count = function (table) {
    each(table, "[data-pod-pick]", function (box) {
      var row = box.closest("tr"), boxes = boxesOf(rowsOf(table, box.getAttribute("data-pod-pick")));
      var on = over(box, boxes), note = row.querySelector("[data-pod-note]");
      var closed = row.querySelector("[data-pod]").getAttribute("aria-expanded") === "false";
      var said = !on || !closed ? "" : on === boxes.length ? ", " + note.getAttribute("data-all-ticked") : ", " + on + " " + note.getAttribute("data-ticked");
      if (note.lastElementChild.textContent !== said) note.lastElementChild.textContent = said;
    });
    var all = table.querySelector("[data-pick-all]");
    if (all) over(all, Array.prototype.slice.call(table.querySelectorAll("input.pick-box")));
  };
  document.addEventListener("click", function (event) {
    var button = event.target.closest && event.target.closest("[data-pod]");
    if (!button) return;
    var on = button.getAttribute("aria-expanded") === "false";
    chosen[button.getAttribute("data-pod")] = on;
    open(button, on);
    count(button.closest("table"));
  });
  document.addEventListener("change", function (event) {
    var box = event.target;
    var table = box && box.closest && box.closest("table");
    if (!table) return;
    var ticks = null;
    if (box.hasAttribute("data-pick-all")) ticks = Array.prototype.slice.call(table.querySelectorAll("input.pick-box"));
    else if (box.hasAttribute("data-pod-pick")) ticks = boxesOf(rowsOf(table, box.getAttribute("data-pod-pick")));
    else if (!box.classList.contains("pick-box")) return;
    if (ticks) ticks.forEach(function (one) { one.checked = box.checked; });
    count(table);
  });
  // "Select all shown" comes ticked, and a browser puts ticks back when it
  // comes back to a page.
  window.addEventListener("pageshow", function () {
    each(document, "table", function (table) { if (table.querySelector("input.pick-box")) count(table); });
  });

  // An action on containers that are out of sight, in a closed pod, names
  // every container it goes to and asks first.
  document.addEventListener("submit", function (event) {
    var button = event.submitter, ask = button && button.getAttribute("data-ask");
    if (!ask) return;
    var ticked = Array.prototype.filter.call(event.target.elements, function (one) { return one.classList.contains("pick-box") && one.checked; });
    if (!ticked.some(function (one) { return one.closest(".pod-shut"); })) return;
    var names = ticked.map(function (one) {
      var row = one.closest("tr"), host = row.querySelector(".ct-host");
      return row.querySelector(".ct-name").title + (host ? " (" + host.title + ")" : "");
    });
    if (!window.confirm(ask + "\n\n" + names.join("\n"))) event.preventDefault();
  });
})();

// The alerts panel: a slider beside each warning and critical level (the
// number stays the value that is sent), and Esc closes it.
(function () {
  "use strict";
  var sheet = document.querySelector(".host-sheet");
  if (!sheet) { return; }
  Array.prototype.forEach.call(sheet.querySelectorAll("input[name$='_warning'], input[name$='_critical']"), function (number) {
    var slider = document.createElement("input");
    slider.type = "range";
    slider.min = number.min || "1";
    slider.max = number.max || "100";
    slider.value = number.value;
    slider.setAttribute("aria-label", number.getAttribute("aria-label") || "");
    slider.addEventListener("input", function () { number.value = slider.value; });
    number.addEventListener("input", function () { slider.value = number.value; });
    number.after(slider);
  });
  var close = sheet.querySelector("[data-sheet-close]");
  if (close) {
    close.focus({ preventScroll: true });
    document.addEventListener("keydown", function (event) {
      if (event.key === "Escape") { window.location.assign(close.href); }
    });
  }
}());
