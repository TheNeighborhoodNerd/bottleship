// The Map page (#517): closer, further away, dragging, and a country's name
// and number under the pointer. The server draws the whole map and the list
// beside it has the same numbers, so without this script nothing is missing.
(function () {
  "use strict";
  var stage = document.querySelector("[data-map]");
  var svg = stage && stage.querySelector(".map-page");
  if (!svg) return;

  var whole = svg.getAttribute("data-whole").split(" ").map(Number);
  var target = svg.getAttribute("viewBox").split(" ").map(Number);
  var view = target.slice();
  var still = window.matchMedia("(prefers-reduced-motion: reduce)");
  var rings = svg.querySelectorAll(".map-ring");
  var CLOSEST = whole[2] / 40;
  var flying = 0;

  function show(next) {
    var wide = Math.min(whole[2], Math.max(CLOSEST, next[2]));
    var high = wide * whole[3] / whole[2];
    // Never past the edge of the world.
    var x = Math.min(whole[0] + whole[2] - wide, Math.max(whole[0], next[0]));
    var y = Math.min(whole[1] + whole[3] - high, Math.max(whole[1], next[1]));
    view = [x, y, wide, high];
    svg.setAttribute("viewBox", view.map(function (n) { return n.toFixed(1); }).join(" "));
    // Rings keep their size on the screen.
    rings.forEach(function (ring) { ring.setAttribute("r", (wide / 130).toFixed(1)); });
  }

  function fly(to, ms) {
    cancelAnimationFrame(flying);
    if (still.matches || document.documentElement.classList.contains("a11y-calm")) return show(to);
    var from = view.slice(), start = performance.now();
    function step(now) {
      var t = Math.min(1, Math.max(0, (now - start) / ms));
      var eased = 1 - Math.pow(1 - t, 3);
      show(from.map(function (n, i) { return n + (to[i] - n) * eased; }));
      if (t < 1) flying = requestAnimationFrame(step);
    }
    flying = requestAnimationFrame(step);
  }

  // Closer (by > 1) or further, keeping what is at (at x, at y: 0 to 1) in place.
  function zoomed(by, atX, atY) {
    var wide = Math.min(whole[2], Math.max(CLOSEST, view[2] / by));
    var high = wide * whole[3] / whole[2];
    return [view[0] + (view[2] - wide) * atX, view[1] + (view[3] - high) * atY, wide, high];
  }
  function place(event) {
    var box = svg.getBoundingClientRect();
    return [(event.clientX - box.left) / box.width, (event.clientY - box.top) / box.height];
  }

  var buttons = stage.querySelector(".map-zoom");
  buttons.hidden = false;
  stage.classList.add("map-live");
  buttons.addEventListener("click", function (event) {
    var button = event.target.closest("[data-map-zoom]");
    if (!button) return;
    var what = button.getAttribute("data-map-zoom");
    fly(what === "whole" ? whole : zoomed(what === "in" ? 1.8 : 1 / 1.8, 0.5, 0.5), 250);
  });
  svg.addEventListener("dblclick", function (event) {
    if (event.target.closest("a")) return;
    var at = place(event);
    fly(zoomed(2, at[0], at[1]), 250);
  });
  // Only with Ctrl (or a pinch on a touchpad): a plain wheel scrolls the page.
  svg.addEventListener("wheel", function (event) {
    if (!event.ctrlKey) return;
    event.preventDefault();
    cancelAnimationFrame(flying);
    var at = place(event);
    show(zoomed(Math.exp(-event.deltaY * 0.004), at[0], at[1]));
  }, { passive: false });

  // What the pointer is on says its number at once, instead of the browser's
  // own slow tooltip.
  var said = new Map();
  svg.querySelectorAll("title").forEach(function (title) {
    said.set(title.parentNode, title.textContent);
    title.remove();
  });
  var tip = document.createElement("div");
  tip.className = "map-tip";
  tip.hidden = true;
  tip.setAttribute("aria-hidden", "true");
  stage.append(tip);
  var under = null;
  function point(event) {
    var now = said.has(event.target) ? event.target : null;
    if (now !== under) {
      if (under) under.classList.remove("is-under");
      if (now) now.classList.add("is-under");
      under = now;
      tip.hidden = !now;
      if (now) tip.textContent = said.get(now);
    }
    if (!now) return;
    var box = stage.getBoundingClientRect(), half = tip.offsetWidth / 2 + 4;
    tip.style.left = Math.min(box.width - half, Math.max(half, event.clientX - box.left)) + "px";
    tip.style.top = Math.max(tip.offsetHeight + 18, event.clientY - box.top) + "px";
  }
  function leave() {
    if (under) under.classList.remove("is-under");
    under = null;
    tip.hidden = true;
  }

  var from = null, dragged = false;
  svg.addEventListener("pointerdown", function (event) {
    if (event.button !== 0) return;
    cancelAnimationFrame(flying);
    from = [event.clientX, event.clientY, view[0], view[1]];
    dragged = false;
  });
  svg.addEventListener("pointermove", function (event) {
    if (!from) return point(event);
    var x = event.clientX - from[0], y = event.clientY - from[1];
    // A press that moved a little is still a press on a country.
    if (!dragged && Math.hypot(x, y) < 5) return;
    if (!dragged) {
      dragged = true;
      svg.setPointerCapture(event.pointerId);
      svg.classList.add("is-held");
      leave();
    }
    var scale = view[2] / svg.getBoundingClientRect().width;
    show([from[2] - x * scale, from[3] - y * scale, view[2]]);
  });
  function drop() {
    from = null;
    svg.classList.remove("is-held");
  }
  svg.addEventListener("pointerup", drop);
  svg.addEventListener("pointercancel", drop);
  svg.addEventListener("pointerleave", function () {
    if (!dragged) from = null;
    leave();
  });
  // The links must not be dragged away as links, and a drag is not a press.
  svg.addEventListener("dragstart", function (event) { event.preventDefault(); });
  svg.addEventListener("click", function (event) {
    if (!dragged) return;
    event.preventDefault();
    dragged = false;
  }, true);

  // Opened on a country: start from the whole world and go there.
  if (target[2] < whole[2] && !still.matches) {
    show(whole);
    fly(target, 700);
  }
})();
