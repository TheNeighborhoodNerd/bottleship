/*
 * Makes the top bar's buttons instant (step 24). Everything here also works
 * with no script: the fold button and the colour button are small forms that
 * post to /account/view and come straight back, and the phone menu opens
 * from the #sidebar address. This file only saves the round trip.
 * (Allowed by the page's rules because it is Bottleship's own file.)
 */
(function () {
  "use strict";
  var root = document.documentElement;
  var body = document.body;

  // Saves go one after another: two quick presses sent at once could land
  // in the wrong order, so the page would show one choice and the account
  // keep the other. keepalive lets a save finish when the page is left, and
  // a save still waiting then goes as a beacon, which browsers deliver even
  // while a page unloads (LibreWolf could drop it otherwise). Each save
  // sets a value, so sending the latest one twice does no harm.
  var queue = Promise.resolve();
  var waiting = {};

  function send(form) {
    var data = new URLSearchParams(new FormData(form));
    data.delete("back");
    var which = data.has("mode") ? "mode" : "fold";
    waiting[which] = { action: form.action, data: data };
    queue = queue
      .then(function () {
        return fetch(form.action, {
          method: "POST",
          body: data,
          credentials: "same-origin",
          redirect: "manual",
          keepalive: true,
          headers: { "Content-Type": "application/x-www-form-urlencoded" },
        });
      })
      .then(function () {
        if (waiting[which] && waiting[which].data === data) delete waiting[which];
      })
      .catch(function () {});
    return queue;
  }

  window.addEventListener("pagehide", function () {
    if (!navigator.sendBeacon) return;
    Object.keys(waiting).forEach(function (which) {
      var save = waiting[which];
      navigator.sendBeacon(save.action, new Blob([save.data.toString()], {
        type: "application/x-www-form-urlencoded",
      }));
    });
    waiting = {};
  });

  var order = ["auto", "light", "dark"];
  var icons = { auto: "sun-moon", light: "sun", dark: "moon" };

  function useIcon(button, name) {
    var use = button.querySelector("use");
    if (!use) return;
    var href = use.getAttribute("href") || "";
    use.setAttribute("href", href.split("#")[0] + "#" + name);
  }

  // Phones: the settings chips keep their order, so bring the current one
  // into view by scrolling the row itself (never the page) (#201).
  var chipRow = document.querySelector(".settings-menu");
  var currentChip = chipRow && chipRow.querySelector("a[aria-current]");
  if (currentChip && chipRow.scrollWidth > chipRow.clientWidth &&
      document.documentElement.dir !== "rtl") {
    var row = chipRow.getBoundingClientRect();
    var chip = currentChip.getBoundingClientRect();
    var left = chip.left - row.left + chipRow.scrollLeft - (row.width - chip.width) / 2;
    chipRow.scrollLeft = Math.max(0, left);
  }

  // Wide screens: the settings menu scrolls in its own column; bring the
  // current page's item into view, so "you are here" shows on load (#234).
  var side = document.querySelector(".settings-side");
  var currentItem = side && side.querySelector("a[aria-current]");
  if (currentItem && side.scrollHeight > side.clientHeight) {
    var box = side.getBoundingClientRect();
    var item = currentItem.getBoundingClientRect();
    if (item.bottom > box.bottom || item.top < box.top) {
      side.scrollTop += item.top - box.top - (box.height - item.height) / 2;
    }
  }

  var fold = document.querySelector(".fold-form");
  if (fold) {
    fold.addEventListener("submit", function (event) {
      event.preventDefault();
      var input = fold.querySelector('input[name="fold"]');
      var button = fold.querySelector("button");
      var folded = input.value === "1";
      send(fold).catch(function () {});
      body.classList.toggle("is-folded", folded);
      input.value = folded ? "0" : "1";
      // The page carries both sentences; swap them.
      var other = button.getAttribute("data-other-label");
      if (other) {
        button.setAttribute("data-other-label", button.getAttribute("aria-label"));
        button.setAttribute("aria-label", other);
      }
    });
  }

  var mode = document.querySelector(".mode-form");
  if (mode) {
    mode.addEventListener("submit", function (event) {
      event.preventDefault();
      var input = mode.querySelector('input[name="mode"]');
      var button = mode.querySelector("button");
      var chosen = input.value;
      send(mode).catch(function () {});
      if (chosen === "auto") {
        root.removeAttribute("data-mode");
      } else {
        root.setAttribute("data-mode", chosen);
      }
      var after = order[(order.indexOf(chosen) + 1) % order.length];
      input.value = after;
      useIcon(button, icons[chosen]);
      // The words come from the page (data-label-<mode>), already in the
      // person's language.
      var label = mode.getAttribute("data-label-" + chosen);
      if (label) button.setAttribute("aria-label", label);
    });
  }

  // Remember which site groups in the settings menu this admin left open (step
  // 48a). Without this script the groups still open and shut; they just come
  // back as the page draws them.
  var siteMenu = document.querySelector(".settings-menu[data-fold-action]");
  if (siteMenu) {
    var groups = siteMenu.querySelectorAll("details.site-group[data-site]");
    Array.prototype.forEach.call(groups, function (group) {
      group.setAttribute("data-saved", group.open ? "1" : "0");
      group.addEventListener("toggle", function () {
        var now = group.open ? "1" : "0";
        if (group.getAttribute("data-saved") === now) return;
        group.setAttribute("data-saved", now);
        var data = new URLSearchParams();
        data.set("site", group.getAttribute("data-site"));
        data.set("open", now);
        queue = queue
          .then(function () {
            return fetch(siteMenu.getAttribute("data-fold-action"), {
              method: "POST",
              body: data,
              credentials: "same-origin",
              redirect: "manual",
              keepalive: true,
              headers: { "Content-Type": "application/x-www-form-urlencoded" },
            });
          })
          .catch(function () {});
      });
    });
  }

  // Escape closes the phone menu and the account menu.
  document.addEventListener("keydown", function (event) {
    if (event.key !== "Escape") return;
    if (location.hash === "#sidebar") {
      // replaceState would leave :target on the drawer; moving to #main
      // (without adding a history entry) closes it.
      location.replace("#main");
      var open = document.querySelector(".menu-open");
      if (open) open.focus();
    }
    var menu = document.querySelector(".account-menu[open]");
    if (menu) {
      menu.removeAttribute("open");
      var summary = menu.querySelector("summary");
      if (summary) summary.focus();
    }
  });

  // A click anywhere else closes the account menu.
  document.addEventListener("click", function (event) {
    var menu = document.querySelector(".account-menu[open]");
    if (menu && !menu.contains(event.target)) menu.removeAttribute("open");
  });

  // ----- search (step 48, 64g) -----------------------------------------------
  // Ctrl or Cmd and K (or the top bar's button) opens a dialog over the page;
  // without this script the button opens the search page. Answers are added
  // as text only, never as HTML.
  var opener = document.querySelector(".search-open");
  if (opener && window.HTMLDialogElement) {
    var dialog, input, list, status, hits = [], at = -1, timer;

    var make = function (tag, attributes, text) {
      var el = document.createElement(tag);
      Object.keys(attributes || {}).forEach(function (name) { el.setAttribute(name, attributes[name]); });
      if (text != null) el.textContent = text;
      return el;
    };

    var choose = function (index) {
      hits.forEach(function (hit, i) { hit.setAttribute("aria-selected", i === index ? "true" : "false"); });
      at = index;
      if (hits[index]) {
        input.setAttribute("aria-activedescendant", hits[index].id);
        hits[index].scrollIntoView({ block: "nearest" });
      } else {
        input.removeAttribute("aria-activedescendant");
      }
    };

    var go = function (hit) {
      var href = hit.dataset.href;
      // Only web addresses and addresses on this site.
      if (!/^(https?:\/\/|\/(?![\/\\]))/i.test(href)) return;
      dialog.close();
      if (hit.dataset.newTab === "1") window.open(href, "_blank", "noopener,noreferrer");
      else window.location.href = href;
    };

    var show = function (groups) {
      list.textContent = "";
      hits = [];
      groups.forEach(function (group, g) {
        var box = make("div", { role: "group", "aria-labelledby": "search-g" + g });
        box.append(make("div", { class: "search-group", id: "search-g" + g, role: "presentation" }, group.name));
        group.hits.forEach(function (hit) {
          var row = make("div", { role: "option", id: "search-h" + hits.length, class: "search-hit", "aria-selected": "false" });
          row.dataset.href = hit.href;
          row.dataset.newTab = hit.new_tab ? "1" : "";
          row.append(make("span", { class: "search-label" }, hit.label));
          if (hit.detail) row.append(make("span", { class: "search-detail" }, hit.detail));
          row.addEventListener("click", function () { go(row); });
          hits.push(row);
          box.append(row);
        });
        list.append(box);
      });
      var none = !hits.length && input.value.trim();
      status.textContent = hits.length ? opener.dataset.found.replace("{n}", hits.length)
        : (none ? opener.dataset.nothing : "");
      input.setAttribute("aria-expanded", hits.length ? "true" : "false");
      choose(hits.length ? 0 : -1);
    };

    // What the shown answers are for, the question under way, and whether
    // Enter was pressed before its answers came.
    var answered = "", under = null, enter = false;

    var settle = function (words, groups) {
      answered = words;
      under = null;
      show(groups);
      if (enter) { enter = false; pick(); }
    };

    var ask = function () {
      clearTimeout(timer);
      var words = input.value;
      if (under) under.abort();
      under = null;
      if (!words.trim()) { settle(words, []); return; }
      var mine = under = new AbortController();
      var board = document.getElementById("board");
      var query = new URLSearchParams({ q: words });
      if (board && board.dataset.dashboard) query.set("board", board.dataset.dashboard);
      fetch(opener.dataset.search + "?" + query, { credentials: "same-origin", cache: "no-store", signal: mine.signal })
        .then(function (answer) { return answer.ok ? answer.json() : { groups: [] }; })
        // Only the latest question's answer is shown.
        .then(function (data) { if (under === mine) settle(words, data.groups || []); })
        .catch(function () { if (under === mine) settle(words, []); });
    };

    // Opens the chosen answer; with none, the search page with these words.
    var pick = function () {
      if (hits[at]) go(hits[at]);
      else if (input.value.trim()) window.location.href = opener.href + "?" + new URLSearchParams({ q: input.value });
    };

    var build = function () {
      dialog = make("dialog", { class: "search-dialog", "aria-label": opener.dataset.label });
      input = make("input", {
        type: "search", class: "text-input", role: "combobox", "aria-label": opener.dataset.label,
        "aria-expanded": "false", "aria-controls": "search-list", "aria-autocomplete": "list",
        "aria-describedby": "search-hint", autocomplete: "off", spellcheck: "false", maxlength: "200",
      });
      list = make("div", { role: "listbox", id: "search-list", class: "search-list", "aria-label": opener.dataset.label });
      status = make("p", { class: "visually-hidden", role: "status" });
      var close = make("button", { type: "button", class: "button button-secondary search-close" }, opener.dataset.close);
      close.addEventListener("click", function () { dialog.close(); });
      dialog.append(input, make("p", { class: "hint", id: "search-hint" }, opener.dataset.hint), list, status, close);
      document.body.append(dialog);
      input.addEventListener("input", function () {
        clearTimeout(timer);
        enter = false;
        timer = setTimeout(ask, 120);
      });
      input.addEventListener("keydown", function (event) {
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
          if (hits.length) choose((at + (event.key === "ArrowDown" ? 1 : hits.length - 1) + hits.length) % hits.length);
        } else if (event.key === "Enter") {
          event.preventDefault();
          // Never an answer to what was typed before: wait for this one's.
          if (input.value === answered && !under) pick();
          else { enter = true; if (!under) ask(); }
        } else if (event.key === "Escape") {
          // Browsers would only empty a search box.
          event.preventDefault();
          dialog.close();
        }
      });
      // A click outside closes it.
      dialog.addEventListener("click", function (event) { if (event.target === dialog) dialog.close(); });
    };

    var open = function () {
      if (!dialog) build();
      if (dialog.open) { dialog.close(); return; }
      input.value = "";
      enter = false;
      ask();
      dialog.showModal();
      input.focus();
    };

    opener.addEventListener("click", function (event) {
      if (event.ctrlKey || event.metaKey || event.shiftKey || event.button) return;
      event.preventDefault();
      open();
    });
    document.addEventListener("keydown", function (event) {
      if ((event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey && (event.key || "").toLowerCase() === "k") {
        event.preventDefault();
        open();
      }
    });
  }
})();

// Settings pages with several forms (design critique 2026-11-28, finding 6):
// each form saves only itself, so a change typed into one is lost when
// another is saved or the page is left. Remember which forms were changed,
// and ask first. Without scripts nothing is asked, as before.
(function () {
  var layout = document.querySelector(".settings-layout[data-unsaved]");
  if (!layout) return;
  var ask = layout.getAttribute("data-unsaved");
  var main = layout.querySelector("main");
  if (!main) return;
  var changed = function () {
    return Array.prototype.slice.call(main.querySelectorAll("form[data-changed]"));
  };
  var mark = function (event) {
    var form = event.target && event.target.form;
    if (form && (form.method || "").toLowerCase() === "post") form.setAttribute("data-changed", "");
  };
  main.addEventListener("input", mark);
  main.addEventListener("change", mark);
  main.addEventListener("submit", function (event) {
    var form = event.target;
    var marked = changed();
    var others = marked.filter(function (other) { return other !== form; });
    if (others.length && !window.confirm(ask)) {
      event.preventDefault();
      return;
    }
    // Going on: nothing is left to warn about (a download that keeps the
    // page open starts clean). If another handler cancels this submit, the
    // marks come back.
    marked.forEach(function (one) { one.removeAttribute("data-changed"); });
    window.setTimeout(function () {
      if (event.defaultPrevented) marked.forEach(function (one) { one.setAttribute("data-changed", ""); });
    }, 0);
  });
  window.addEventListener("beforeunload", function (event) {
    if (!changed().length) return;
    event.preventDefault();
    event.returnValue = "";
  });
})();

// The Gothic scene's roosting bats get their own block: they have to work on
// every page, not only where the unsaved-changes form above is present.
(function () {
  var root = document.documentElement;
  // The Gothic scene's roosting bats (themes/gothic/scene.css, layer 10) take
  // off when the pointer comes near them. The scene sits behind the page and
  // can't feel the pointer itself, so this only watches where the pointer is
  // and puts .is-startled on the scene for one flight; the CSS does the rest.
  // Nothing happens with less motion (the person's switch or the device's).
  var scene = document.querySelector(".scene");
  var roost = scene && scene.querySelector(".scene-10");
  if (roost) {
    var calm = window.matchMedia("(prefers-reduced-motion: reduce)");
    var near = 48; // px around the branch that counts as "near"
    var pending = false;
    var startle = function (x, y) {
      pending = false;
      if (scene.classList.contains("is-startled")) return;
      if (calm.matches || root.classList.contains("a11y-calm")) return;
      // Only a scene that draws roosting bats (and is shown at all).
      if (getComputedStyle(roost, "::before").content === "none") return;
      var box = roost.getBoundingClientRect();
      if (box.width === 0) return;
      if (x < box.left - near || x > box.right + near || y < box.top - near || y > box.bottom + near) return;
      scene.classList.add("is-startled");
    };
    document.addEventListener("pointermove", function (event) {
      if (pending) return;
      pending = true;
      var x = event.clientX;
      var y = event.clientY;
      requestAnimationFrame(function () {
        startle(x, y);
      });
    });
    document.addEventListener("pointerdown", function (event) {
      startle(event.clientX, event.clientY);
    });
    // Back on the branch after the longer of the two flights.
    scene.addEventListener("animationend", function (event) {
      if (event.animationName === "gothic-circle-b") scene.classList.remove("is-startled");
    });
  }
})();


// Copy buttons (#464, the prompts for an AI): the text stays selectable
// without scripts; with them, the button copies it and says so.
(function () {
  var buttons = document.querySelectorAll("button[data-copy]");
  if (!navigator.clipboard) return;
  buttons.forEach(function (button) {
    var source = document.getElementById(button.getAttribute("data-copy"));
    if (!source) return;
    var label = button.textContent;
    button.hidden = false;
    button.addEventListener("click", function () {
      navigator.clipboard.writeText(source.textContent).then(function () {
        button.textContent = button.getAttribute("data-copied") || label;
        setTimeout(function () {
          button.textContent = label;
        }, 2000);
      });
    });
  });
})();
