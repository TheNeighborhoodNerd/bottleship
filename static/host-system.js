// A host's System tab (0.0.6), system logs: counts the chart after the lines are there,
// follows the newest lines every 3 seconds while asked to, and adds older ones below.
// Every list comes from Bottleship ready made (the same one the page has), read with
// DOMParser; without this script the page still searches, pages back and downloads.
(function () {
  "use strict";
  // New network settings on trial: counts the minute down, looks again while the host is
  // moving to them, and reads the page once more when the minute is over.
  var trial = document.getElementById("sys-trial");
  if (trial) {
    var shown = trial.querySelector(".sys-left");
    var end = Date.now() + Number(trial.getAttribute("data-left")) * 1000;
    var waits = trial.getAttribute("data-waiting") === "true";
    var opened = Date.now();
    var count = window.setInterval(function () {
      var left = Math.max(0, Math.ceil((end - Date.now()) / 1000));
      shown.textContent = Math.floor(left / 60) + ":" + (left % 60 < 10 ? "0" : "") + (left % 60);
      if (left === 0 || (waits && Date.now() - opened > 3000)) {
        window.clearInterval(count);
        window.setTimeout(function () { window.location.reload(); }, left === 0 ? 5000 : 0);
      }
    }, 500);
  }
  var lines = document.getElementById("sys-lines");
  if (!lines) { return; }
  var chart = document.getElementById("sys-chart");
  var follow = document.getElementById("sys-follow");
  var older = document.getElementById("sys-older");
  var none = document.getElementById("sys-none");
  var stopped = document.getElementById("sys-stopped");
  var MOST = 2000;

  function ask(address) {
    return fetch(address, { credentials: "same-origin", cache: "no-store" }).then(function (answer) {
      var html = (answer.headers.get("content-type") || "").indexOf("text/html") === 0;
      if (!answer.ok || answer.redirected || !html) { throw new Error("no answer"); }
      return answer.text();
    }).then(function (text) {
      return new DOMParser().parseFromString(text, "text/html").body.firstElementChild;
    });
  }
  function days() { return lines.querySelectorAll(".sys-day"); }

  if (chart) {
    chart.hidden = false;
    ask(chart.getAttribute("data-source")).then(function (drawn) {
      if (!drawn) { throw new Error("no chart"); }
      chart.replaceChildren(document.importNode(drawn, true));
    }).catch(function () {
      chart.firstElementChild.textContent = chart.getAttribute("data-failed");
    });
  }

  if (older) {
    older.addEventListener("click", function (event) {
      event.preventDefault();
      if (older.getAttribute("aria-busy") === "true") { return; }
      older.setAttribute("aria-busy", "true");
      ask(older.getAttribute("data-source") + encodeURIComponent(lines.getAttribute("data-oldest"))).then(function (more) {
        var mine = days();
        var first = more.querySelector(".sys-day");
        if (first && mine.length && mine[mine.length - 1].getAttribute("data-day") === first.getAttribute("data-day")) {
          first.remove();
        }
        if (more.getAttribute("data-oldest")) { lines.setAttribute("data-oldest", more.getAttribute("data-oldest")); }
        while (more.firstChild) { lines.appendChild(document.importNode(more.removeChild(more.firstChild), true)); }
        older.hidden = more.getAttribute("data-more") !== "true";
      }).catch(function () {
        // Let the link do it: the page says what went wrong.
        window.location.href = older.href;
      }).then(function () { older.removeAttribute("aria-busy"); });
    });
  }

  if (!follow || !chart) { return; }
  var word = follow.querySelector("span");
  var off = word.textContent;
  var source = chart.getAttribute("data-source").replace(/&part=chart$/, "&part=lines");
  var timer = null;
  var busy = false;
  var failures = 0;

  function set(on) {
    window.clearInterval(timer);
    timer = on ? window.setInterval(tick, 3000) : null;
    follow.setAttribute("aria-pressed", on ? "true" : "false");
    word.textContent = on ? follow.getAttribute("data-on") : off;
    if (on) { failures = 0; stopped.hidden = true; tick(); }
  }
  function tick() {
    if (busy || document.hidden) { return; }
    busy = true;
    var newest = lines.getAttribute("data-newest");
    var from = newest ? "&after=" + encodeURIComponent(newest) : "&from=" + encodeURIComponent(lines.getAttribute("data-at"));
    ask(source + from).then(function (fresh) {
      failures = 0;
      if (!fresh.children.length || !timer) { return; }
      var mine = days();
      var theirs = fresh.querySelectorAll(".sys-day");
      if (mine.length && theirs.length && theirs[theirs.length - 1].getAttribute("data-day") === mine[0].getAttribute("data-day")) {
        mine[0].remove();
      }
      if (fresh.getAttribute("data-newest")) { lines.setAttribute("data-newest", fresh.getAttribute("data-newest")); }
      while (fresh.lastChild) { lines.insertBefore(document.importNode(fresh.removeChild(fresh.lastChild), true), lines.firstChild); }
      if (none) { none.hidden = true; }
      if (lines.children.length > MOST) {
        while (lines.children.length > MOST) { lines.removeChild(lines.lastChild); }
        // The oldest shown is no longer the one "Show older" goes on from.
        if (older) { older.hidden = true; }
      }
    }).catch(function () {
      failures += 1;
      if (failures >= 5) { set(false); stopped.hidden = false; }
    }).then(function () { busy = false; });
  }
  follow.hidden = false;
  follow.addEventListener("click", function () { set(timer === null); });
})();
