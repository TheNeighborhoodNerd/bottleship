// Settings → Hosts → a container's logs (step 44c, C6 Task 8): asks for new lines every
// 5 seconds while the page is open, and copies lines or the view's link. Without it, the
// Refresh button does the same. Text only (textContent): nothing from a log becomes HTML.
(function () {
  "use strict";
  var list = document.getElementById("log-lines");
  if (!list) { return; }

  // Copy lines (as shown, one per line) or this view's address. Shown only with a clipboard.
  var copied = document.querySelector(".logs-copied");
  function said() {
    if (copied) { copied.textContent = copied.getAttribute("data-copied") || ""; }
  }
  if (navigator.clipboard) {
    Array.prototype.forEach.call(document.querySelectorAll("[data-copy]"), function (button) {
      button.hidden = false;
      button.addEventListener("click", function () {
        var text = button.getAttribute("data-copy") === "link"
          ? window.location.href
          : Array.prototype.map.call(list.children, function (item) {
            return item.innerText.replace(/\s+$/, "");
          }).join("\n");
        navigator.clipboard.writeText(text).then(said, function () {});
      });
    });
  }

  // Ctrl F (⌘ F) goes to the log search, as in Dozzle; a second press is the browser's own.
  var search = document.getElementById("logs-search");
  document.addEventListener("keydown", function (event) {
    if (!search || !(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "f") { return; }
    if (document.activeElement === search) { return; }
    event.preventDefault();
    search.focus();
    search.select();
  });

  var source = list.getAttribute("data-source");
  if (!source) { return; }
  var stopped = document.getElementById("log-stopped");
  // Nanoseconds, kept as text (too big for a JavaScript number).
  var since = list.getAttribute("data-since") || "0";
  var fold = source.indexOf("&fold=0") < 0;
  var busy = false;
  var failures = 0;
  var timer = null;

  function span(className, text) {
    var part = document.createElement("span");
    part.className = className;
    part.textContent = text;
    return part;
  }
  // One line's pieces: as written, or readable (message, then dimmed key=value).
  function pieces(into, line) {
    if (line.text !== undefined) { into.appendChild(document.createTextNode(line.text)); return; }
    if (line.prefix) { into.appendChild(span("log-prefix", line.prefix)); into.appendChild(document.createTextNode(" ")); }
    if (line.method) { into.appendChild(span("log-method", line.method)); into.appendChild(document.createTextNode(" ")); }
    if (line.message) { into.appendChild(span("log-message", line.message)); }
    if (line.status) {
      var bad = line.status >= 500 ? " log-status-bad" : line.status >= 400 ? " log-status-warn" : "";
      into.appendChild(document.createTextNode(" "));
      into.appendChild(span("log-status" + bad, String(line.status)));
    }
    (line.fields || []).forEach(function (pair) {
      into.appendChild(document.createTextNode(" "));
      var field = span("log-field", "");
      field.appendChild(span("log-key", pair[0] + "="));
      field.appendChild(document.createTextNode(pair[1]));
      into.appendChild(field);
    });
  }
  function add(entry) {
    var key = JSON.stringify([entry.err, entry.lines]);
    var last = list.lastElementChild;
    // The same entry again: one more on its "×N" (Dozzle's folding).
    if (fold && last && last.getAttribute("data-key") === key) {
      var count = (parseInt(last.getAttribute("data-repeats"), 10) || 1) + (entry.repeats || 1);
      last.setAttribute("data-repeats", String(count));
      var badge = last.querySelector(".log-repeats");
      if (!badge) {
        badge = span("log-repeats", "");
        last.querySelector(".log-text").after(badge);
      }
      badge.textContent = "×" + count;
      last.querySelector(".log-time").textContent = entry.time;
      return;
    }
    var item = document.createElement("li");
    item.className = entry["class"];
    item.setAttribute("data-key", key);
    item.setAttribute("data-repeats", String(entry.repeats || 1));
    item.appendChild(span("log-time", entry.time));
    if (entry.err) {
      item.appendChild(document.createTextNode(" "));
      item.appendChild(span("log-stream", "err"));
    }
    item.appendChild(document.createTextNode(" "));
    var text = span("log-text", "");
    pieces(text, entry.lines[0] || { text: "" });
    item.appendChild(text);
    if (entry.repeats > 1) { item.appendChild(span("log-repeats", "×" + entry.repeats)); }
    entry.lines.slice(1).forEach(function (line) {
      var more = span("log-more", "");
      pieces(more, line);
      item.appendChild(more);
    });
    // What a known line means (#31), as the page draws it. Text only.
    if (entry.help) {
      var help = document.createElement("details");
      help.className = "log-help";
      var summary = document.createElement("summary");
      summary.textContent = (list.getAttribute("data-help-summary") || "") + " " + entry.help.title;
      help.appendChild(summary);
      var means = document.createElement("p");
      means.textContent = entry.help.means;
      help.appendChild(means);
      var tryIt = document.createElement("p");
      var label = document.createElement("strong");
      label.textContent = list.getAttribute("data-help-try") || "";
      tryIt.appendChild(label);
      tryIt.appendChild(document.createTextNode(" " + entry.help.try));
      help.appendChild(tryIt);
      item.appendChild(help);
    }
    list.appendChild(item);
  }
  function stop(why) {
    if (timer) { clearInterval(timer); timer = null; }
    if (stopped) {
      stopped.textContent = stopped.textContent + why;
      stopped.hidden = false;
    }
  }
  function tick() {
    if (busy || document.hidden) { return; }
    busy = true;
    var nearBottom = window.innerHeight + window.scrollY >= document.body.scrollHeight - 80;
    fetch(source + "&since=" + encodeURIComponent(since), { credentials: "same-origin", cache: "no-store" })
      .then(function (answer) {
        // Not JSON (signed out, say): counts as a failed try.
        var json = (answer.headers.get("content-type") || "").indexOf("application/json") === 0;
        return answer.ok && json ? answer.json() : { error: "" };
      })
      .then(function (data) {
        if (data.error !== undefined) {
          // A passing problem (busy, a moment offline, the container being recreated:
          // it is looked up by name each time, so its new copy is followed) is tried
          // again for a minute before giving up.
          failures += 1;
          if (failures >= 12) { stop(data.error); }
          return;
        }
        failures = 0;
        (data.lines || []).forEach(add);
        if (data.since) { since = data.since; }
        while (list.children.length > 1000) { list.removeChild(list.firstChild); }
        if (nearBottom && data.lines && data.lines.length) { window.scrollTo(0, document.body.scrollHeight); }
      })
      .catch(function () {})
      .then(function () { busy = false; });
  }
  timer = setInterval(tick, 5000);
}());
