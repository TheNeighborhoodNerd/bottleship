// Network → My diagram: drag a device, or focus it and press the arrow keys.
// The position is saved when the drag ends (or after the last key press).
// The wheel or a two-finger pinch zooms in steps (whole, 2x, 4x); the Zoom
// links on the page do the same without this script.
// Without this script the numbers under the diagram do the same.
(function () {
  "use strict";
  var figure = document.querySelector("figure.diagram");
  if (!figure) { return; }
  var svg = figure.querySelector("svg");
  var url = figure.getAttribute("data-save");
  var W = 1000, H = 600;
  var STEPS = [1, 2, 4];
  function clamp(v, max) { return Math.max(0, Math.min(max, Math.round(v))); }
  // A point on the screen as a point on the canvas, at whatever zoom.
  function toCanvas(clientX, clientY) {
    var matrix = svg.getScreenCTM();
    if (!matrix) { return null; }
    var point = svg.createSVGPoint();
    point.x = clientX; point.y = clientY;
    var inside = point.matrixTransform(matrix.inverse());
    return { x: inside.x, y: inside.y };
  }
  function labelsMove(mac, x, y) {
    // A label sits in the middle of its line: move it when an end moves.
    svg.querySelectorAll("g.diagram-link-label").forEach(function (label) {
      var from = label.getAttribute("data-from"), to = label.getAttribute("data-to");
      if (from !== mac && to !== mac) { return; }
      var line = null;
      svg.querySelectorAll("line").forEach(function (candidate) {
        if (candidate.getAttribute("data-from") === from && candidate.getAttribute("data-to") === to) { line = candidate; }
      });
      if (!line) { return; }
      var mx = Math.round((+line.getAttribute("x1") + +line.getAttribute("x2")) / 2);
      var my = Math.round((+line.getAttribute("y1") + +line.getAttribute("y2")) / 2);
      label.setAttribute("transform", "translate(" + mx + " " + my + ")");
    });
  }
  function place(node, x, y) {
    node.setAttribute("data-x", String(x));
    node.setAttribute("data-y", String(y));
    node.setAttribute("transform", "translate(" + x + " " + y + ")");
    // The lines that end here follow.
    var mac = node.getAttribute("data-mac");
    svg.querySelectorAll("line").forEach(function (line) {
      if (line.getAttribute("data-from") === mac) { line.setAttribute("x1", x); line.setAttribute("y1", y); }
      if (line.getAttribute("data-to") === mac) { line.setAttribute("x2", x); line.setAttribute("y2", y); }
    });
    labelsMove(mac, x, y);
  }
  function save(node) {
    var body = new URLSearchParams();
    body.set("do", "move");
    body.set("ajax", "1");
    body.set("mac", node.getAttribute("data-mac"));
    body.set("x", node.getAttribute("data-x"));
    body.set("y", node.getAttribute("data-y"));
    fetch(url, { method: "POST", credentials: "same-origin", body: body }).catch(function () {});
  }

  // Zoom: the view box in steps, kept inside the canvas, centred on a point.
  function stepOf() {
    var width = svg.viewBox.baseVal.width || W;
    return Math.max(0, STEPS.indexOf(Math.round(W / width)));
  }
  function zoomTo(step, centreX, centreY) {
    step = Math.max(0, Math.min(STEPS.length - 1, step));
    var width = W / STEPS[step], height = H / STEPS[step];
    var x = Math.max(0, Math.min(W - width, Math.round(centreX - width / 2)));
    var y = Math.max(0, Math.min(H - height, Math.round(centreY - height / 2)));
    svg.setAttribute("viewBox", x + " " + y + " " + width + " " + height);
  }
  function zoomBy(direction, clientX, clientY) {
    var at = toCanvas(clientX, clientY);
    if (!at) { return; }
    zoomTo(stepOf() + direction, at.x, at.y);
  }
  var lastWheel = 0;
  svg.addEventListener("wheel", function (event) {
    event.preventDefault();
    var now = Date.now();
    if (now - lastWheel < 180) { return; }
    lastWheel = now;
    zoomBy(event.deltaY < 0 ? 1 : -1, event.clientX, event.clientY);
  }, { passive: false });

  // Pinch: two fingers apart or together change the step.
  var fingers = {}, pinchFrom = 0;
  function fingerList() { return Object.keys(fingers).map(function (id) { return fingers[id]; }); }
  function gap() {
    var two = fingerList();
    return two.length === 2 ? Math.hypot(two[0].x - two[1].x, two[0].y - two[1].y) : 0;
  }
  svg.addEventListener("pointerdown", function (event) {
    fingers[event.pointerId] = { x: event.clientX, y: event.clientY };
    if (Object.keys(fingers).length === 2) { pinchFrom = gap(); }
  });
  svg.addEventListener("pointermove", function (event) {
    if (!fingers[event.pointerId]) { return; }
    fingers[event.pointerId] = { x: event.clientX, y: event.clientY };
    if (Object.keys(fingers).length !== 2 || pinchFrom <= 0) { return; }
    var now = gap(), two = fingerList();
    if (now > pinchFrom * 1.4) {
      zoomBy(1, (two[0].x + two[1].x) / 2, (two[0].y + two[1].y) / 2); pinchFrom = now;
    } else if (now < pinchFrom / 1.4) {
      zoomBy(-1, (two[0].x + two[1].x) / 2, (two[0].y + two[1].y) / 2); pinchFrom = now;
    }
  });
  function lift(event) { delete fingers[event.pointerId]; pinchFrom = 0; }
  svg.addEventListener("pointerup", lift);
  svg.addEventListener("pointercancel", lift);

  var dragging = null, moved = false, timer = null;
  svg.querySelectorAll("g.diagram-node").forEach(function (node) {
    node.addEventListener("pointerdown", function (event) {
      if (Object.keys(fingers).length > 1) { return; }
      dragging = node; moved = false;
      node.setPointerCapture(event.pointerId);
    });
    node.addEventListener("pointermove", function (event) {
      if (dragging !== node || Object.keys(fingers).length > 1) { return; }
      var at = toCanvas(event.clientX, event.clientY);
      if (!at) { return; }
      moved = true;
      place(node, clamp(at.x, W), clamp(at.y, H));
    });
    node.addEventListener("pointerup", function () {
      if (dragging === node && moved) { save(node); }
      dragging = null;
    });
    // A drag is not a click on the link.
    node.parentNode.addEventListener("click", function (event) {
      if (moved) { event.preventDefault(); moved = false; }
    });
    node.addEventListener("keydown", function (event) {
      var step = event.shiftKey ? 50 : 10, x = +node.getAttribute("data-x"), y = +node.getAttribute("data-y");
      if (event.key === "ArrowLeft") { x -= step; }
      else if (event.key === "ArrowRight") { x += step; }
      else if (event.key === "ArrowUp") { y -= step; }
      else if (event.key === "ArrowDown") { y += step; }
      else { return; }
      event.preventDefault();
      place(node, clamp(x, W), clamp(y, H));
      clearTimeout(timer);
      timer = setTimeout(function () { save(node); }, 400);
    });
  });
})();
