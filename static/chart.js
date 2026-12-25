// Shared chart piece (src/web/pieces/chart.rs): pointing at a chart shows
// every line's value at that moment, and marks the same moment on every
// chart of the same group. Keyboard: a chart can take focus, and the left
// and right arrows move the moment. Nothing here changes the page's
// content; without it each chart still shows its lines and its summary.
(function () {
  "use strict";
  var NS = "http://www.w3.org/2000/svg";
  var KB = ["B", "KB", "MB", "GB", "TB", "PB"];
  function bytes(v) {
    var u = 0;
    v = Math.max(0, v);
    while (v >= 1024 && u < KB.length - 1) { v /= 1024; u += 1; }
    return (u === 0 || v >= 100 ? Math.round(v) : v.toFixed(1)) + " " + KB[u];
  }
  function say(unit, v) {
    switch (unit) {
      case "percent": return Math.round(v) + " %";
      case "celsius": return Math.round(v) + " °C";
      case "millis": return Math.round(v) + " ms";
      case "rpm": return Math.round(v) + " rpm";
      case "watts": return Math.round(v) + " W";
      case "count": return String(Math.round(v));
      case "speed": return bytes(v) + "/s";
      case "bytes": return bytes(v);
      default: return plain(v);
    }
  }
  // As the server says it: a small number shows two of its digits.
  function plain(v) {
    var size = Math.abs(v), decimals = 2;
    if (size >= 0.1 || size < 0.000001) return v.toFixed(2);
    for (var least = 0.1; size < least && decimals < 6; least /= 10) decimals += 1;
    return v.toFixed(decimals).replace(/(\.\d\d\d*?)0+$/, "$1");
  }
  function clock(t, span) {
    var d = new Date(t * 1000);
    // A view of ten minutes or less (the 1 minute view) is read to the second.
    if (span <= 600) return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
    return d.toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
  }
  function nearest(points, t) {
    var best = null, gap = Infinity;
    for (var i = 0; i < points.length; i += 1) {
      var g = Math.abs(points[i][0] - t);
      if (g < gap) { gap = g; best = points[i]; }
    }
    return best;
  }
  function bind(group) {
    if (group.getAttribute("data-bound")) { return; }
    group.setAttribute("data-bound", "true");
    var cards = Array.prototype.slice.call(group.querySelectorAll("figure.chart-card"));
    var parts = cards.map(function (card) {
      var svg = card.querySelector("svg.chart-svg");
      var plot = card.querySelector(".chart-plot");
      if (!svg || !plot) { return null; }
      var mark = document.createElementNS(NS, "line");
      mark.setAttribute("class", "chart-mark");
      mark.setAttribute("y1", "0");
      mark.setAttribute("y2", svg.viewBox.baseVal.height || 160);
      mark.style.display = "none";
      svg.appendChild(mark);
      var tip = document.createElement("div");
      tip.className = "chart-tip";
      tip.setAttribute("role", "status");
      tip.hidden = true;
      plot.appendChild(tip);
      var series = [];
      try { series = JSON.parse(card.getAttribute("data-series") || "[]"); } catch (e) { series = []; }
      plot.tabIndex = 0;
      return {
        card: card, svg: svg, plot: plot, mark: mark, tip: tip, series: series,
        from: parseInt(card.getAttribute("data-from"), 10),
        to: parseInt(card.getAttribute("data-to"), 10),
        unit: card.getAttribute("data-unit") || "number"
      };
    }).filter(Boolean);
    var share = null;
    function show(s, owner) {
      share = Math.max(0, Math.min(1, s));
      parts.forEach(function (p) {
        var x = String(Math.round(share * (p.svg.viewBox.baseVal.width || 600) * 10) / 10);
        p.mark.setAttribute("x1", x);
        p.mark.setAttribute("x2", x);
        p.mark.style.display = "";
        if (p !== owner) { p.tip.hidden = true; return; }
        var t = p.from + share * (p.to - p.from);
        var rows = p.series.map(function (s) {
          var hit = nearest(s[1], t);
          return hit ? "<li><span class=\"chart-key chart-s" + (p.series.indexOf(s) % 6 + 1) +
            (Math.floor(p.series.indexOf(s) / 6) % 2 ? " chart-dash" : "") + "\"></span>" +
            s[0].replace(/[&<>"]/g, "") + " <strong>" + say(p.unit, hit[1]) + "</strong></li>" : "";
        }).join("");
        p.tip.innerHTML = "<p>" + clock(t, p.to - p.from) + "</p><ul>" + rows + "</ul>";
        p.tip.hidden = false;
        p.tip.style.insetInlineStart = (share > 0.6 ? "auto" : "calc(" + (share * 100) + "% + 0.75rem)");
        p.tip.style.insetInlineEnd = (share > 0.6 ? "calc(" + ((1 - share) * 100) + "% + 0.75rem)" : "auto");
      });
    }
    function hide() {
      share = null;
      parts.forEach(function (p) { p.mark.style.display = "none"; p.tip.hidden = true; });
    }
    parts.forEach(function (p) {
      p.plot.addEventListener("pointermove", function (e) {
        var box = p.svg.getBoundingClientRect();
        if (box.width > 0) { show((e.clientX - box.left) / box.width, p); }
      });
      p.plot.addEventListener("pointerleave", hide);
      p.plot.addEventListener("blur", hide);
      p.plot.addEventListener("keydown", function (e) {
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
          e.preventDefault();
          show((share === null ? 1 : share) + (e.key === "ArrowLeft" ? -0.02 : 0.02), p);
        } else if (e.key === "Escape") { hide(); }
      });
    });
  }
  function bindAll() { document.querySelectorAll(".chart-group").forEach(bind); }
  bindAll();
  // Charts drawn again in place (a board's graph item) get the same hover.
  new MutationObserver(bindAll).observe(document.body, { childList: true, subtree: true });
}());
