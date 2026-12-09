// Settings → Machines → a container's logs (step 44c): asks for new lines
// every 5 seconds while the page is open. Without it, the Refresh button does
// the same. Text only (textContent): nothing from a log becomes HTML.
(function () {
  "use strict";
  var list = document.getElementById("log-lines");
  if (!list) { return; }
  var stopped = document.getElementById("log-stopped");
  var source = list.getAttribute("data-source");
  // Nanoseconds, kept as text (too big for a JavaScript number).
  var since = list.getAttribute("data-since") || "0";
  var busy = false;
  var failures = 0;
  var timer = null;
  function add(line) {
    var item = document.createElement("li");
    item.className = "log-" + line.level;
    var time = document.createElement("span");
    time.className = "log-time";
    time.textContent = line.time;
    item.appendChild(time);
    item.appendChild(document.createTextNode(" " + line.text));
    // What a known line means (#31), as the page draws it. Text only.
    if (line.help) {
      var help = document.createElement("details");
      help.className = "log-help";
      var summary = document.createElement("summary");
      summary.textContent = (list.getAttribute("data-help-summary") || "") + " " + line.help.title;
      help.appendChild(summary);
      var means = document.createElement("p");
      means.textContent = line.help.means;
      help.appendChild(means);
      var tryIt = document.createElement("p");
      var label = document.createElement("strong");
      label.textContent = list.getAttribute("data-help-try") || "";
      tryIt.appendChild(label);
      tryIt.appendChild(document.createTextNode(" " + line.help.try));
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
          // A passing problem (busy, a moment offline) is tried again a few
          // times before giving up.
          failures += 1;
          if (failures >= 4) { stop(data.error); }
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
