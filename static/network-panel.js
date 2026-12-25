// The Network page's side panel (Network plan, part 4): a device clicked on
// the map, or in the Clients or Gear table, opens its own page in a panel
// beside the map. Without this script, and for Ctrl, Cmd, Shift, Alt or
// middle clicks, the link opens the device's page as it always did.
//
// The device page is fetched and read with DOMParser, so nothing in it runs;
// its nodes are moved into the panel as they are, never as an HTML string.
// Anything unexpected (an error, a redirect, no device) opens the page
// itself instead.
(function () {
  "use strict";
  // The page carries the panel's words; links anywhere on it may open it.
  var root = document.querySelector("[data-net-panel-close]");
  var area = document.getElementById("main");
  if (!root || !area || typeof HTMLDialogElement !== "function" || !window.fetch || !window.DOMParser) return;
  var DEVICE = "/admin/network/device?";
  var dialog, body, full, opener, pressed, asked = 0;
  // The devices stepped through inside the panel, for Back (#594).
  var trail = [];

  var build = function () {
    dialog = document.createElement("dialog");
    dialog.className = "net-panel";
    dialog.setAttribute("aria-labelledby", "net-panel-title");
    var head = document.createElement("div");
    head.className = "net-panel-head";
    full = document.createElement("a");
    full.textContent = root.getAttribute("data-net-panel-full");
    var close = document.createElement("button");
    close.type = "button";
    close.className = "button button-secondary";
    close.textContent = root.getAttribute("data-net-panel-close");
    close.addEventListener("click", function () { dialog.close(); });
    head.append(full, close);
    body = document.createElement("div");
    body.className = "net-panel-body";
    dialog.append(head, body);
    // A click on the dimmed page beside the panel closes it, but not the end
    // of a drag that began inside (selecting text in a field), which
    // browsers also report as a click on the dialog.
    dialog.addEventListener("pointerdown", function (event) { pressed = event.target; });
    dialog.addEventListener("click", function (event) {
      if (event.target === dialog && pressed === dialog) dialog.close();
    });
    // Back to the link that opened it, so keyboard users keep their place.
    dialog.addEventListener("close", function () { trail = []; if (opener && opener.isConnected) opener.focus(); });
    // A connected device opens here, and Back returns.
    body.addEventListener("click", function (event) {
      if (event.defaultPrevented || event.button !== 0) return;
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      var link = event.target.closest(".net-conn a[href]");
      if (!link || link.getAttribute("href").indexOf(DEVICE) !== 0) return;
      event.preventDefault();
      var heading = body.querySelector("h1");
      var from = { href: full.getAttribute("href"), name: heading ? heading.textContent.trim() : "" };
      open(link, function () { trail.push(from); });
    });
    document.body.append(dialog);
  };

  var show = function (link, href, text, step) {
    var page = new DOMParser().parseFromString(text, "text/html");
    var main = page.getElementById("main");
    var title = main && main.querySelector("h1");
    if (!title) throw new Error("not a device page");
    if (!dialog) build();
    // The page's own "back to Network" link has no place in the panel.
    var back = main.querySelector('a[href="/admin/network-map"], a[href="/admin/network"]');
    if (back && back.parentNode && back.parentNode.tagName === "P") back.parentNode.remove();
    title.id = "net-panel-title";
    var nodes = Array.prototype.slice.call(main.childNodes).map(function (node) {
      return document.adoptNode(node);
    });
    body.replaceChildren.apply(body, nodes);
    full.setAttribute("href", href);
    // A step inside the panel keeps the link on the page that opened it.
    if (step) step();
    else { opener = link; trail = []; }
    var links = body.querySelector(".net-conn");
    if (links && trail.length) {
      var was = trail[trail.length - 1];
      var again = document.createElement("button");
      again.type = "button";
      again.className = "button button-secondary";
      again.textContent = root.getAttribute("data-net-panel-back").split("{}").join(was.name);
      again.addEventListener("click", function () {
        open({ getAttribute: function () { return was.href; } }, function () { trail.pop(); });
      });
      links.prepend(again);
    }
    // The map may be showing the past; this page is how things are now.
    if (links && document.querySelector("[data-net-past-note]:not([hidden])")) {
      var today = document.createElement("p");
      today.textContent = root.getAttribute("data-net-panel-today");
      links.prepend(today);
    }
    if (!dialog.open) dialog.showModal();
    dialog.scrollTop = 0;
    title.setAttribute("tabindex", "-1");
    title.focus();
  };

  var open = function (link, step) {
    var href = link.getAttribute("href");
    var mine = ++asked;
    fetch(href, { credentials: "same-origin", headers: { Accept: "text/html" } })
      .then(function (answer) {
        if (!answer.ok || answer.redirected) throw new Error("not a device page");
        return answer.text();
      })
      .then(function (text) {
        // A later click wins over a slow earlier one.
        if (mine === asked) show(link, href, text, step);
      })
      // Only the latest click may leave the page: an older one failing late
      // must not replace a panel already open.
      .catch(function () { if (mine === asked) window.location.href = href; });
  };

  area.addEventListener("click", function (event) {
    if (event.defaultPrevented || event.button !== 0) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    var link = event.target.closest ? event.target.closest("a[href]") : null;
    if (!link || (dialog && dialog.contains(link))) return;
    if (link.getAttribute("href").indexOf(DEVICE) !== 0) return;
    event.preventDefault();
    open(link);
  });
})();
