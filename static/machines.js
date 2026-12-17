// Keeps the Hosts pages' numbers fresh (#519, task 8). Every ten seconds
// it fetches the page it is on and swaps only the parts marked
// data-live="name", matched by name. The page is read with DOMParser, so
// nothing in it runs.
//
// It leaves a part alone while something in it is being typed into or it
// has an open "More", keeps focus where it was, never
// touches the scroll position, waits while the tab is hidden, and after a
// failed or redirected fetch (signed out, say) says so and tries again.
// Updates also stop after ten minutes with nothing touched, so a page left
// open does not keep an idle sign-in alive. Screen readers are not told of
// number changes: the parts are not live regions.
(function () {
  "use strict";
  var controls = document.querySelector("[data-live-controls]");
  if (!controls || !window.fetch || !window.DOMParser) return;
  // How often: off, 10 s, 30 s or 1 min (C5 Task 15), kept in this browser.
  var CHOICES = [0, 10, 30, 60];
  var KEPT = "bottleship-live-every";
  var every = 10;
  try {
    var kept = parseInt(window.localStorage.getItem(KEPT) || "10", 10);
    if (CHOICES.indexOf(kept) !== -1) every = kept;
  } catch (e) { /* no storage: the usual 10 seconds */ }
  var timer = null;
  var QUIET = 10 * 60 * 1000;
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
    return typing || picked || region.querySelector("details[open]") !== null;
  };
  var swap = function (region, fresh) {
    var now = document.activeElement;
    var at = -1;
    if (now && region.contains(now)) at = Array.prototype.indexOf.call(region.querySelectorAll("*"), now);
    var copy = document.importNode(fresh, true);
    region.replaceWith(copy);
    if (at >= 0) {
      var same = copy.querySelectorAll("*")[at];
      if (same && same.tagName === now.tagName && typeof same.focus === "function") same.focus({ preventScroll: true });
    }
  };

  var tick = function () {
    if (paused || busy || document.hidden) return;
    if (Date.now() - lastTouched > QUIET) { idle = true; show(); return; }
    busy = true;
    fetch(window.location.href, { credentials: "same-origin", cache: "no-store", headers: { Accept: "text/html" } })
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
          if (region.innerHTML !== fresh.innerHTML) swap(region, fresh);
        });
        failed = false;
      })
      .catch(function () { failed = true; })
      .then(function () { busy = false; show(); });
  };

  var start = function () {
    if (timer) window.clearInterval(timer);
    timer = every ? window.setInterval(tick, every * 1000) : null;
  };
  var names = word("every-choices").split("|");
  if (names.length === CHOICES.length) {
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
