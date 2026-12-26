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
      var same = named ? named.querySelector("summary") : copy.querySelectorAll("*")[at];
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

// The box in a list's head ticks every row shown. Delegated, so it still works
// after a live update swaps the list; it stays hidden without this script.
(function () {
  "use strict";
  if (window.bottleshipPickAllStarted) return;
  window.bottleshipPickAllStarted = true;
  document.documentElement.classList.add("can-pick-all");
  document.addEventListener("change", function (event) {
    var all = event.target;
    if (!all || !all.hasAttribute || !all.hasAttribute("data-pick-all")) return;
    var table = all.closest("table");
    if (!table) return;
    table.querySelectorAll("input.pick-box").forEach(function (box) { box.checked = all.checked; });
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
