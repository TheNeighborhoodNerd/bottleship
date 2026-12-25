// Find on the drawn map (#594): searches names, addresses, makers, services
// and ports, says what matched, and moves the map to each result (arrow keys
// or a click). `network-graph.js` does the moving (`netFind` on the map).
// Words are read from the page; results are built as nodes, never as HTML.
(function () {
  "use strict";
  var root = document.querySelector("[data-net-graph]");
  var box = root && root.querySelector("[data-net-find]");
  var map = root && root.netFind;
  if (!box || !map) return;
  var all;
  try { all = JSON.parse(box.querySelector("[data-net-find-data]").textContent); } catch (e) { return; }
  var input = box.querySelector("input"), list = box.querySelector("ul");
  var word = function (key) { return box.getAttribute("data-" + key) || ""; };
  var found = [], at = -1;

  // Every fact of a device that can be searched: [what it is, its words].
  var facts = function (d) {
    var out = [[word("name"), d.name]];
    (d.ips || []).forEach(function (ip) { out.push([word("address"), ip]); });
    out.push([word("mac"), d.id]);
    if (d.host) out.push([word("host"), d.host]);
    if (d.maker) out.push([word("maker"), d.maker]);
    if (d.model) out.push([word("model"), d.model]);
    (d.ports || []).forEach(function (p) {
      out.push([word("service"), p[1]]);
      out.push([word("port"), p[0] + " (" + p[1] + ")", String(p[0])]);
    });
    return out;
  };
  // A port is matched by its whole number only, so "22" is not port 2200.
  var matched = function (d, q) {
    var every = facts(d);
    for (var i = 0; i < every.length; i++) {
      var f = every[i];
      if (f.length > 2 ? f[2] === q : String(f[1]).toLowerCase().indexOf(q) >= 0) return f;
    }
    return null;
  };
  var close = function () {
    list.hidden = true;
    input.setAttribute("aria-expanded", "false");
    input.removeAttribute("aria-activedescendant");
  };
  var line = function (tag, text, into) {
    var node = document.createElement(tag);
    node.textContent = text;
    into.appendChild(node);
    return node;
  };
  var search = function () {
    var q = input.value.trim().toLowerCase();
    found = [];
    at = -1;
    list.textContent = "";
    input.removeAttribute("aria-activedescendant");
    if (!q) { close(); return; }
    var filtered = box.hasAttribute("data-filtered");
    all.forEach(function (d) {
      var hit = matched(d, q);
      if (!hit) return;
      var here = map.has(d.id);
      // Off the map: hidden by the Show filter, or (looking at the past) not
      // there yet, and then it isn't listed.
      if (!here && !filtered) return;
      found.push({ d: d, hit: hit, here: here });
    });
    var count = found.length === 0 ? word("none") : found.length === 1 ? word("one") : word("many").split("{}").join(String(found.length));
    var head = line("li", count, list);
    head.className = "net-find-count";
    head.setAttribute("role", "status");
    found.forEach(function (one, i) {
      var li = line("li", "", list);
      li.id = "net-find-" + i;
      li.setAttribute("role", "option");
      li.setAttribute("aria-selected", "false");
      line("strong", one.d.name, li);
      var more = one.hit[0] + ": " + one.hit[1];
      if (!one.here) more += " · " + word("hidden");
      else if (!map.online(one.d.id)) more += " · " + word("offline");
      line("small", more, li);
      // Keeps the caret in the box.
      li.addEventListener("pointerdown", function (e) { e.preventDefault(); });
      li.addEventListener("click", function () { if (go(i)) close(); });
    });
    list.hidden = false;
    input.setAttribute("aria-expanded", "true");
  };
  // Everyone shown, with this device found: for one the filter hides.
  var showEveryone = function (id) {
    var url = new URL(box.getAttribute("data-all"), window.location.href);
    url.searchParams.set("find", id);
    window.location.assign(url.href);
  };
  var go = function (i) {
    at = (i + found.length) % found.length;
    Array.prototype.forEach.call(list.querySelectorAll('[role="option"]'), function (li, n) {
      li.setAttribute("aria-selected", n === at ? "true" : "false");
      if (n !== at) return;
      input.setAttribute("aria-activedescendant", li.id);
      // Within the list only: the page stays where it is.
      if (li.offsetTop < list.scrollTop) list.scrollTop = li.offsetTop;
      else if (li.offsetTop + li.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = li.offsetTop + li.offsetHeight - list.clientHeight;
    });
    if (!found[at].here) return false;
    map.show(found[at].d.id);
    return true;
  };
  var choose = function (i) {
    var id = found[(i + found.length) % found.length].d.id;
    if (go(i)) close();
    else showEveryone(id);
  };
  input.addEventListener("input", search);
  input.addEventListener("focus", function () { if (input.value) search(); });
  input.addEventListener("blur", close);
  input.addEventListener("keydown", function (e) {
    if ((e.key === "ArrowDown" || e.key === "ArrowUp") && found.length) {
      e.preventDefault();
      list.hidden = false;
      input.setAttribute("aria-expanded", "true");
      go(e.key === "ArrowDown" ? at + 1 : at < 0 ? found.length - 1 : at - 1);
    } else if (e.key === "Enter" && found.length) {
      e.preventDefault();
      choose(Math.max(at, 0));
    } else if (e.key === "Escape") {
      // The map's own Escape closes its card; this one only clears the box.
      e.preventDefault();
      e.stopPropagation();
      input.value = "";
      found = [];
      close();
      input.blur();
    }
  });
  // A click on a hidden match shows everyone.
  list.addEventListener("click", function (e) {
    var li = e.target.closest('[role="option"]');
    if (!li) return;
    var i = Number(li.id.slice("net-find-".length));
    if (found[i] && !found[i].here) showEveryone(found[i].d.id);
  });
  // "/" goes to the box, unless something is being typed or a panel is open.
  document.addEventListener("keydown", function (e) {
    if (e.key !== "/" || e.ctrlKey || e.metaKey || e.altKey || root.hidden) return;
    var on = document.activeElement;
    if (on && (on.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(on.tagName))) return;
    if (document.querySelector("dialog[open]")) return;
    e.preventDefault();
    input.focus();
  });
  var asked = new URLSearchParams(window.location.search).get("find");
  if (asked && map.has(asked)) map.show(asked);
})();
