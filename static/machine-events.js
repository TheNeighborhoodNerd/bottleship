// Settings → Hosts → a machine's engine events (C5 Task 11): asks for newer events every
// 5 seconds while the page is open, and adds them at the bottom. Text only (textContent):
// nothing from the engine becomes HTML. The search box filters the new ones as the page did.
(function () {
  "use strict";
  var rows = document.getElementById("event-rows");
  if (!rows) { return; }
  var source = rows.getAttribute("data-source");
  var after = rows.getAttribute("data-after") || "0";
  var search = (rows.getAttribute("data-search") || "").toLowerCase();
  var none = document.getElementById("events-none");
  var stopped = document.getElementById("events-stopped");
  var busy = false;
  var failures = 0;
  var timer = null;

  function fits(event) {
    if (!search) { return true; }
    return [event.action, event.name, event.image].some(function (text) {
      return String(text || "").toLowerCase().indexOf(search) !== -1;
    });
  }
  function cell(text, code) {
    var td = document.createElement("td");
    if (code && text) {
      var inner = document.createElement("code");
      inner.textContent = text;
      td.appendChild(inner);
    } else {
      td.textContent = text || "";
    }
    return td;
  }
  function add(event) {
    if (!fits(event)) { return; }
    var tr = document.createElement("tr");
    tr.appendChild(cell(event.time));
    tr.appendChild(cell(event.kind));
    tr.appendChild(cell(event.action, true));
    tr.appendChild(cell(event.name));
    tr.appendChild(cell(event.image, true));
    rows.appendChild(tr);
    if (none) { none.hidden = true; }
  }
  function stop() {
    window.clearInterval(timer);
    if (stopped) { stopped.hidden = false; }
  }
  function tick() {
    if (busy || document.hidden) { return; }
    busy = true;
    fetch(source + "&after=" + encodeURIComponent(after), { credentials: "same-origin", cache: "no-store" })
      .then(function (answer) {
        var json = (answer.headers.get("content-type") || "").indexOf("application/json") === 0;
        return answer.ok && json ? answer.json() : { error: "" };
      })
      .then(function (data) {
        if (data.error !== undefined) {
          failures += 1;
          if (failures >= 12) { stop(); }
          return;
        }
        failures = 0;
        (data.events || []).forEach(add);
        if (data.after) { after = data.after; }
        while (rows.children.length > 1000) { rows.removeChild(rows.firstChild); }
      })
      .catch(function () {})
      .then(function () { busy = false; });
  }
  timer = window.setInterval(tick, 5000);
})();
