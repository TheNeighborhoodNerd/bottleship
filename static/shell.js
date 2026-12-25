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
    // An unticked box sends nothing.
    if (form.classList.contains("bell-sound") && !data.has("sound")) data.set("sound", "0");
    var which = data.has("mode") ? "mode" : data.has("ctfold") ? "ctfold" :
      data.has("sound") || form.classList.contains("bell-sound") ? "sound" : "fold";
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
      // Only as far as needed, so the top of the menu stays in sight for as
      // long as it can (review 2026-12-14).
      side.scrollTop += item.bottom > box.bottom
        ? item.bottom - box.bottom + item.height
        : item.top - box.top - item.height;
    }
  }

  var fold = document.querySelector(".fold-form");
  if (fold) {
    fold.addEventListener("submit", function (event) {
      event.preventDefault();
      var input = fold.querySelector('input[name="fold"]');
      var button = fold.querySelector("button");
      if (body.classList.contains("on-board")) {
        // A board always opens with the menu folded, so the board has the
        // room; here the button only opens and folds it for this visit and
        // saves nothing (UI overhaul).
        body.classList.toggle("is-folded");
      } else {
        var folded = input.value === "1";
        send(fold).catch(function () {});
        body.classList.toggle("is-folded", folded);
        input.value = folded ? "0" : "1";
      }
      // The page carries both sentences; swap them.
      var other = button.getAttribute("data-other-label");
      if (other) {
        button.setAttribute("data-other-label", button.getAttribute("aria-label"));
        button.setAttribute("aria-label", other);
      }
    });
  }

  // The Containers menu folds the same way, as this browser's own choice (a cookie).
  var ctFold = document.querySelector(".ct-fold-form");
  if (ctFold) {
    ctFold.addEventListener("submit", function (event) {
      event.preventDefault();
      var input = ctFold.querySelector('input[name="ctfold"]');
      var button = ctFold.querySelector("button");
      var menu = ctFold.closest(".ct-menu");
      var folded = input.value === "1";
      send(ctFold).catch(function () {});
      if (menu) { menu.classList.toggle("ct-menu-folded", folded); }
      input.value = folded ? "0" : "1";
      var other = button.getAttribute("data-other-label");
      if (other) {
        button.setAttribute("data-other-label", button.getAttribute("aria-label"));
        button.setAttribute("aria-label", other);
        button.setAttribute("title", other);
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

  // The bell's list of alerts (UI overhaul A1): Escape and a click outside
  // close it, like the account menu.
  document.addEventListener("keydown", function (event) {
    if (event.key !== "Escape") return;
    var bell = document.querySelector(".bell-menu[open]");
    if (bell) {
      bell.removeAttribute("open");
      var summary = bell.querySelector("summary");
      if (summary) summary.focus();
    }
  });
  document.addEventListener("click", function (event) {
    var bell = document.querySelector(".bell-menu[open]");
    if (bell && !bell.contains(event.target)) bell.removeAttribute("open");
  });

  // The bell: pick several alerts and delete them after being asked (#587).
  // The list is drawn by the server; this only shows the boxes and fills in
  // which ones the delete form sends.
  var bellMenu = document.querySelector(".bell-menu");
  var pickButton = bellMenu && bellMenu.querySelector(".bell-pick");
  var pickBar = bellMenu && bellMenu.querySelector(".bell-pick-bar");
  var soundForm = bellMenu && bellMenu.querySelector(".bell-sound");
  if (pickButton && pickBar) {
    var pickTicks = Array.prototype.slice.call(bellMenu.querySelectorAll(".bell-tick"));
    var allButton = pickBar.querySelector(".bell-pick-all");
    var askButton = pickBar.querySelector(".bell-pick-ask");
    var pickChoose = pickBar.querySelector(".bell-pick-choose");
    var pickSure = pickBar.querySelector(".bell-pick-sure");
    var pickQuestion = pickSure.querySelector("strong");
    var pickWords = {
      select: pickButton.textContent,
      all: allButton.textContent,
      ask: askButton.textContent,
    };
    var pickOn = false;
    var pickedTicks = function () {
      return pickTicks.filter(function (tick) { return tick.checked; });
    };
    var pickedCount = function () {
      return pickedTicks().reduce(function (sum, tick) {
        return sum + Number(tick.dataset.count);
      }, 0);
    };
    var showPick = function () {
      var n = pickedCount();
      pickBar.elements.ids.value = pickedTicks().map(function (tick) {
        return tick.dataset.ids;
      }).join(",");
      askButton.disabled = n === 0;
      askButton.textContent = n ? askButton.dataset.many.replace("{n}", n) : pickWords.ask;
      allButton.textContent =
        pickedTicks().length === pickTicks.length ? allButton.dataset.none : pickWords.all;
      pickSure.hidden = true;
      pickChoose.hidden = false;
    };
    var setPick = function (on) {
      pickOn = on;
      bellMenu.classList.toggle("bell-picking", on);
      pickButton.textContent = on ? pickButton.dataset.done : pickWords.select;
      pickTicks.forEach(function (tick) {
        tick.hidden = !on;
        tick.checked = false;
      });
      pickBar.hidden = !on;
      if (soundForm) soundForm.hidden = on;
      showPick();
    };
    pickButton.hidden = false;
    pickButton.addEventListener("click", function () { setPick(!pickOn); });
    pickTicks.forEach(function (tick) { tick.addEventListener("change", showPick); });
    allButton.addEventListener("click", function () {
      var on = pickedTicks().length !== pickTicks.length;
      pickTicks.forEach(function (tick) { tick.checked = on; });
      showPick();
    });
    askButton.addEventListener("click", function () {
      var n = pickedCount();
      pickQuestion.textContent =
        n === 1 ? pickQuestion.dataset.one : pickQuestion.dataset.many.replace("{n}", n);
      pickChoose.hidden = true;
      pickSure.hidden = false;
      pickQuestion.focus();
    });
    pickBar.querySelector(".bell-pick-keep").addEventListener("click", function () {
      showPick();
      askButton.focus();
    });
  }

  // A sound for new alerts (#587), each person's own choice. While it is on,
  // the page asks every 30 seconds for the newest alert's id: one sound for
  // however many arrived since, and none for those already there when the
  // page was drawn. Open tabs share which one they last sounded for. A
  // browser plays nothing on a page nobody has clicked or typed on yet.
  if (soundForm && window.fetch) {
    var soundBox = soundForm.querySelector("input[name=sound]");
    var SoundContext = window.AudioContext || window.webkitAudioContext;
    var soundContext = null;
    var soundWake = function () {
      if (!SoundContext) return;
      if (!soundContext) soundContext = new SoundContext();
      if (soundContext.state === "suspended") soundContext.resume();
    };
    var soundPlay = function () {
      soundWake();
      if (!soundContext || soundContext.state !== "running") return;
      [660, 880].forEach(function (pitch, i) {
        var tone = soundContext.createOscillator();
        var volume = soundContext.createGain();
        var start = soundContext.currentTime + i * 0.12;
        tone.frequency.value = pitch;
        volume.gain.setValueAtTime(0.12, start);
        volume.gain.exponentialRampToValueAtTime(0.001, start + 0.25);
        tone.connect(volume);
        volume.connect(soundContext.destination);
        tone.start(start);
        tone.stop(start + 0.26);
      });
    };
    var soundSeen = Number(bellMenu.dataset.latest);
    var soundSeenAt = Number(bellMenu.dataset.latestAt);
    var soundTimer = 0;
    var soundLook = function () {
      fetch(bellMenu.dataset.watch, { credentials: "same-origin", cache: "no-store" })
        .then(function (answer) { return answer.ok ? answer.json() : null; })
        .then(function (found) {
          if (!found) return;
          // A deleted newest alert's id goes to the next: its time differs.
          var fresh = found.latest > soundSeen ||
            (found.latest === soundSeen && found.at !== soundSeenAt);
          soundSeen = found.latest;
          soundSeenAt = found.at;
          if (!fresh || !soundBox.checked) return;
          var key = found.latest + ":" + found.at;
          try {
            if (window.localStorage.getItem("alert-sounded") === key) return;
            window.localStorage.setItem("alert-sounded", key);
          } catch (e) { /* storage off: each tab sounds */ }
          soundPlay();
        })
        .catch(function () {});
    };
    var soundWatch = function () {
      window.clearInterval(soundTimer);
      if (!soundBox.checked) return;
      soundTimer = window.setInterval(soundLook, 30000);
    };
    soundForm.hidden = false;
    soundBox.addEventListener("change", function () {
      send(soundForm);
      if (!soundBox.checked) return soundWatch();
      soundPlay();
      // Whatever is there now is old: start counting from here.
      fetch(bellMenu.dataset.watch, { credentials: "same-origin", cache: "no-store" })
        .then(function (answer) { return answer.ok ? answer.json() : null; })
        .then(function (found) {
          if (!found) return;
          soundSeen = found.latest;
          soundSeenAt = found.at;
        })
        .catch(function () {})
        .then(soundWatch);
    });
    soundForm.querySelector("button").addEventListener("click", soundPlay);
    document.addEventListener("pointerdown", function () { if (soundBox.checked) soundWake(); });
    document.addEventListener("keydown", function () { if (soundBox.checked) soundWake(); });
    soundWatch();
  }

  // The top bar's More tab (pages and subdomains): Escape and a click
  // outside close it. Without this script it stays open until pressed again.
  document.addEventListener("keydown", function (event) {
    if (event.key !== "Escape") return;
    var more = document.querySelector(".top-tabs details.more[open]");
    if (more) {
      more.removeAttribute("open");
      var summary = more.querySelector("summary");
      if (summary) summary.focus();
    }
  });
  document.addEventListener("click", function (event) {
    var more = document.querySelector(".top-tabs details.more[open]");
    if (more && !more.contains(event.target)) more.removeAttribute("open");
  });

  // ----- the strip fits the window (UI overhaul) -----------------------------
  // The strip's tabs are icons whose names slide out on hover, so many more
  // fit than the six the page draws. Items under More come out into the
  // strip while there is room (with space left for one name to slide out),
  // and go back in order when the window narrows. Only items the page put
  // under More ever move; without this script the page is as drawn.
  var strip = document.querySelector(".top-tabs");
  var tabRow = strip && strip.querySelector(".tab-row");
  var moreItem = tabRow && tabRow.querySelector(":scope > li.tab-more");
  var stripStyle = strip && strip.getAttribute("data-style");
  // Only the icon way (Look → Top bar: a letter) brings items out of More
  // while there is room; the two named ways are fitted further down.
  if (moreItem && stripStyle === "letter") {
    var extras = Array.prototype.map.call(
      moreItem.querySelectorAll(".more-panel li"),
      function (li) { return { li: li, home: li.parentNode }; }
    );
    var slideRoom = function () {
      return 11 * (parseFloat(getComputedStyle(root).fontSize) || 16);
    };
    var hasRoom = function () {
      var shown = Array.prototype.filter.call(tabRow.children, function (li) {
        return !li.hidden;
      });
      var last = shown[shown.length - 1];
      if (!last) return true;
      var end = strip.getBoundingClientRect().right -
        (parseFloat(getComputedStyle(strip).paddingInlineEnd) || 0);
      return last.getBoundingClientRect().right <= end - slideRoom();
    };
    var fit = function () {
      if (root.dir === "rtl" || getComputedStyle(strip).display === "none") return;
      extras.forEach(function (extra) { extra.home.appendChild(extra.li); });
      moreItem.hidden = false;
      for (var i = 0; i < extras.length; i += 1) {
        tabRow.insertBefore(extras[i].li, moreItem);
        moreItem.hidden = i === extras.length - 1;
        if (!hasRoom()) {
          extras[i].home.appendChild(extras[i].li);
          moreItem.hidden = false;
          break;
        }
      }
      // A group whose items all came out loses its heading too.
      moreItem.querySelectorAll(".more-panel ul").forEach(function (list) {
        var empty = list.children.length === 0;
        list.hidden = empty;
        var heading = list.previousElementSibling;
        if (heading && heading.classList.contains("more-group")) heading.hidden = empty;
      });
    };
    var fitSoon = null;
    window.addEventListener("resize", function () {
      if (fitSoon) return;
      fitSoon = requestAnimationFrame(function () { fitSoon = null; fit(); });
    });
    fit();
  }

  // ----- the strip, named (Look → Top bar: the name only, or a letter and the name) -----
  // Every name shows. When they do not fit: long names are shortened (.tight),
  // then the last items move under More (never the open page), and with a
  // letter and the name, fewer than four names left means letters only (.letters;
  // the open page keeps its name). Without this script the page is as drawn.
  if (tabRow && stripStyle && stripStyle !== "letter") {
    var named = Array.prototype.slice.call(strip.querySelectorAll(".tab-row li[data-pos]"));
    named.sort(function (a, b) { return Number(a.dataset.pos) - Number(b.dataset.pos); });
    var openOne = named.filter(function (li) { return li.querySelector("a[aria-current]"); })[0];
    var make = function (tag, className) {
      var el = document.createElement(tag);
      if (className) el.className = className;
      return el;
    };
    // The More tab and a list for each group, made here when the page drew none.
    var panel = null;
    var ensureMore = function () {
      if (!moreItem) {
        moreItem = make("li", "tab-more");
        var details = make("details", "more");
        var summary = make("summary", "top-tab");
        var svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
        svg.setAttribute("class", "icon");
        svg.setAttribute("aria-hidden", "true");
        svg.setAttribute("focusable", "false");
        var use = document.createElementNS("http://www.w3.org/2000/svg", "use");
        use.setAttribute("href", strip.getAttribute("data-more-icon") || "");
        svg.appendChild(use);
        var word = make("span", "label");
        word.textContent = strip.getAttribute("data-more") || "";
        summary.appendChild(svg);
        summary.appendChild(word);
        panel = make("div", "more-panel");
        details.appendChild(summary);
        details.appendChild(panel);
        moreItem.appendChild(details);
        moreItem.hidden = true;
        tabRow.appendChild(moreItem);
      }
      panel = panel || moreItem.querySelector(".more-panel");
      ["pages", "subdomains"].forEach(function (kind) {
        if (panel.querySelector('ul[data-kind="' + kind + '"]')) return;
        var heading = make("p", "more-group");
        heading.textContent = strip.getAttribute("data-" + kind) || "";
        var list = make("ul");
        list.setAttribute("data-kind", kind);
        panel.appendChild(heading);
        panel.appendChild(list);
      });
    };
    ensureMore();
    // Items the page put under More are in `named` too; the order is the page's.
    var lists = {
      pages: panel.querySelector('ul[data-kind="pages"]'),
      subdomains: panel.querySelector('ul[data-kind="subdomains"]')
    };
    var overflowing = function () { return tabRow.scrollWidth > tabRow.clientWidth + 1; };
    var squeeze = function (extra) {
      strip.classList.remove("tight", "letters");
      if (extra) strip.classList.add(extra);
      named.forEach(function (li) { tabRow.insertBefore(li, moreItem); });
      moreItem.hidden = true;
      var shown = named.length;
      if (!overflowing()) return shown;
      strip.classList.add("tight");
      if (!overflowing()) return shown;
      moreItem.hidden = false;
      for (var k = named.length - 1; k >= 0 && overflowing(); k -= 1) {
        if (named[k] === openOne) continue;
        lists[named[k].dataset.kind].insertBefore(named[k], lists[named[k].dataset.kind].firstChild);
        shown -= 1;
      }
      return shown;
    };
    var fitNamed = function () {
      if (root.dir === "rtl" || getComputedStyle(strip).display === "none") return;
      var shown = squeeze("");
      if (stripStyle === "both" && shown < 4) shown = squeeze("letters");
      moreItem.hidden = shown === named.length;
      panel.querySelectorAll("ul").forEach(function (list) {
        var empty = list.children.length === 0;
        list.hidden = empty;
        var heading = list.previousElementSibling;
        if (heading && heading.classList.contains("more-group")) heading.hidden = empty;
      });
    };
    var fitNamedSoon = null;
    window.addEventListener("resize", function () {
      if (fitNamedSoon) return;
      fitNamedSoon = requestAnimationFrame(function () { fitNamedSoon = null; fitNamed(); });
    });
    fitNamed();
    // The names change width once their font has loaded.
    if (document.fonts && document.fonts.ready) document.fonts.ready.then(fitNamed);
  }

  // ----- a little light (UI overhaul) ---------------------------------------
  // On the everyday pages (not boards and not Settings), cards light up
  // under the pointer: the stylesheet draws the light at --mx/--my. Only a
  // look; nothing happens with no script or with less motion asked for.
  var still = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!still && !body.classList.contains("on-board") && !body.classList.contains("in-settings")) {
    document.addEventListener("pointermove", function (event) {
      var lit = event.target.closest && event.target.closest(".lit");
      if (!lit) return;
      var box = lit.getBoundingClientRect();
      lit.style.setProperty("--mx", (event.clientX - box.left) + "px");
      lit.style.setProperty("--my", (event.clientY - box.top) + "px");
    }, { passive: true });
  }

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

// The Users page (#504): a row's Save shows once something in that row is
// changed. And a row's menu closes on Esc or a click elsewhere. Without
// scripts, every row keeps its Save.
(function () {
  var table = document.querySelector("table.users");
  if (!table) return;
  table.querySelectorAll("form.row-form").forEach(function (form) {
    var row = form.closest("tr");
    var check = function () {
      var changed = Array.prototype.some.call(form.elements, function (field) {
        if (field.type === "checkbox") return field.checked !== field.defaultChecked;
        if (field.type === "text") return field.value !== field.defaultValue;
        if (field.tagName !== "SELECT") return false;
        return Array.prototype.some.call(field.options, function (option) {
          return option.selected !== option.defaultSelected;
        });
      });
      form.hidden = !changed;
      form.querySelector("button").classList.toggle("button-secondary", !changed);
      row.classList.toggle("changed", changed);
    };
    check();
    row.addEventListener("change", check);
    row.addEventListener("input", check);
    // The browser may put back what was chosen when it comes back here.
    window.addEventListener("pageshow", check);
  });
  var close = function (except) {
    table.querySelectorAll("details.users-menu[open]").forEach(function (menu) {
      if (menu !== except) menu.open = false;
    });
  };
  document.addEventListener("click", function (event) {
    close(event.target.closest("details.users-menu"));
  });
  document.addEventListener("keydown", function (event) {
    if (event.key !== "Escape") return;
    var open = table.querySelector("details.users-menu[open]");
    if (!open) return;
    open.open = false;
    open.querySelector("summary").focus();
  });
})();

// A form that waits on another service (data-busy="Asking Jellyfin…") says
// so on its button once sent. The button's own words come back if the page
// does (the Back button).
(function () {
  document.querySelectorAll("form[data-busy]").forEach(function (form) {
    var button = form.querySelector('button[type="submit"]');
    if (!button) return;
    var words = button.textContent;
    form.addEventListener("submit", function () {
      button.textContent = form.getAttribute("data-busy");
    });
    window.addEventListener("pageshow", function (event) {
      if (event.persisted) button.textContent = words;
    });
  });
})();

// One copy for the whole site: window.bsCopy(text) answers true only when the text was
// copied. Browsers give navigator.clipboard to https and localhost only, and most people open
// Bottleship at home on plain http, so without it a hidden box is selected and copied the old
// way (document.execCommand), and the focus put back where it was.
(function () {
  function viaBox(text) {
    var keep = document.activeElement;
    var box = document.createElement("textarea");
    box.value = text;
    box.setAttribute("readonly", "");
    box.setAttribute("aria-hidden", "true");
    box.tabIndex = -1;
    box.style.position = "fixed";
    box.style.insetBlockStart = "0";
    box.style.insetInlineStart = "0";
    box.style.opacity = "0";
    document.body.appendChild(box);
    box.select();
    box.setSelectionRange(0, text.length);
    var done = false;
    try { done = document.execCommand("copy"); } catch (error) { done = false; }
    document.body.removeChild(box);
    if (keep && typeof keep.focus === "function") { keep.focus(); }
    return done;
  }
  window.bsCopy = function (text) {
    if (navigator.clipboard && window.isSecureContext) {
      return navigator.clipboard.writeText(text).then(function () { return true; }, function () { return viaBox(text); });
    }
    return Promise.resolve(viaBox(text));
  };
})();

// Copy buttons (#464, the prompts for an AI): the text stays selectable
// without scripts; with them, the button copies it and says so, but only
// when it worked.
(function () {
  var buttons = document.querySelectorAll("button[data-copy]");
  buttons.forEach(function (button) {
    var source = document.getElementById(button.getAttribute("data-copy"));
    if (!source) return;
    var label = button.textContent;
    button.hidden = false;
    button.addEventListener("click", function () {
      window.bsCopy(source.textContent).then(function (copied) {
        if (!copied) return;
        button.textContent = button.getAttribute("data-copied") || label;
        setTimeout(function () {
          button.textContent = label;
        }, 2000);
      });
    });
  });
})();

// A page that comes back with something to fix, or with how a change went,
// starts a screen reader there: a new page otherwise reads only its title,
// so the outcome went unheard. Nothing moves on the screen.
(function () {
  "use strict";
  if (document.activeElement && document.activeElement !== document.body) return;
  var outcome = document.querySelector("main .problem-list");
  if (!outcome && /[?&](app_|edit_)?notice=/.test(location.search)) {
    outcome = document.querySelector("main .notice-done") || document.querySelector("main .notice-important");
  }
  // How a test sent from a form went (not a new page's notice): it sits above
  // the buttons that were pressed, so the focus brings it into view.
  var tried = !outcome && document.querySelector("main [data-outcome]");
  if (tried) {
    tried.focus();
    return;
  }
  if (!outcome) return;
  // A plain paragraph isn't read when it gets the focus; an alert is.
  if (!outcome.hasAttribute("role")) outcome.setAttribute("role", "alert");
  outcome.setAttribute("tabindex", "-1");
  outcome.focus({ preventScroll: true });
})();

/*
 * What's new after an update (#491). The page carries it as an open box at
 * the top, which works with no script. This makes it a modal dialog: focus
 * goes to its title, Got it or Esc close it and are saved in the background
 * (a normal send of the form if that fails), and focus goes back after.
 */
(function () {
  "use strict";
  var box = document.getElementById("whats-new");
  if (!box || typeof box.showModal !== "function") return;
  var form = box.querySelector("form");
  if (!form) return;
  var before = document.activeElement;
  var sent = false;

  function seen() {
    if (sent) return Promise.resolve();
    sent = true;
    var data = new URLSearchParams(new FormData(form));
    data.delete("back");
    return fetch(form.action, {
      method: "POST",
      body: data,
      credentials: "same-origin",
      redirect: "manual",
      keepalive: true,
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
    }).then(function (response) {
      // Saved: the server answers with a redirect. Anything else (refused,
      // a server error) goes the ordinary way, so it isn't lost silently.
      if (response.type === "opaqueredirect" || response.ok) return response;
      sent = false;
      throw new Error("not saved");
    });
  }

  box.close();
  box.showModal();
  var title = document.getElementById("whats-new-title");
  if (title) title.focus();

  form.addEventListener("submit", function (event) {
    event.preventDefault();
    seen().then(
      function () { box.close(); },
      function () { form.submit(); }
    );
  });
  // Esc counts as Got it, so the window doesn't come back on the next page.
  box.addEventListener("cancel", function () { seen().catch(function () {}); });
  box.addEventListener("close", function () {
    if (before && typeof before.focus === "function") before.focus();
  });
})();

// Status: opening a check, its live pulses and what changed are in
// monitor.js, loaded on that page only (UI overhaul S2-S6).

// Folded groups of tick boxes say how many are ticked.
(function () {
  document.querySelectorAll("details.folded-group").forEach(function (group) {
    var said = group.querySelector("[data-ticked]");
    var count = function () {
      said.textContent = group.querySelectorAll("input:checked").length;
    };
    group.addEventListener("change", count);
    window.addEventListener("pageshow", count);
  });
})();

// A page's titles and rows rise in when it arrives (the motion's sheet, #547),
// not again each time a live list is redrawn with new figures.
setTimeout(function () {
  document.documentElement.classList.add("arrived");
}, 2500);
