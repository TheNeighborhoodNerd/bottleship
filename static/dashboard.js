// Bottleship's dashboard script (roadmap step 9). Bottleship's pages only run Bottleship's
// own script files, and everything here has a way to do it without the
// script: moving and resizing tiles also work with the buttons and forms on
// the editing page, the clock shows the time the page was made, and app
// lights show the last check.
//
// What it adds:
// - clocks tick, in the viewer's time zone unless the clock chose one, and countdowns count;
// - timers run, kept by this browser;
// - app tiles' up/down lights and app widgets refresh every 30 seconds
//   (the server draws each widget and escapes what an app sends; the
//   script only puts that markup in place);
// - on the editing page, admins drag tiles to move them and drag the corner
//   to resize them. Each change is saved at once and announced to screen
//   readers.
"use strict";

(function () {
  document.documentElement.classList.add("js");

  // ----- a picture that can't be had -------------------------------------
  // An app's picture that fails to load (the icon was taken away) is
  // replaced by its first letter on its colour, as an app with none has.
  // Load errors don't bubble, so this listens on the way down.
  const lettered = (img) => {
    if (!(img instanceof HTMLImageElement) || !img.classList.contains("tile-icon") || !img.dataset.letter) return;
    const letter = document.createElement("span");
    letter.className = "item-icon letter-icon tint-" + (img.dataset.tint || "");
    letter.setAttribute("aria-hidden", "true");
    letter.textContent = img.dataset.letter;
    img.replaceWith(letter);
  };
  document.addEventListener("error", (event) => lettered(event.target), true);
  // One that failed before this script was running.
  for (const img of document.querySelectorAll("img.tile-icon")) {
    if (img.complete && img.naturalWidth === 0) lettered(img);
  }

  // ----- card decks (#583) ------------------------------------------------
  // One card of a deck shows at a time, picked by name or with the arrows.
  // A rotating deck waits while it is pointed at or used, and never moves
  // for someone whose device asks for less motion.
  const still = window.matchMedia("(prefers-reduced-motion: reduce)");
  for (const deck of document.querySelectorAll(".deck")) {
    const names = Array.from(deck.querySelectorAll(":scope > .deck-head [role=tab]"));
    const cards = Array.from(deck.querySelectorAll(":scope > .deck-cards > .deck-card"));
    if (!cards.length) continue;
    const pause = deck.querySelector(":scope > .deck-head .deck-pause");
    const seconds = Number(deck.dataset.rotate) || 0;
    let shown = 0, paused = false, timer = 0;
    const held = () => paused || still.matches || document.hidden
      || deck.matches(":hover") || deck.contains(document.activeElement);
    const wait = () => {
      clearTimeout(timer);
      deck.classList.remove("is-counting");
      if (pause) pause.hidden = still.matches;
      if (!seconds || cards.length < 2 || held()) return;
      void deck.offsetWidth; // starts the progress line again
      deck.style.setProperty("--deck-time", seconds + "s");
      deck.classList.add("is-counting");
      timer = setTimeout(() => show(shown + 1), seconds * 1000);
    };
    const show = (at, focus) => {
      shown = (at + cards.length) % cards.length;
      cards.forEach((card, i) => card.classList.toggle("is-shown", i === shown));
      names.forEach((name, i) => {
        name.setAttribute("aria-selected", String(i === shown));
        name.tabIndex = i === shown ? 0 : -1;
      });
      if (focus && names[shown]) names[shown].focus();
      wait();
    };
    names.forEach((name, i) => name.addEventListener("click", (event) => { event.preventDefault(); show(i); }));
    deck.querySelector(":scope > .deck-head nav").addEventListener("keydown", (event) => {
      const back = getComputedStyle(deck).direction === "rtl" ? -1 : 1;
      const to = { ArrowRight: shown + back, ArrowLeft: shown - back, Home: 0, End: cards.length - 1 }[event.key];
      if (to === undefined) return;
      event.preventDefault();
      show(to, true);
    });
    deck.querySelector(":scope > .deck-head .deck-previous").addEventListener("click", () => show(shown - 1));
    deck.querySelector(":scope > .deck-head .deck-next").addEventListener("click", () => show(shown + 1));
    if (pause) {
      const words = [pause.textContent, pause.dataset.resume];
      // The press leaves the button focused, which would hold the deck: a
      // press of "resume" is taken as leave to go on.
      pause.addEventListener("click", () => {
        paused = !paused;
        pause.textContent = words[paused ? 1 : 0];
        if (!paused) pause.blur();
        wait();
      });
    }
    for (const name of ["pointerenter", "pointerleave", "focusin", "focusout"]) {
      deck.addEventListener(name, () => setTimeout(wait));
    }
    still.addEventListener("change", wait);
    document.addEventListener("visibilitychange", wait);
    show(0);
  }

  // ----- edit mode shortcut (step 48) -------------------------------------
  // Ctrl/Cmd+E opens edit mode, as in Homarr. Only admins' pages have the
  // link it follows.
  const editLink = document.querySelector('.board-tools a[href*="edit=1"]');
  if (editLink) {
    document.addEventListener("keydown", (event) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "e") {
        event.preventDefault();
        window.location.href = editLink.href;
      }
    });
  }

  // Keys 1 to 5 open the first five tabs, as Homarr's (#116): not while
  // typing, with a modifier, or while a dialog is open.
  document.addEventListener("keydown", (event) => {
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || !/^[1-5]$/.test(event.key)) return;
    const at = event.target;
    if (at && at.closest && at.closest("input, textarea, select, [contenteditable], dialog")) return;
    if (document.querySelector("dialog[open]")) return;
    const link = document.querySelectorAll(".board-tabs ul a")[Number(event.key) - 1];
    if (!link) return;
    event.preventDefault();
    link.click();
  });

  // ----- the "saved" toast ------------------------------------------------
  // Edit mode comes back with a toast (as Homarr's). It goes by itself after
  // a few seconds, not while it is pointed at or focused, and has a close
  // button; reloading the page doesn't show it again.
  const toast = document.querySelector("[data-toast]");
  if (toast) {
    try {
      const url = new URL(window.location.href);
      url.searchParams.delete("notice");
      window.history.replaceState(null, "", url.pathname + url.search + url.hash);
    } catch (e) { /* the toast still works */ }
    const close = document.createElement("button");
    close.type = "button";
    close.className = "toast-close";
    close.setAttribute("aria-label", toast.dataset.closeLabel || "×");
    close.textContent = "×";
    close.addEventListener("click", () => toast.remove());
    // The region was empty when the page loaded; filling it now makes
    // screen readers announce it.
    const message = document.createElement("span");
    message.textContent = toast.dataset.text || "";
    toast.append(message, close);
    let held = false;
    toast.addEventListener("pointerenter", () => { held = true; });
    toast.addEventListener("pointerleave", () => { held = false; });
    toast.addEventListener("focusin", () => { held = true; });
    toast.addEventListener("focusout", () => { held = false; });
    const gone = () => { if (held) { window.setTimeout(gone, 2000); } else { toast.remove(); } };
    window.setTimeout(gone, 6000);
  }

  // ----- the month calendar's today -------------------------------------
  // The server marks the site's day. The clocks show the viewer's own, so the
  // mark follows the viewer too: the two never disagree in the evening.
  function markToday() {
    const now = new Date();
    const two = (n) => String(n).padStart(2, "0");
    const today = now.getFullYear() + "-" + two(now.getMonth() + 1) + "-" + two(now.getDate());
    for (const grid of document.querySelectorAll("table.month-grid")) {
      const day = grid.querySelector('time[datetime="' + today + '"]');
      // A day this grid doesn't draw: leave the server's mark.
      if (!day) continue;
      for (const cell of grid.querySelectorAll(".month-today")) cell.classList.remove("month-today");
      day.closest("td").classList.add("month-today");
    }
  }
  markToday();
  setInterval(markToday, 10000);

  // ----- clocks ---------------------------------------------------------
  const clocks = Array.from(document.querySelectorAll("[data-clock-zone]"));
  function tick() {
    const now = new Date();
    for (const clock of clocks) {
      try {
        // Each clock's own settings (step 48): the date or not, 12- or
        // 24-hour, seconds or not. Old clocks have none: date and 24-hour.
        const format = clock.dataset.clockFormat || "HH:mm";
        const withDate = clock.dataset.clockFormat ? clock.hasAttribute("data-clock-date") : true;
        const options = {
          // No zone of its own: the viewer's (#288).
          timeZone: clock.hasAttribute("data-clock-viewer") ? undefined : clock.dataset.clockZone,
          hour: "2-digit",
          minute: "2-digit",
          hour12: format.startsWith("h"),
        };
        if (format.includes(":ss")) options.second = "2-digit";
        const timePart = clock.querySelector(".clock-time");
        if (timePart) {
          // The time and the date apart: the time large, the date under it.
          timePart.textContent = new Intl.DateTimeFormat(undefined, options).format(now);
          const datePart = clock.querySelector(".clock-date");
          if (datePart) {
            datePart.textContent = new Intl.DateTimeFormat(undefined, {
              timeZone: options.timeZone, weekday: "long", day: "numeric", month: "long",
            }).format(now);
          }
        } else {
          if (withDate) Object.assign(options, { weekday: "long", day: "numeric", month: "long" });
          clock.textContent = new Intl.DateTimeFormat(undefined, options).format(now);
        }
        clock.setAttribute("datetime", now.toISOString());
      } catch (e) {
        // An unknown zone: keep the time the server wrote.
      }
    }
  }
  if (clocks.length) {
    tick();
    setInterval(tick, 1000);
  }

  // ----- countdowns (step 48, 64e) --------------------------------------
  const countdowns = Array.from(document.querySelectorAll("[data-countdown-to]"));
  function countDown() {
    const now = Math.floor(Date.now() / 1000);
    for (const date of countdowns) {
      // A yearly date that comes while the page is open goes on to the next.
      if (date.dataset.countdownThen && Number(date.dataset.countdownTo) <= now) {
        date.dataset.countdownTo = date.dataset.countdownThen;
        delete date.dataset.countdownThen;
        date.setAttribute("datetime", new Date(Number(date.dataset.countdownTo) * 1000).toISOString());
      }
      const left = Number(date.dataset.countdownTo) - now;
      const shown = left > 0
        ? date.dataset.countdownWords
          .replace("{d}", String(Math.floor(left / 86400)))
          .replace("{h}", String(Math.floor(left / 3600) % 24))
          .replace("{m}", String(Math.floor(left / 60) % 60))
          .replace("{s}", String(left % 60))
        : date.dataset.countdownPassed;
      if (date.textContent !== shown) date.textContent = shown;
      const bar = date.parentElement.querySelector("progress[data-countdown-from]");
      if (bar) bar.value = Math.max(0, now - Number(bar.dataset.countdownFrom));
    }
  }
  if (countdowns.length) {
    countDown();
    setInterval(countDown, 1000);
  }

  // ----- timers (step 48, 64e) ------------------------------------------
  // Each browser keeps its own: the phase, the focus times done, and either
  // when it ends (running) or what is left (stopped).
  // Not while the board is being edited: its buttons would work under the editor.
  const editing = document.querySelector("#board[data-editing]");
  for (const box of editing ? [] : document.querySelectorAll("[data-timer]")) {
    const set = box.dataset;
    const key = "bottleship-timer-" + set.timer;
    const phaseLine = box.querySelector(".timer-phase");
    const leftLine = box.querySelector(".timer-left");
    const go = box.querySelector("[data-timer-go]");
    const lengths = { first: Number(set.first), short: Number(set.short), long: Number(set.long) };
    const fresh = () => ({ phase: "first", done: 0, left: lengths.first, ends: 0, over: false });
    let state = fresh();
    try {
      const kept = JSON.parse(localStorage.getItem(key));
      if (kept && lengths[kept.phase] && (set.pomodoro || kept.phase === "first") && Number.isFinite(kept.left) && Number.isFinite(kept.ends)
        && Number.isFinite(kept.done) && kept.left >= 0 && kept.left <= lengths[kept.phase]
        && kept.ends <= Date.now() + lengths[kept.phase] * 1000) {
        state = { phase: kept.phase, done: kept.done, left: kept.left, ends: kept.ends, over: kept.over === true };
      }
    } catch (e) {
      // Nothing kept, or storage is off: start fresh.
    }
    const keep = () => {
      try { localStorage.setItem(key, JSON.stringify(state)); } catch (e) { /* not kept */ }
    };
    const left = () => state.ends ? Math.max(0, Math.ceil((state.ends - Date.now()) / 1000)) : state.left;
    const two = (number) => String(number).padStart(2, "0");
    const say = (element, words) => { if (element.textContent !== words) element.textContent = words; };
    function draw() {
      const seconds = left();
      const hours = Math.floor(seconds / 3600);
      const rest = two(Math.floor(seconds / 60) % 60) + ":" + two(seconds % 60);
      say(leftLine, hours ? hours + ":" + rest : rest);
      say(phaseLine, state.over ? set.wordDone : { first: set.wordFirst, short: set.wordShort, long: set.wordLong }[state.phase]);
      say(go, state.ends ? set.wordPause : set.wordStart);
    }
    // On to the next phase; it starts by itself only if that is switched on.
    function next() {
      if (!set.pomodoro) {
        state = Object.assign(fresh(), { left: 0, over: true });
        return;
      }
      if (state.phase === "first") {
        state.done += 1;
        state.phase = state.done % Number(set.sessions) === 0 ? "long" : "short";
      } else {
        state.phase = "first";
      }
      state.left = lengths[state.phase];
      const auto = state.phase === "first" ? set.autoFocus : set.autoBreaks;
      state.ends = auto ? Date.now() + state.left * 1000 : 0;
    }
    function step() {
      if (state.ends && left() === 0) { next(); keep(); }
      draw();
    }
    go.addEventListener("click", () => {
      if (state.ends) {
        state.left = left();
        state.ends = 0;
      } else {
        if (state.over) state = fresh();
        state.ends = Date.now() + state.left * 1000;
      }
      keep();
      draw();
    });
    box.querySelector("[data-timer-reset]").addEventListener("click", () => { state = fresh(); keep(); draw(); });
    const skip = box.querySelector("[data-timer-skip]");
    if (skip) skip.addEventListener("click", () => { next(); keep(); draw(); });
    box.querySelector(".timer-buttons").hidden = false;
    step();
    setInterval(step, 500);
  }

  // ----- app lights -----------------------------------------------------
  const board = document.querySelector(".board");
  if (!board) return;

  const statusUrl = board.dataset.statusUrl;
  function setLight(element, up) {
    const word = up === true ? "up" : up === false ? "down" : "unknown";
    element.className = "status status-" + word;
    const shown = board.dataset["word" + word.charAt(0).toUpperCase() + word.slice(1)] || word;
    const said = word === "unknown" ? board.dataset.wordUnknownSaid || shown : shown;
    if (said === shown) {
      element.textContent = shown;
    } else {
      // "?" to look at, the words for a screen reader, as the server draws it.
      const mark = document.createElement("span");
      mark.setAttribute("aria-hidden", "true");
      mark.textContent = shown;
      const words = document.createElement("span");
      words.className = "visually-hidden";
      words.textContent = said;
      element.replaceChildren(mark, words);
    }
    element.title = said;
  }
  // Times in a widget come drawn as "2026-12-14 00:16 UTC" (readable without
  // script); here they become what a person says: "3 hours ago", "tomorrow",
  // or the date in their own zone, with the exact time on hover.
  function localTimes(root) {
    const lang = document.documentElement.lang || undefined;
    let relative;
    let dated;
    try {
      relative = new Intl.RelativeTimeFormat(lang, { numeric: "auto" });
      dated = new Intl.DateTimeFormat(lang, { dateStyle: "medium", timeStyle: "short" });
    } catch (e) {
      return;
    }
    const units = [["day", 86400], ["hour", 3600], ["minute", 60]];
    for (const time of root.querySelectorAll("time.widget-when[datetime]")) {
      const at = new Date(time.getAttribute("datetime"));
      if (Number.isNaN(at.getTime())) continue;
      const seconds = (at.getTime() - Date.now()) / 1000;
      let text = dated.format(at);
      if (Math.abs(seconds) < 7 * 86400) {
        const [unit, size] = units.find(([, size]) => Math.abs(seconds) >= size) || ["minute", 60];
        text = relative.format(Math.round(seconds / size), unit);
      }
      time.title = dated.format(at);
      time.textContent = text;
    }
  }
  // The same shape the page draws: a note, or a list of lines.
  function drawWidget(box, widget) {
    // The server draws each widget as the page does (its face, a table or a
    // list); its markup is built and escaped there, never from the app.
    if (typeof widget.html === "string") {
      // Alerts being picked, or a message being read, stay as they are until
      // that is done. A fold left open that shell.js has hidden since (the
      // line fits again) is not being read.
      if (box.closest(".bell-picking") || box.querySelector(".bell-whole[open]:not([hidden])")) return;
      // Only when it changed, so screen readers aren't told the same again.
      if (box.drawnHtml !== widget.html) {
        box.innerHTML = widget.html;
        box.drawnHtml = widget.html;
        localTimes(box);
        box.dispatchEvent(new CustomEvent("alerts-drawn", { bubbles: true }));
      }
      return;
    }
    const part = (tag, className, text) => {
      const element = document.createElement(tag);
      element.className = className;
      element.textContent = String(text);
      return element;
    };
    let drawn;
    if (typeof widget.note === "string") {
      drawn = part("p", "widget-note", widget.note);
    } else {
      drawn = document.createElement("ul");
      drawn.className = "widget-lines";
      let lastDay = null;
      for (const line of widget.lines || []) {
        // Calendar lines: a heading when the day changes (as the page does).
        if (typeof line.day === "string" && line.day !== lastDay) {
          drawn.appendChild(part("li", "widget-day", line.day));
        }
        lastDay = typeof line.day === "string" ? line.day : null;
        const item = document.createElement("li");
        const looks = ["plain", "number", "bar", "day", "past"];
        item.className = "look-" + (looks.includes(line.look) ? line.look : "plain");
        item.appendChild(part("span", "widget-main", line.main || ""));
        if (line.look === "bar" && Array.isArray(line.bar)) {
          const bar = part("progress", "widget-bar", Number(line.bar[0]) || 0);
          bar.setAttribute("value", String(Number(line.bar[0]) || 0));
          bar.setAttribute("max", String(Number(line.bar[1]) || 1));
          bar.setAttribute("aria-label", line.main || "");
          item.appendChild(bar);
        }
        if (Array.isArray(line.when)) {
          const when = part("time", "widget-when", line.when[1] || "");
          when.setAttribute("datetime", String(line.when[0] || ""));
          item.appendChild(when);
        }
        if (line.sub) item.appendChild(part("span", "widget-sub", line.sub));
        drawn.appendChild(item);
      }
    }
    // Only when it changed, so screen readers aren't told the same again.
    const old = box.firstElementChild;
    if (!old || old.outerHTML !== drawn.outerHTML) box.replaceChildren(drawn);
  }
  async function refresh() {
    try {
      const answer = await fetch(statusUrl, { credentials: "same-origin", cache: "no-store" });
      if (!answer.ok) return;
      const data = await answer.json();
      for (const tile of data.tiles || []) {
        const light = board.querySelector('[data-status-for="' + Number(tile.id) + '"]');
        if (light) setLight(light, tile.up);
      }
      for (const widget of data.widgets || []) {
        const box = board.querySelector('[data-widget-for="' + Number(widget.id) + '"]');
        if (box) drawWidget(box, widget);
      }
      // Default's top over the board, drawn by the server as the rest.
      const day = document.querySelector("[data-day]");
      if (day && data.day) day.innerHTML = data.day;
    } catch (e) {
      // Offline for a moment: try again next time.
    }
  }
  localTimes(board);
  if (statusUrl) {
    setInterval(refresh, 30000);
    // An Alerts item's Refresh: the same reading, now.
    board.addEventListener("click", (event) => {
      const link = event.target.closest("[data-refresh-board]");
      if (!link || event.ctrlKey || event.metaKey || event.shiftKey) return;
      event.preventDefault();
      refresh();
    });
  }

  // ----- editing: drag to move, drag the corner to resize ---------------
  if (!board.classList.contains("editing")) return;
  // A board laid out by its layouts is moved and resized on the board (#382).
  if (!board.dataset.arrangeUrl) return;
  const announce = document.querySelector("[data-announce]");
  const say = (words) => { if (announce) announce.textContent = words; };

  // Sends a change and says whether Bottleship took it. The script's own
  // requests are answered "204 No Content" when saved; anything else (a
  // refused request, a redirect to the sign-in page, a tile deleted in another
  // tab, the server down) means it was NOT saved, and the person must not be
  // told it was.
  async function post(url, fields) {
    try {
      const answer = await fetch(url, {
        method: "POST",
        credentials: "same-origin",
        redirect: "manual",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: new URLSearchParams(fields).toString(),
      });
      return answer.status === 204;
    } catch (e) {
      return false;
    }
  }

  // The change didn't save. Say so, then show the page as it really is.
  function failed() {
    say(board.dataset.wordFailed || "Not saved");
    setTimeout(() => location.reload(), 2500);
  }

  // A tile's other forms carry the size it had when the page loaded. After a
  // drag-resize they must carry the new one, or pressing "Save tile" or "Set
  // size" would quietly put the old size back.
  function syncSizeFields(tile, width, height) {
    for (const field of tile.querySelectorAll('select[name="width"], input[name="width"]')) {
      field.value = String(width);
    }
    for (const field of tile.querySelectorAll('select[name="height"], input[name="height"]')) {
      field.value = String(height);
    }
  }

  const tiles = () => Array.from(board.querySelectorAll(":scope > li[data-tile]"));
  let dragged = null;

  for (const tile of tiles()) {
    const handle = tile.querySelector(".drag-handle");
    if (handle) {
      handle.addEventListener("pointerdown", () => { tile.draggable = true; });
    }
    tile.addEventListener("dragstart", (event) => {
      dragged = tile;
      tile.classList.add("dragging");
      event.dataTransfer.effectAllowed = "move";
      event.dataTransfer.setData("text/plain", tile.dataset.tile);
    });
    tile.addEventListener("dragover", (event) => {
      if (!dragged || dragged === tile) return;
      event.preventDefault();
      const box = tile.getBoundingClientRect();
      const after = event.clientY > box.top + box.height / 2 ||
        (event.clientY > box.top && event.clientX > box.left + box.width / 2);
      board.insertBefore(dragged, after ? tile.nextSibling : tile);
    });
    tile.addEventListener("dragend", async () => {
      tile.classList.remove("dragging");
      tile.draggable = false;
      if (!dragged) return;
      const order = tiles().map((t) => t.dataset.tile);
      const place = order.indexOf(dragged.dataset.tile) + 1;
      dragged = null;
      const saved = await post(board.dataset.arrangeUrl, { id: board.dataset.dashboard, order: order.join(",") });
      if (!saved) { failed(); return; }
      say((tile.dataset.title || "") + ": " + (board.dataset.wordMoved || "moved to place") + " " + place);
    });

    const corner = tile.querySelector(".resize-handle");
    if (!corner) continue;
    corner.addEventListener("pointerdown", (event) => {
      event.preventDefault();
      corner.setPointerCapture(event.pointerId);
      const style = getComputedStyle(board);
      const columns = style.gridTemplateColumns.split(" ").filter(Boolean).length || 1;
      const gap = parseFloat(style.columnGap) || 0;
      const cell = (board.clientWidth - gap * (columns - 1)) / columns;
      const row = parseFloat(style.gridAutoRows) || cell;
      // Count how far the corner moved, in whole cells, from the size the
      // tile had: the editing tools make tiles taller than one row, so the
      // tile's own height on screen isn't a guide.
      const startX = event.clientX, startY = event.clientY;
      const startWidth = Number(tile.dataset.width), startHeight = Number(tile.dataset.height);
      let width = startWidth, height = startHeight;
      const move = (e) => {
        width = Math.max(1, Math.min(4, startWidth + Math.round((e.clientX - startX) / (cell + gap))));
        height = Math.max(1, Math.min(3, startHeight + Math.round((e.clientY - startY) / (row + gap))));
        tile.className = tile.className.replace(/\bw\d\b/, "w" + width).replace(/\bh\d\b/, "h" + height);
      };
      const stop = () => {
        corner.removeEventListener("pointermove", move);
        corner.removeEventListener("pointerup", done);
        corner.removeEventListener("pointercancel", cancel);
      };
      const done = async () => {
        stop();
        if (width === startWidth && height === startHeight) return;
        const saved = await post(board.dataset.resizeUrl, { id: tile.dataset.tile, width, height, script: "1" });
        if (!saved) { failed(); return; }
        tile.dataset.width = width;
        tile.dataset.height = height;
        syncSizeFields(tile, width, height);
        say((tile.dataset.title || "") + ": " + width + " × " + height);
      };
      // The browser took the touch away (a scroll, a call): put the tile back
      // as it was rather than leave a size on screen that was never saved.
      const cancel = () => {
        stop();
        width = startWidth;
        height = startHeight;
        tile.className = tile.className.replace(/\bw\d\b/, "w" + width).replace(/\bh\d\b/, "h" + height);
      };
      corner.addEventListener("pointermove", move);
      corner.addEventListener("pointerup", done);
      corner.addEventListener("pointercancel", cancel);
    });
  }
})();
