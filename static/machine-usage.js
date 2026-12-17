// Machines → Usage (#519): pointing at one graph marks the same moment on all
// of them, and dragging across one zooms every graph in to that stretch.
// Every graph on the page covers the same stretch of time, so the same share
// of the way across is the same moment. Nothing here changes the page's
// content; without it the graphs are all still there and the "Pick a
// stretch" form does the same job.
(function () {
  "use strict";
  var area = document.querySelector(".usage-graphs");
  if (!area) { return; }
  var NS = "http://www.w3.org/2000/svg";
  var graphs = area.querySelectorAll("svg.machine-graph");
  var from = parseInt(area.getAttribute("data-from"), 10);
  var to = parseInt(area.getAttribute("data-to"), 10);
  var base = area.getAttribute("data-base") || "";
  var MIN_DRAG = 5;          // pixels: less is a click, not a zoom
  var LEAST = 300;           // seconds: the shortest stretch the server draws
  var marks = [];
  var drag = null;
  graphs.forEach(function (svg) {
    var line = document.createElementNS(NS, "line");
    line.setAttribute("class", "graph-mark");
    line.setAttribute("y1", "0");
    line.setAttribute("y2", "120");
    line.setAttribute("aria-hidden", "true");
    line.style.display = "none";
    svg.appendChild(line);
    marks.push(line);
  });
  function show(share) {
    marks.forEach(function (line) {
      var x = String(Math.round(share * 6000) / 10);
      line.setAttribute("x1", x);
      line.setAttribute("x2", x);
      line.style.display = "";
    });
  }
  function hide() {
    marks.forEach(function (line) { line.style.display = "none"; });
  }
  function share(svg, event) {
    var box = svg.getBoundingClientRect();
    if (box.width <= 0) { return null; }
    return Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
  }
  function band(svg) {
    var rect = svg.parentNode.querySelector(".graph-band");
    if (!rect) {
      rect = document.createElement("div");
      rect.className = "graph-band";
      rect.setAttribute("aria-hidden", "true");
      svg.parentNode.appendChild(rect);
    }
    return rect;
  }
  graphs.forEach(function (svg) {
    svg.addEventListener("pointermove", function (event) {
      var at = share(svg, event);
      if (at === null) { return; }
      show(at);
      if (drag && drag.svg === svg) {
        var left = Math.min(drag.share, at), right = Math.max(drag.share, at);
        var rect = band(svg);
        rect.style.left = (left * 100) + "%";
        rect.style.width = ((right - left) * 100) + "%";
        rect.style.display = "block";
      }
    });
    svg.addEventListener("pointerleave", hide);
    svg.addEventListener("pointerdown", function (event) {
      // Ctrl or Cmd leaves dragging alone, like Grafana.
      if (event.ctrlKey || event.metaKey || event.button !== 0) { return; }
      var at = share(svg, event);
      if (at === null) { return; }
      drag = { svg: svg, share: at, x: event.clientX };
      try { svg.setPointerCapture(event.pointerId); } catch (e) { /* no capture: fine */ }
    });
    svg.addEventListener("pointerup", function (event) {
      var started = drag;
      drag = null;
      var rect = svg.parentNode.querySelector(".graph-band");
      if (rect) { rect.style.display = "none"; }
      if (!started || started.svg !== svg || !isFinite(from) || !isFinite(to)) { return; }
      var at = share(svg, event);
      if (at === null || Math.abs(event.clientX - started.x) < MIN_DRAG) { return; }
      var span = to - from;
      var a = Math.round(from + Math.min(started.share, at) * span);
      var b = Math.round(from + Math.max(started.share, at) * span);
      if (b - a < LEAST) { return; }
      window.location.assign(base + "&from=" + a + "&to=" + b);
    });
  });
  document.addEventListener("pointerup", function () { drag = null; });
})();
