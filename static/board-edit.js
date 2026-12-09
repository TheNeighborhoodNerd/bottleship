// Edit mode for boards (roadmap step 48, s64 part 64b). Loaded only on an
// admin's board page opened with ?edit=1. It works the way Homarr's edit
// mode does (docs/plans/reference/2026-11-21-homarr-2.14-dissection.md,
// section 2): every change happens on a copy of the board in this page, and
// the pencil sends the whole board at once to /admin/board/save, which
// checks all of it again and saves it or refuses it whole.
//
// The board stays as it is while editing (2026-11-26: "look and act
// identical" to Homarr): no toolbar row, no help paragraph, no dashed
// outlines. The pencil where "Edit on the board" was saves and stops
// editing; "+" beside it adds items, tabs and containers and picks the
// layout being arranged; "?" holds the how-to; each card has a short hint for
// screen readers. A saved board comes back with a toast.
//
// - Drag a card to move it, drag one of its eight handles to resize it (a
//   mouse after 4 px, a finger after a 200 ms hold). With the keyboard:
//   Enter or Space picks the focused card up, arrows move it, Shift and
//   arrows resize it, Enter puts it down, Escape puts it back.
// - A card put down on exactly one other swaps places with it; otherwise
//   what it covers is pushed down. Nothing moves up into a gap.
// - The board's own tabs switch tabs in place while editing.
// - Leaving with changes that aren't saved asks first, in the page's own
//   dialog. Ctrl/Cmd+E saves, as the pencil does.
//
// Places are shown by setting each card's grid-area from the script (the
// page's strict rules allow that; they don't allow style="" in the HTML).
// Nothing here puts text into the page as HTML: names go in as text only.
"use strict";

(function () {
  // Clocks tick here too, in the viewer's own zone unless the clock chose one,
  // as on the board itself (#288, #326): edit mode doesn't load dashboard.js.
  const clocks = Array.from(document.querySelectorAll("[data-clock-zone]"));
  function tickClocks() {
    const now = new Date();
    for (const clock of clocks) {
      try {
        const format = clock.dataset.clockFormat || "HH:mm";
        const options = {
          timeZone: clock.hasAttribute("data-clock-viewer") ? undefined : clock.dataset.clockZone,
          hour: "2-digit",
          minute: "2-digit",
          hour12: format.startsWith("h"),
        };
        if (format.includes(":ss")) options.second = "2-digit";
        const timePart = clock.querySelector(".clock-time");
        if (timePart) {
          timePart.textContent = new Intl.DateTimeFormat(undefined, options).format(now);
          const datePart = clock.querySelector(".clock-date");
          if (datePart) {
            datePart.textContent = new Intl.DateTimeFormat(undefined, {
              timeZone: options.timeZone, weekday: "long", day: "numeric", month: "long",
            }).format(now);
          }
        }
      } catch (e) {
        // An unknown zone: keep the time the server wrote.
      }
    }
  }
  if (clocks.length) {
    tickClocks();
    setInterval(tickClocks, 1000);
  }

  const board = document.getElementById("board");
  if (!board || !board.hasAttribute("data-editing")) return;
  document.documentElement.classList.add("js");

  let state, words;
  try {
    state = JSON.parse(board.dataset.boardState);
    words = JSON.parse(board.dataset.boardWords);
  } catch (e) {
    return;
  }
  const announce = document.querySelector("[data-announce]");
  const problemsBox = document.querySelector("[data-board-problems]");
  const say = (text) => { if (announce) announce.textContent = text; };
  let dirty = false;
  let saving = false;
  let made = 0;
  const newId = () => "n" + (++made);
  const key = (id) => String(id);

  // ----- the board as data -------------------------------------------------

  const layouts = state.layouts.slice().sort((a, b) => a.breakpoint - b.breakpoint);
  const base = layouts.find((l) => l.base) || layouts[layouts.length - 1];
  function layoutForWidth(width) {
    let pick = layouts[0];
    for (const l of layouts) if (l.breakpoint <= width) pick = l;
    return pick;
  }
  let layout = layoutForWidth(window.innerWidth);

  const tabs = new Map(state.tabs.map((t) => [key(t.id), t]));
  const containers = new Map(state.containers.map((c) => [key(c.id), c]));
  const items = new Map(state.items.map((i) => [key(i.id), i]));
  const kinds = new Map(state.kinds.map((k) => [k.kind, k]));
  let currentTab = (() => {
    const shown = board.querySelector(".board-tab-panel:not([hidden])");
    return shown ? shown.dataset.tab : key(state.tabs[0].id);
  })();

  const placeOf = (thing, l = layout) => thing.places[key(l.id)];
  // One parent in every layout (see src/boards/shape.rs): Base's, else any.
  function parentOf(thing) {
    const p = thing.places[key(base.id)] || Object.values(thing.places)[0];
    return p ? key(p.parent) : null;
  }
  function setParent(thing, parent) {
    for (const p of Object.values(thing.places)) p.parent = parent;
  }
  // A tab has its layout's columns and grows; a container has its own width
  // and height in each layout.
  function area(parent, l = layout) {
    if (tabs.has(parent)) return { cols: l.columns, rows: null };
    const c = containers.get(parent);
    const p = c && placeOf(c, l);
    return p ? { cols: p.w, rows: p.h } : { cols: l.columns, rows: null };
  }
  function children(parent, l = layout) {
    const out = [];
    for (const [id, c] of containers) {
      const p = placeOf(c, l);
      if (p && key(p.parent) === parent) out.push({ id, thing: c, kind: "container", p });
    }
    for (const [id, i] of items) {
      const p = placeOf(i, l);
      if (p && key(p.parent) === parent) out.push({ id, thing: i, kind: "item", p });
    }
    return out;
  }
  // The edges a handle moves: the opposite ones stay put.
  const EDGES = { n: [0, -1], ne: [1, -1], e: [1, 0], se: [1, 1], s: [0, 1], sw: [-1, 1], w: [-1, 0], nw: [-1, -1] };

  const rtl = () => getComputedStyle(board).direction === "rtl";
  const overlaps = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

  // The first free place, rows from the top, each row from the left (the
  // same rule as src/boards/grid.rs).
  function firstFree(taken, cols, w, h, rows) {
    if (w > cols || w < 1 || h < 1) return null;
    const lowest = taken.reduce((m, t) => Math.max(m, t.y + t.h), 0);
    const last = rows == null ? lowest : rows - h;
    for (let y = 0; y <= last; y++) {
      for (let x = 0; x <= cols - w; x++) {
        const place = { x, y, w, h };
        if (!taken.some((t) => overlaps(t, place))) return place;
      }
    }
    return null;
  }

  // Gives `thing` a place in `parent` in every layout. Returns false (and
  // changes nothing) when a container is full in one of them.
  function placeIn(thing, parent, w, h) {
    const found = {};
    for (const l of layouts) {
      const { cols, rows } = area(parent, l);
      const taken = children(parent, l).filter((c) => c.thing !== thing).map((c) => c.p);
      const place = firstFree(taken, cols, Math.min(w, cols), h, rows);
      if (!place) return false;
      found[key(l.id)] = Object.assign({ parent: parent }, place);
    }
    thing.places = found;
    return true;
  }

  // Homarr's rule for putting a card down (its dnd/engine.ts; dissection
  // 2-edit-mode.md 1.7, #116):
  // 1. Moved onto exactly one other item (not a container), the two swap
  //    places if both fit: it takes the other's spot, the other takes its old one.
  // 2. Otherwise it stays where it was put and every item it covers is pushed
  //    straight down, in reading order, below what it hits.
  // 3. Containers are never pushed: a card put on one goes below it.
  // 4. Nothing floats up into a gap the person left.
  // `from` is where the card was before (for a swap). Returns false, and
  // changes nothing, when the result doesn't fit (a full container).
  function settle(parent, moved, from, l = layout) {
    const all = children(parent, l);
    const me = all.find((c) => c.thing === moved);
    if (!me) return true;
    const mine = me.p;
    const others = all.filter((c) => c.thing !== moved);
    const before = new Map(all.map((c) => [c.thing, Object.assign({}, c.p)]));
    const undo = () => {
      for (const [thing, place] of before) Object.assign(placeOf(thing, l), place);
      return false;
    };
    const { cols, rows } = area(parent, l);
    const fits = (p) => p.x >= 0 && p.y >= 0 && p.x + p.w <= cols && (rows == null || p.y + p.h <= rows);
    const moving = from && (from.x !== mine.x || from.y !== mine.y) && from.w === mine.w && from.h === mine.h;
    if (moving) {
      const hit = others.filter((o) => overlaps(o.p, mine));
      if (hit.length === 1 && hit[0].kind === "item") {
        const other = hit[0].p;
        const mineThere = { x: other.x, y: other.y, w: mine.w, h: mine.h };
        const otherThere = { x: from.x, y: from.y, w: other.w, h: other.h };
        const third = others.filter((o) => o !== hit[0]).map((o) => o.p);
        if (fits(mineThere) && fits(otherThere) && !overlaps(mineThere, otherThere) &&
            !third.some((t) => overlaps(t, mineThere) || overlaps(t, otherThere))) {
          Object.assign(mine, { x: mineThere.x, y: mineThere.y });
          Object.assign(other, { x: otherThere.x, y: otherThere.y });
          return true;
        }
      }
    }
    // Containers stay; the card goes below any it lands on.
    const fixed = others.filter((o) => o.kind === "container").map((o) => o.p);
    for (let guard = 0; guard < 1000; guard++) {
      const under = fixed.filter((f) => overlaps(f, mine));
      if (!under.length) break;
      mine.y = Math.max(...under.map((f) => f.y + f.h));
    }
    fixed.push(mine);
    const pushed = others.filter((o) => o.kind === "item");
    pushed.sort((a, b) => a.p.y - b.p.y || a.p.x - b.p.x || String(a.id).localeCompare(String(b.id)));
    for (const o of pushed) {
      for (let guard = 0; guard < 1000; guard++) {
        const hit = fixed.filter((f) => overlaps(f, o.p));
        if (!hit.length) break;
        o.p.y = Math.max(...hit.map((f) => f.y + f.h));
      }
      fixed.push(o.p);
    }
    if (!fits(mine) || pushed.some((o) => !fits(o.p))) return undo();
    return true;
  }

  // ----- showing it ----------------------------------------------------------

  const elementOf = (id, kind) => document.getElementById((kind === "item" ? "i" : "c") + id);
  const gridOf = (section) => document.getElementById("g" + section);

  function draw() {
    for (const id of tabs.keys()) {
      const grid = gridOf(id);
      if (grid) grid.style.setProperty("--cols", String(layout.columns));
    }
    const show = (id, thing, kind) => {
      const el = elementOf(id, kind);
      const p = placeOf(thing);
      if (!el) return;
      if (p) el.style.gridArea = (p.y + 1) + " / " + (p.x + 1) + " / span " + p.h + " / span " + p.w;
      if (kind === "container" && p) {
        const grid = gridOf(id);
        if (grid) grid.style.setProperty("--cols", String(p.w));
      }
    };
    for (const [id, c] of containers) show(id, c, "container");
    for (const [id, i] of items) show(id, i, "item");
    // While arranging a narrower layout, the board is as narrow as it.
    const next = layouts[layouts.indexOf(layout) + 1];
    board.style.maxInlineSize = next ? (next.breakpoint - 1) + "px" : "";
  }

  function words_placed(p) {
    return words.placed.replace("{x}", p.x + 1).replace("{y}", p.y + 1).replace("{w}", p.w).replace("{h}", p.h);
  }

  function changed() {
    dirty = true;
    if (problemsBox) problemsBox.textContent = "";
    // "Nothing here yet." goes once there is something here, and comes back
    // if the last card is removed.
    const empty = document.querySelector(".board-empty");
    if (empty) empty.hidden = items.size + containers.size > 0;
  }

  // ----- building pieces of the page (text only, never HTML) ------------------

  function make(tag, attributes, text) {
    const el = document.createElement(tag);
    for (const [name, value] of Object.entries(attributes || {})) el.setAttribute(name, value);
    if (text != null) el.textContent = text;
    return el;
  }

  // A Lucide icon from the page's own sprite (DESIGN.md: Icons).
  const spriteUse = document.querySelector("svg.icon use");
  const sprite = spriteUse ? (spriteUse.getAttribute("href") || "").split("#")[0] : "/static/icons/ui.svg";
  function icon(name) {
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    svg.setAttribute("class", "icon");
    svg.setAttribute("aria-hidden", "true");
    svg.setAttribute("focusable", "false");
    const use = document.createElementNS(ns, "use");
    use.setAttribute("href", sprite + "#" + name);
    svg.append(use);
    return svg;
  }

  // A button with an icon before its words.
  function iconButton(name, text, onClick, extra) {
    const b = button("", onClick, extra);
    b.append(icon(name), make("span", {}, text));
    return b;
  }

  function button(text, onClick, extra) {
    const b = make("button", Object.assign({ type: "button" }, extra || {}), text);
    b.addEventListener("click", onClick);
    return b;
  }

  // A small dialog that asks for a name (and, for a container, whether it can
  // be closed). Calls back with the answers, or not at all when cancelled.
  function ask(title, withCollapsible, done, initial, okText) {
    const dialog = make("dialog", { class: "board-dialog", "aria-label": title });
    const form = make("form", { method: "dialog" });
    form.append(make("h2", {}, title));
    const label = make("label", {}, words.name + " ");
    const input = make("input", { type: "text", maxlength: "64", required: "" });
    if (initial) input.value = initial;
    label.append(input);
    form.append(label);
    let check = null;
    if (withCollapsible) {
      const line = make("label", {}, " " + words.collapsible);
      check = make("input", { type: "checkbox" });
      line.prepend(check);
      form.append(line);
    }
    const ok = make("button", { type: "submit", value: "ok" }, okText || words.add);
    const cancel = make("button", { type: "submit", value: "cancel", formnovalidate: "" }, words.close);
    form.append(ok, cancel);
    dialog.append(form);
    document.body.append(dialog);
    dialog.addEventListener("close", () => {
      const name = input.value.trim();
      dialog.remove();
      // Back to "+" first; a new container then takes focus itself.
      if (typeof addSummary !== "undefined") addSummary.focus();
      if (dialog.returnValue === "ok" && name) done(name, check ? check.checked : false);
    });
    dialog.showModal();
    input.focus();
    input.select();
  }

  // ----- cards: tools, dragging and the keyboard ------------------------------

  // One short hint every card points at (not the whole how-to).
  function cardHint() {
    let hint = document.getElementById("board-card-hint");
    if (!hint) {
      hint = make("span", { id: "board-card-hint", hidden: "" }, words.card_hint);
      board.after(hint);
    }
    return hint;
  }

  function cardTools(el, id, kind) {
    if (el.querySelector(":scope > .board-card-tools")) return;
    el.setAttribute("tabindex", "0");
    el.setAttribute("aria-describedby", cardHint().id);
    if (kind === "container") el.setAttribute("aria-roledescription", words.container);
    // One corner menu holds the card's tools, so a small card never spills.
    const menu = make("details", { class: "board-card-tools board-card-menu" });
    const summary = make("summary", { "aria-label": words.menu, title: words.menu });
    summary.append(icon("ellipsis"));
    const tools = make("div", { class: "board-card-menu-list" });
    menu.append(summary, tools);
    // Only one menu open at a time; Escape closes it.
    menu.addEventListener("toggle", () => {
      if (!menu.open) return;
      for (const other of board.querySelectorAll(".board-card-menu[open]")) if (other !== menu) other.open = false;
      placeMenu(summary, tools);
    });
    menu.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && menu.open) { event.stopPropagation(); menu.open = false; summary.focus(); }
    });
    const thing = kind === "item" ? items.get(id) : containers.get(id);
    if (kind === "item" && !thing.isNew && board.dataset.itemUrl) {
      // Its settings page; leaving asks first when there are unsaved changes.
      const link = make("a", { href: board.dataset.itemUrl + "?id=" + encodeURIComponent(id) });
      link.append(icon("settings"), make("span", {}, words.settings));
      tools.append(link);
    }
    if (kind === "item" && kinds.has(thing.kind)) {
      tools.append(iconButton("layout-grid", words.duplicate, () => duplicate(id)));
    }
    const move = make("select", { "aria-label": words.move_to });
    move.addEventListener("focus", () => fillMoveTo(move, id, kind));
    move.addEventListener("change", () => { moveTo(id, kind, move.value); move.value = ""; });
    tools.append(move);
    // Move and size without dragging (WCAG 2.5.7).
    const steps = (label, buttons) => {
      const row = make("div", { class: "board-card-steps", role: "group", "aria-label": label });
      row.append(make("span", { "aria-hidden": "true" }, label));
      for (const [name, text, dx, dy, resize] of buttons) {
        const b = button("", () => nudge(id, kind, dx, dy, resize), { "aria-label": text, title: text });
        b.append(icon(name));
        row.append(b);
      }
      return row;
    };
    tools.append(
      steps(words.place, [["arrow-left", words.move_left, -1, 0, false], ["arrow-right", words.move_right, 1, 0, false],
        ["arrow-up", words.move_up, 0, -1, false], ["arrow-down", words.move_down, 0, 1, false]]),
      steps(words.size, [["chevrons-left-right", words.wider, 1, 0, true], ["chevrons-right-left", words.narrower, -1, 0, true],
        ["chevrons-up-down", words.taller, 0, 1, true], ["chevrons-down-up", words.shorter, 0, -1, true]]),
    );
    tools.append(iconButton("x", words.remove, () => remove(id, kind), { class: "board-card-remove" }));
    el.append(menu);
    // Eight handles, as Homarr's: each moves its own edges (#116).
    for (const edge of Object.keys(EDGES)) {
      el.append(make("span", { class: "board-resize board-resize-" + edge, "data-resize": edge, "aria-hidden": "true" }));
    }
    fillMoveTo(move, id, kind);

    el.addEventListener("pointerdown", (event) => pointerDown(event, id, kind));
    el.addEventListener("keydown", (event) => keys(event, el, id, kind));
  }

  // Tabs and containers something can move into: not itself or anything
  // inside it (a container can't go inside itself).
  function fillMoveTo(select, id, kind) {
    select.textContent = "";
    select.append(make("option", { value: "" }, words.move_to + "…"));
    const inside = (section) => {
      let at = section;
      for (let i = 0; i < 10 && at; i++) {
        if (at === id && kind === "container") return true;
        const c = containers.get(at);
        at = c ? parentOf(c) : null;
      }
      return false;
    };
    for (const [tabId, tab] of tabs) select.append(make("option", { value: tabId }, words.tab + ": " + (tab.name || tabId)));
    for (const [cId, c] of containers) {
      if (!inside(cId)) select.append(make("option", { value: cId }, words.container + ": " + (c.name || cId)));
    }
  }

  let dragging = null;

  function cellSize(parent) {
    const grid = gridOf(parent);
    const { cols } = area(parent);
    if (!grid) return null;
    const gap = parseFloat(getComputedStyle(grid).columnGap) || 0;
    const width = grid.getBoundingClientRect().width;
    return (width + gap) / cols;
  }

  // Dragging works like Homarr's: the card follows the pointer, a shadow
  // shows where it will land, and the other cards slide out of its way as it
  // moves. Without motion (the person's "Calm" switch or the system's), the
  // cards still move, they just don't glide.
  const still = () => document.documentElement.classList.contains("a11y-calm") ||
    matchMedia("(prefers-reduced-motion: reduce)").matches;

  // Slide the cards of `parent` from where they were to where draw() put
  // them (first, last, invert, play). `skip` is the card being dragged.
  function glide(parent, before, skip) {
    if (still()) return;
    for (const c of children(parent)) {
      const el = elementOf(c.id, c.kind);
      const was = before.get(el);
      if (!el || el === skip || !was) continue;
      const now = el.getBoundingClientRect();
      const dx = was.left - now.left, dy = was.top - now.top;
      if (!dx && !dy) continue;
      el.style.transition = "none";
      el.style.transform = "translate(" + dx + "px, " + dy + "px)";
      el.getBoundingClientRect();
      el.style.transition = "transform 200ms cubic-bezier(0.2, 0, 0, 1)";
      el.style.transform = "";
    }
  }
  function rectsOf(parent) {
    const out = new Map();
    for (const c of children(parent)) {
      const el = elementOf(c.id, c.kind);
      if (el) out.set(el, el.getBoundingClientRect());
    }
    return out;
  }

  // Starting: a mouse moves a card after 4 px, a finger after holding it
  // still for 200 ms (8 px leeway), so a quick swipe still scrolls the page
  // on a phone, as Homarr's (#116). A handle resizes; links and the card's
  // menu never start a drag.
  let pending = null;
  const NO_DRAG = ".board-card-tools, a, button, input, select, textarea, summary, [contenteditable], [role=button]";

  function pointerDown(event, id, kind) {
    if (event.button !== 0 || dragging || pending) return;
    const handle = event.target.closest("[data-resize]");
    if (!handle && event.target.closest(NO_DRAG)) return;
    // Only the card itself; a card inside a container is moved, not the
    // container around it.
    event.stopPropagation();
    const down = { clientX: event.clientX, clientY: event.clientY, pointerId: event.pointerId };
    pending = { id, kind, handle: handle ? handle.dataset.resize : null, down };
    if (event.pointerType === "touch") {
      pending.timer = setTimeout(() => { if (pending) begin(pending); }, 200);
    } else {
      // No text selection while a mouse may be about to drag.
      event.preventDefault();
    }
    window.addEventListener("pointermove", waitMove);
    window.addEventListener("pointerup", waitEnd);
    window.addEventListener("pointercancel", waitEnd);
  }
  function stopWaiting() {
    if (pending) clearTimeout(pending.timer);
    pending = null;
    window.removeEventListener("pointermove", waitMove);
    window.removeEventListener("pointerup", waitEnd);
    window.removeEventListener("pointercancel", waitEnd);
  }
  function waitMove(event) {
    if (!pending) return;
    const moved = Math.hypot(event.clientX - pending.down.clientX, event.clientY - pending.down.clientY);
    if (event.pointerType === "touch") {
      // Moving before the hold is up is a scroll, not a drag.
      if (moved > 8) stopWaiting();
      return;
    }
    if (moved >= 4) begin(pending, event);
  }
  function waitEnd(event) {
    if (pending && event.pointerId === pending.down.pointerId) stopWaiting();
  }
  // A finger that has picked a card up moves the card, not the page.
  board.addEventListener("touchmove", (event) => { if (dragging) event.preventDefault(); }, { passive: false });

  function begin(waiting, now) {
    const { id, kind, handle, down } = waiting;
    stopWaiting();
    const thing = kind === "item" ? items.get(id) : containers.get(id);
    const p = placeOf(thing);
    const parent = parentOf(thing);
    const pitch = cellSize(parent);
    const el = elementOf(id, kind);
    if (!p || !pitch || !el) return;
    try { el.setPointerCapture(down.pointerId); } catch (e) { /* the pointer is gone */ }
    el.classList.add("board-dragging");
    // Where every card in this grid stood, so each move starts from there.
    const snapshot = new Map(children(parent).map((c) => [c.thing, Object.assign({}, c.p)]));
    const shadow = document.createElement("div");
    shadow.className = "board-drop-shadow";
    shadow.setAttribute("aria-hidden", "true");
    shadow.style.gridArea = el.style.gridArea;
    const grid = gridOf(parent) || el.parentElement;
    grid.append(shadow);
    const box = el.getBoundingClientRect();
    dragging = {
      id, kind, thing, parent, pitch, handle, start: { x: down.clientX, y: down.clientY, scroll: window.scrollY },
      from: Object.assign({}, p), el, snapshot, shadow, box, target: Object.assign({}, p), last: now || down,
      // Right to left, column 1 is on the right: the pointer's x counts back.
      dir: getComputedStyle(grid).direction === "rtl" ? -1 : 1,
    };
    el.style.transition = "none";
    el.addEventListener("pointermove", onDrag);
    el.addEventListener("pointerup", endDrag, { once: true });
    el.addEventListener("pointercancel", cancelDrag, { once: true });
    if (scrolling) cancelAnimationFrame(scrolling);
    autoScroll();
    if (now) onDrag(now);
  }

  // Near the top or bottom of the window (16 % of its height) the page
  // scrolls while a card is held, faster nearer the edge (Homarr's).
  let scrolling = 0;
  function autoScroll() {
    scrolling = 0;
    if (!dragging) return;
    const y = dragging.last.clientY;
    const edge = window.innerHeight * 0.16;
    let speed = 0;
    const near = (from) => Math.min(1, Math.max(0, 1 - from / edge));
    if (y < edge) speed = -Math.ceil(24 * near(y));
    else if (y > window.innerHeight - edge) speed = Math.ceil(24 * near(window.innerHeight - y));
    if (speed) {
      window.scrollBy(0, speed);
      onDrag(dragging.last);
    }
    scrolling = requestAnimationFrame(autoScroll);
  }

  function restore(snapshot) {
    for (const [thing, place] of snapshot) Object.assign(placeOf(thing), place);
  }

  function onDrag(event) {
    if (!dragging) return;
    const { thing, parent, pitch, handle, start, from, el, snapshot, shadow, box, dir } = dragging;
    dragging.last = { clientX: event.clientX, clientY: event.clientY };
    const { cols, rows } = area(parent);
    const px = event.clientX - start.x, py = event.clientY - start.y + (window.scrollY - start.scroll);
    const dx = Math.round((dir * px) / pitch);
    const dy = Math.round(py / pitch);
    const want = Object.assign({}, from);
    if (handle) {
      const [ex, ey] = EDGES[handle] || [1, 1];
      const most = rows == null ? 32767 : rows;
      if (ex > 0) want.w = Math.max(1, Math.min(cols - from.x, from.w + dx, 24));
      if (ex < 0) {
        const left = Math.max(0, Math.min(from.x + from.w - 1, from.x + dx));
        want.x = Math.max(left, from.x + from.w - 24);
        want.w = from.x + from.w - want.x;
      }
      if (ey > 0) want.h = Math.max(1, Math.min(most - from.y, from.h + dy, 24));
      if (ey < 0) {
        const top = Math.max(0, Math.min(from.y + from.h - 1, from.y + dy));
        want.y = Math.max(top, from.y + from.h - 24);
        want.h = from.y + from.h - want.y;
      }
      // The card follows the pointer's edges; the shadow shows the cells.
      const growX = ex * dir * px, growY = ey * py;
      el.style.inlineSize = Math.max(pitch / 2, box.width + (ex ? growX : 0)) + "px";
      el.style.blockSize = Math.max(pitch / 2, box.height + (ey ? growY : 0)) + "px";
      el.style.transform = "translate(" + (ex < 0 ? dir * Math.min(dir * px, box.width - pitch / 2) : 0) + "px, " +
        (ey < 0 ? Math.min(py, box.height - pitch / 2) : 0) + "px)";
    } else {
      want.x = Math.max(0, Math.min(cols - from.w, from.x + dx));
      want.y = Math.max(0, Math.min(rows == null ? 32767 : rows - from.h, from.y + dy));
      el.style.transform = "translate(" + px + "px, " + py + "px)";
    }
    const t = dragging.target;
    if (want.x === t.x && want.y === t.y && want.w === t.w && want.h === t.h) return;
    dragging.target = want;
    // Make room for the card at its new spot, starting each time from the
    // board as it was, and slide the others there.
    const before = rectsOf(parent);
    restore(snapshot);
    Object.assign(placeOf(thing), want);
    // A spot that can't take it (a full container) is refused: everything
    // stays as it was and the grid is ringed red until the card moves on.
    const fine = settle(parent, thing, from);
    if (!fine) restore(snapshot);
    dragging.refused = !fine;
    (gridOf(parent) || el.parentElement).classList.toggle("board-refused", !fine);
    draw();
    shadow.hidden = !fine;
    shadow.style.gridArea = el.style.gridArea;
    // The dragged card itself stays where it started, moved by the pointer.
    el.style.gridArea = (from.y + 1) + " / " + (from.x + 1) + " / span " + from.h + " / span " + from.w;
    glide(parent, before, el);
  }

  function letGo(el, shadow) {
    shadow.remove();
    for (const ring of board.querySelectorAll(".board-refused")) ring.classList.remove("board-refused");
    el.classList.remove("board-dragging");
    el.removeEventListener("pointermove", onDrag);
    el.removeEventListener("pointerup", endDrag);
    el.removeEventListener("pointercancel", cancelDrag);
    const was = el.getBoundingClientRect();
    el.style.transform = "";
    el.style.inlineSize = "";
    el.style.blockSize = "";
    return was;
  }

  // The dropped card glides from under the pointer into its place.
  function landing(el, was) {
    if (still()) { el.style.transition = ""; return; }
    const now = el.getBoundingClientRect();
    el.style.transition = "none";
    el.style.transformOrigin = "0 0";
    el.style.transform = "translate(" + (was.left - now.left) + "px, " + (was.top - now.top) + "px) scale(" +
      (was.width / now.width) + ", " + (was.height / now.height) + ")";
    el.getBoundingClientRect();
    el.style.transition = "transform 180ms cubic-bezier(0.2, 0, 0, 1)";
    el.style.transform = "";
    const done = (event) => {
      if (event.target !== el || event.propertyName !== "transform") return;
      el.style.transformOrigin = "";
      el.removeEventListener("transitionend", done);
    };
    el.addEventListener("transitionend", done);
  }

  function endDrag() {
    if (!dragging) return;
    const { thing, el, from, shadow, snapshot } = dragging;
    const was = letGo(el, shadow);
    const p = placeOf(thing);
    if (p.x !== from.x || p.y !== from.y || p.w !== from.w || p.h !== from.h) {
      changed();
      say(words.dropped + " " + words_placed(p));
    } else {
      restore(snapshot);
    }
    dragging = null;
    draw();
    landing(el, was);
  }

  function cancelDrag() {
    if (!dragging) return;
    const { parent, el, shadow, snapshot } = dragging;
    const was = letGo(el, shadow);
    const before = rectsOf(parent);
    restore(snapshot);
    dragging = null;
    draw();
    glide(parent, before, el);
    landing(el, was);
  }
  // Escape while dragging puts everything back.
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && dragging) { event.preventDefault(); cancelDrag(); }
  });

  let picked = null;

  function keys(event, el, id, kind) {
    if (event.target !== el) return;
    const thing = kind === "item" ? items.get(id) : containers.get(id);
    const p = placeOf(thing);
    const parent = parentOf(thing);
    if (!p) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      if (picked && picked.thing === thing) {
        if (!settle(parent, thing, picked.from)) {
          Object.assign(p, picked.from);
          say(words.cancelled);
          el.classList.remove("board-picked");
          picked = null;
          draw();
          return;
        }
        changed();
        el.classList.remove("board-picked");
        picked = null;
        say(words.dropped + " " + words_placed(p));
      } else {
        picked = { thing, from: Object.assign({}, p) };
        el.classList.add("board-picked");
        say(words.picked + " " + words_placed(p));
      }
      draw();
      return;
    }
    if (!picked || picked.thing !== thing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      Object.assign(p, picked.from);
      picked = null;
      el.classList.remove("board-picked");
      say(words.cancelled);
      draw();
      return;
    }
    const back = rtl() ? -1 : 1;
    const step = { ArrowLeft: [-back, 0], ArrowRight: [back, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
    if (!step) return;
    event.preventDefault();
    const { cols, rows } = area(parent);
    if (event.shiftKey) {
      p.w = Math.max(1, Math.min(cols - p.x, p.w + step[0], 24));
      p.h = Math.max(1, Math.min(rows == null ? 24 : rows - p.y, p.h + step[1], 24));
    } else {
      p.x = Math.max(0, Math.min(cols - p.w, p.x + step[0]));
      p.y = Math.max(0, Math.min(rows == null ? 32767 : rows - p.h, p.y + step[1]));
    }
    say(words_placed(p));
    draw();
  }

  // The same steps as the arrow keys, for a pointer that can't drag (WCAG
  // 2.5.7): one cell at a time, then the card settles where it is.
  function nudge(id, kind, dx, dy, resize) {
    const thing = kind === "item" ? items.get(id) : containers.get(id);
    const p = thing && placeOf(thing);
    if (!p) return;
    const parent = parentOf(thing);
    const { cols, rows } = area(parent);
    const from = Object.assign({}, p);
    // Left and right are as seen: right to left, column 1 is on the right.
    if (!resize && rtl()) dx = -dx;
    if (resize) {
      p.w = Math.max(1, Math.min(cols - p.x, p.w + dx, 24));
      p.h = Math.max(1, Math.min(rows == null ? 24 : rows - p.y, p.h + dy, 24));
    } else {
      p.x = Math.max(0, Math.min(cols - p.w, p.x + dx));
      p.y = Math.max(0, Math.min(rows == null ? 32767 : rows - p.h, p.y + dy));
    }
    // At an edge nothing moves, and nothing is changed.
    if (p.x === from.x && p.y === from.y && p.w === from.w && p.h === from.h) return;
    if (!settle(parent, thing, from)) {
      Object.assign(p, from);
      say(words.cancelled);
      draw();
      return;
    }
    changed();
    say(words_placed(p));
    draw();
  }

  // Links and buttons inside cards don't work in edit mode, except the
  // editor's own tools.
  board.addEventListener("click", (event) => {
    if (event.target.closest(".board-card-tools")) return;
    if (event.target.closest("a, button, summary")) event.preventDefault();
  });

  // ----- adding, moving, duplicating, removing --------------------------------

  function newCard(id, title) {
    const li = make("li", { class: "tile board-new", id: "i" + id, "data-tile": id });
    li.append(make("h2", { class: "tile-title" }, title));
    li.append(make("p", { class: "tile-host" }, words.new_item));
    return li;
  }

  function newContainer(id, name) {
    const li = make("li", { class: "board-container", id: "c" + id });
    const section = make("section", { "aria-label": name });
    section.append(make("h2", { class: "board-container-title" }, name));
    const frame = make("div", { class: "board-frame" });
    frame.append(make("ul", { class: "board-grid", id: "g" + id }));
    section.append(frame);
    li.append(section);
    return li;
  }

  function addItem(definition) {
    const id = newId();
    const item = { id, kind: definition.kind, title: "", options: {}, places: {}, isNew: true };
    if (!placeIn(item, currentTab, definition.w, definition.h)) {
      say(words.full);
      return;
    }
    items.set(id, item);
    const card = newCard(id, definition.name);
    gridOf(currentTab).append(card);
    cardTools(card, id, "item");
    changed();
    draw();
    card.focus();
    say(definition.name + ": " + words_placed(placeOf(item)));
  }

  function duplicate(id) {
    const source = items.get(id);
    const definition = kinds.get(source.kind);
    if (!definition) return;
    const p = placeOf(source);
    const copy = {
      id: newId(), kind: source.kind, title: source.title || "", options: Object.assign({}, source.options || {}),
      places: {}, isNew: true,
      // Who may see it goes along (a copy of a copy names the first one).
      copyOf: source.isNew ? source.copyOf : source.id,
    };
    const parent = parentOf(source);
    if (!placeIn(copy, parent, p ? p.w : definition.w, p ? p.h : definition.h)) {
      say(words.full);
      return;
    }
    items.set(copy.id, copy);
    const card = newCard(copy.id, source.title || definition.name);
    gridOf(parent).append(card);
    cardTools(card, copy.id, "item");
    changed();
    draw();
    card.focus();
  }

  function moveTo(id, kind, target) {
    if (!target) return;
    const thing = kind === "item" ? items.get(id) : containers.get(id);
    const p = placeOf(thing, base) || placeOf(thing);
    const before = JSON.stringify(thing.places);
    if (!placeIn(thing, target, p ? p.w : 1, p ? p.h : 1)) {
      thing.places = JSON.parse(before);
      say(words.full);
      return;
    }
    const el = elementOf(id, kind);
    const grid = gridOf(target);
    if (el && grid) grid.append(el);
    showTabOf(target);
    changed();
    draw();
    if (el) el.focus();
  }

  function remove(id, kind) {
    if (!window.confirm(words.remove_ask)) return;
    const el = elementOf(id, kind);
    if (kind === "item") {
      items.delete(id);
    } else {
      // What was inside goes to where the container was.
      const container = containers.get(id);
      const parent = parentOf(container);
      containers.delete(id);
      for (const child of children(id, base)) {
        const p = child.p;
        placeIn(child.thing, parent, p.w, p.h);
        const childEl = elementOf(child.id, child.kind);
        if (childEl) gridOf(parent).append(childEl);
      }
    }
    if (el) el.remove();
    changed();
    draw();
  }

  // ----- the toolbar ----------------------------------------------------------

  function tabOf(section) {
    let at = section;
    for (let i = 0; i < 10 && at; i++) {
      if (tabs.has(at)) return at;
      const c = containers.get(at);
      at = c ? parentOf(c) : null;
    }
    return currentTab;
  }

  function showTab(tab) {
    currentTab = tab;
    for (const panel of board.querySelectorAll(".board-tab-panel")) panel.hidden = panel.dataset.tab !== tab;
    if (typeof fillTabs === "function" && tabs) fillTabs();
  }

  function showTabOf(section) { showTab(tabOf(section)); }

  // A card's menu is drawn over the page, under its button, so a small
  // card never clips it and the card's name never loses room to it.
  function placeMenu(opener, list) {
    const r = opener.getBoundingClientRect();
    // Fixed, but a card can be the containing block for "fixed" (its
    // containment), so the menu is placed from where (0, 0) really lands.
    // No glide: with less motion every transition still lasts 0.01ms, so
    // the measure below would read where the menu was, not (0, 0) (#379).
    list.style.transitionProperty = "none";
    list.style.position = "fixed";
    list.style.inset = "auto";
    list.style.left = "0px";
    list.style.top = "0px";
    list.style.maxHeight = "";
    list.style.overflowY = "auto";
    const origin = list.getBoundingClientRect();
    // Below the button when there is room, else above it; never taller than
    // the room it has, and it scrolls inside itself.
    const below = window.innerHeight - r.bottom - 12;
    const above = r.top - 12;
    let room = below;
    let top = r.bottom + 4;
    if (list.offsetHeight > below && above > below) {
      room = above;
      top = Math.max(8, r.top - 4 - Math.min(list.offsetHeight, above));
    }
    list.style.maxHeight = Math.max(96, Math.floor(room)) + "px";
    const width = list.offsetWidth;
    let left = document.dir === "rtl" ? r.left : r.right - width;
    left = Math.min(Math.max(8, left), window.innerWidth - width - 8);
    list.style.left = Math.round(left - origin.left) + "px";
    list.style.top = Math.round(top - origin.top) + "px";
  }


  // Light dismiss: a press outside, a scroll of the page or a resize closes
  // the open menus (+, ? and cards); Escape closes them and gives focus back.
  const MENUS = ".board-card-menu[open], .board-add-menu[open], .board-edit-help-menu[open]";
  function closeMenus(refocus) {
    for (const menu of document.querySelectorAll(MENUS)) {
      const inside = menu.contains(document.activeElement);
      menu.open = false;
      if (refocus && inside) {
        const summary = menu.querySelector(":scope > summary");
        if (summary) summary.focus();
      }
    }
  }
  document.addEventListener("pointerdown", (event) => {
    const target = event.target;
    for (const menu of document.querySelectorAll(MENUS)) {
      if (!(target instanceof Node && menu.contains(target))) menu.open = false;
    }
  }, true);
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && document.querySelector(MENUS) && !document.querySelector("dialog[open]")) {
      closeMenus(true);
    }
  });
  window.addEventListener("scroll", (event) => {
    const t = event.target;
    // Scrolling inside any open menu (a card's, +, or ? help) keeps it open.
    if (t instanceof Element && t.closest(MENUS)) return;
    closeMenus(false);
  }, true);
  window.addEventListener("resize", () => closeMenus(false));

  // The tools beside the pencil (drawn by the page; see dashboards.rs).
  const controls = document.querySelector("[data-board-controls]");
  const pencil = document.querySelector("[data-board-save]");

  // The board's own tabs switch in place while editing, as in Homarr,
  // instead of loading the page again and losing what was changed.
  function tabNav() {
    let nav = document.querySelector(".board-tabs");
    if (!nav) {
      nav = make("nav", { class: "board-tabs", "aria-label": words.tab });
      nav.append(make("ul"));
      board.before(nav);
    }
    return nav;
  }
  function fillTabs() {
    const nav = tabNav();
    const ul = nav.querySelector("ul");
    ul.textContent = "";
    let n = 0;
    for (const [id, tab] of tabs) {
      n += 1;
      const li = make("li");
      const a = make("a", { href: "#g" + id, "data-tab-link": id }, tab.name || id);
      if (n <= 5) a.setAttribute("aria-keyshortcuts", String(n));
      if (id === currentTab) a.setAttribute("aria-current", "page");
      li.append(a);
      ul.append(li);
    }
    // The shown tab's tools, beside the tabs (Homarr's tab menu, #116):
    // rename, move left or right, remove. The first tab stays first.
    let tools = nav.querySelector(".board-tab-tools");
    if (!tools) {
      tools = make("div", { class: "board-tab-tools", role: "group", "aria-label": words.tab_tools });
      nav.append(tools);
    }
    tools.textContent = "";
    const order = Array.from(tabs.keys());
    const at = order.indexOf(currentTab);
    tools.append(
      tabTool("pencil", words.rename_tab, () => renameTab(currentTab)),
      tabTool("arrow-left", words.tab_left, () => moveTab(currentTab, -1), at > 1 ? {} : { disabled: "" }),
      tabTool("arrow-right", words.tab_right, () => moveTab(currentTab, 1), at > 0 && at < order.length - 1 ? {} : { disabled: "" }),
    );
    if (at > 0) {
      const removeButton = tabTool("x", words.remove_tab, () => {
        if (removeButton.dataset.asked) { removeTab(currentTab); return; }
        removeButton.dataset.asked = "1";
        removeButton.classList.add("board-asking");
        say(words.remove_tab_ask);
        setTimeout(() => { delete removeButton.dataset.asked; removeButton.classList.remove("board-asking"); }, 4000);
      }, { title: words.remove_tab_ask });
      tools.append(removeButton);
    }
    // Tools for one tab only show while there is more than one, but a
    // single tab can still be renamed.
    nav.hidden = false;
    ul.hidden = tabs.size < 2;
  }

  // A tab tool: its icon, its words as its name and tooltip.
  function tabTool(name, text, onClick, extra) {
    const b = button("", onClick, Object.assign({ "aria-label": text, title: text, class: "icon-button" }, extra || {}));
    b.append(icon(name));
    return b;
  }

  function renameTab(id) {
    const tab = tabs.get(id);
    if (!tab) return;
    ask(words.rename_tab, false, (name) => {
      tab.name = name;
      changed();
      fillTabs();
      const again = document.querySelector('.board-tab-tools button[aria-label="' + words.rename_tab + '"]');
      if (again) again.focus();
    }, tab.name, words.rename);
  }

  function moveTab(id, step) {
    const order = Array.from(tabs.entries());
    const at = order.findIndex(([key]) => key === id);
    const to = at + step;
    // The first tab is Home: nothing moves before it, and it doesn't move.
    if (at < 1 || to < 1 || to >= order.length) return;
    const [moved] = order.splice(at, 1);
    order.splice(to, 0, moved);
    tabs.clear();
    for (const [key, tab] of order) tabs.set(key, tab);
    changed();
    fillTabs();
    const link = document.querySelector('.board-tabs a[data-tab-link="' + id + '"]');
    if (link) link.focus();
  }

  // What was on a removed tab goes to the tab before it, in its first free
  // cells (Homarr's).
  function removeTab(id) {
    const order = Array.from(tabs.keys());
    const at = order.indexOf(id);
    if (at < 1) return;
    const before = order[at - 1];
    const grid = gridOf(before);
    for (const c of children(id, base)) {
      const p = c.p;
      placeIn(c.thing, before, p.w, p.h);
      const el = elementOf(c.id, c.kind);
      if (el && grid) grid.append(el);
    }
    tabs.delete(id);
    const panel = board.querySelector('.board-tab-panel[data-tab="' + id + '"]');
    if (panel) panel.remove();
    addTabButton.disabled = tabs.size >= 5;
    changed();
    showTab(before);
    draw();
    say(words.tab_removed);
    const link = document.querySelector('.board-tabs a[data-tab-link="' + before + '"]');
    if (link) link.focus();
  }
  document.addEventListener("click", (event) => {
    const link = event.target.closest && event.target.closest(".board-tabs a");
    if (!link) return;
    event.preventDefault();
    const id = link.dataset.tabLink || new URL(link.href, location.href).searchParams.get("tab");
    if (id && tabs.has(id)) showTab(id);
  }, true);

  // Keys 1 to 5 open the first five tabs, as Homarr's (#116): not while
  // typing, with a modifier, or while a dialog is open.
  document.addEventListener("keydown", (event) => {
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || !/^[1-5]$/.test(event.key)) return;
    const at = event.target;
    if (at && at.closest && at.closest("input, textarea, select, [contenteditable], dialog")) return;
    if (document.querySelector("dialog[open]") || dragging || picked) return;
    const link = document.querySelectorAll(".board-tabs ul a")[Number(event.key) - 1];
    if (!link) return;
    event.preventDefault();
    link.click();
  });

  // "+": add an item, a tab or a container, and the layout being arranged.
  const addMenu = make("details", { class: "board-add-menu" });
  const addSummary = make("summary", { class: "icon-button", "aria-label": words.add_menu, title: words.add_menu });
  addSummary.append(icon("plus"));
  const addList = make("div", { class: "board-card-menu-list board-add-list" });
  addMenu.append(addSummary, addList);
  addMenu.addEventListener("toggle", () => { if (addMenu.open) placeMenu(addSummary, addList); });
  addMenu.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && addMenu.open) { event.stopPropagation(); addMenu.open = false; addSummary.focus(); }
  });
  // Closing the menu gives focus back to "+", unless a dialog is opening.
  const closeAdd = (refocus = true) => {
    const inside = addMenu.contains(document.activeElement);
    addMenu.open = false;
    if (refocus && inside) addSummary.focus();
  };
  const addButton = iconButton("plus", words.add, () => { closeAdd(false); picker.showModal(); search.value = ""; filter(); search.focus(); });
  const addTabButton = iconButton("layout-dashboard", words.add_tab, () => { closeAdd(false); ask(words.add_tab, false, (name) => {
    if (tabs.size >= 5) return;
    const id = newId();
    tabs.set(id, { id, name });
    const panel = make("div", { class: "board-tab-panel", "data-tab": id });
    panel.append(make("ul", { class: "board-grid", id: "g" + id }));
    board.append(panel);
    showTab(id);
    addTabButton.disabled = tabs.size >= 5;
    changed();
    draw();
  }); });
  addTabButton.disabled = tabs.size >= 5;
  const addContainerButton = iconButton("box", words.add_container, () => { closeAdd(false); ask(words.add_container, true, (name, collapsible) => {
    const id = newId();
    const container = { id, name, options: { showLabel: true, collapsible }, places: {}, isNew: true };
    if (!placeIn(container, currentTab, 4, 3)) { say(words.full); return; }
    containers.set(id, container);
    const li = newContainer(id, name);
    gridOf(currentTab).append(li);
    cardTools(li, id, "container");
    changed();
    draw();
    li.focus();
  }); });
  // Which layout is being arranged (Mobile, Base, …): only boards with more
  // than one show the choice.
  const layoutLabel = make("label", { class: "board-add-layout" }, words.arrange_for + " ");
  const layoutSelect = make("select", { class: "board-edit-select" });
  for (const l of layouts) layoutSelect.append(make("option", { value: key(l.id) }, l.name + " (" + l.columns + ")"));
  layoutSelect.value = key(layout.id);
  layoutSelect.addEventListener("change", () => {
    layout = layouts.find((l) => key(l.id) === layoutSelect.value) || layout;
    draw();
  });
  layoutLabel.append(layoutSelect);
  const discardButton = iconButton("x", words.discard, () => { closeAdd(); leave(board.dataset.leaveUrl); }, { class: "board-card-remove" });
  addList.append(addButton, addTabButton, addContainerButton);
  if (layouts.length > 1) addList.append(layoutLabel);
  addList.append(discardButton);
  if (controls) controls.prepend(addMenu);
  fillTabs();

  // The pencil saves and stops editing.
  if (pencil) {
    pencil.addEventListener("click", (event) => { event.preventDefault(); save(); });
  }

  // Leaving with changes not saved asks in the page's own dialog: save and
  // go, go without saving, or stay.
  function leave(href) {
    if (!dirty) { window.location.href = href; return; }
    const dialog = make("dialog", { class: "board-dialog", role: "alertdialog", "aria-label": words.unsaved });
    const form = make("form", { method: "dialog" });
    form.append(make("p", {}, words.unsaved));
    const row = make("p", { class: "board-dialog-actions" });
    row.append(
      make("button", { type: "submit", value: "save", class: "button" }, words.save),
      make("button", { type: "submit", value: "go", class: "button button-danger" }, words.leave),
      make("button", { type: "submit", value: "stay", class: "button button-secondary" }, words.keep),
    );
    form.append(row);
    dialog.append(form);
    document.body.append(dialog);
    dialog.addEventListener("close", () => {
      const answer = dialog.returnValue;
      dialog.remove();
      if (answer === "save") save(href);
      else if (answer === "go") { dirty = false; window.location.href = href; }
    });
    dialog.showModal();
    row.querySelector('[value="stay"]').focus();
  }
  // Any link out of the page while changes aren't saved goes through it.
  document.addEventListener("click", (event) => {
    if (!dirty || event.defaultPrevented || event.button || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const link = event.target.closest && event.target.closest("a[href]");
    if (!link || link.target === "_blank" || link.hasAttribute("data-board-save")) return;
    const url = new URL(link.href, location.href);
    if (url.origin !== location.origin || (url.pathname === location.pathname && url.search === location.search)) return;
    event.preventDefault();
    leave(link.href);
  });

  // The picker: what can be added from the board itself.
  const picker = make("dialog", { class: "board-dialog board-picker", "aria-label": words.choose });
  const pickerForm = make("form", { method: "dialog" });
  pickerForm.append(make("h2", {}, words.choose));
  // A search field and groups, each kind with its icon (as Homarr's catalog).
  const search = make("input", { type: "search", class: "board-picker-search", "aria-label": words.search, placeholder: words.search, autocomplete: "off" });
  const looks = {
    note: ["notebook-pen", "basics"], clock: ["clock", "basics"], bookmarks: ["bookmark", "basics"],
    countdown: ["hourglass", "basics"], timer: ["timer", "basics"], iframe: ["app-window", "basics"],
    weather: ["cloud-sun", "info"], airquality: ["wind", "info"], rss: ["rss", "info"], calendar: ["calendar", "info"],
    mediaserver: ["tv", "media"], latest: ["film", "media"], mediamissing: ["search", "media"], requests: ["inbox", "media"],
    downloads: ["download", "downloads"], indexers: ["list-ordered", "downloads"], dnshole: ["shield-check", "network"],
  };
  const groups = ["basics", "info", "media", "downloads", "network"];
  const choices = [];
  const lists = make("div", { class: "board-picker-groups" });
  for (const group of groups.concat(["other"])) {
    const section = make("section", { class: "board-picker-group" });
    const heading = make("h3", {}, words["group_" + group] || "");
    const list = make("ul", { class: "board-picker-list" });
    for (const definition of kinds.values()) {
      const [iconName, groupOf] = looks[definition.kind] || ["layout-grid", "other"];
      if (groupOf !== group) continue;
      const li = make("li");
      const choose = button("", () => { picker.close("added"); addItem(definition); }, { class: "board-picker-choice" });
      const words_ = make("span", { class: "board-picker-words" });
      words_.append(make("strong", {}, definition.name), make("span", {}, definition.description));
      choose.append(icon(iconName), words_);
      li.append(choose);
      list.append(li);
      choices.push({ li, section, text: (definition.name + " " + definition.description).toLowerCase() });
    }
    if (!list.children.length) continue;
    if (group !== "other") section.append(heading);
    section.append(list);
    lists.append(section);
  }
  const none = make("p", { class: "board-picker-none", hidden: "" }, words.no_match);
  function filter() {
    const wanted = search.value.trim().toLowerCase();
    let shown = 0;
    for (const c of choices) {
      c.li.hidden = wanted !== "" && !c.text.includes(wanted);
      if (!c.li.hidden) shown++;
    }
    for (const section of lists.children) section.hidden = !section.querySelector("li:not([hidden])");
    none.hidden = shown > 0;
  }
  search.addEventListener("input", filter);
  // Enter picks the only match.
  search.addEventListener("keydown", (event) => {
    if (event.key !== "Enter") return;
    event.preventDefault();
    const shown = choices.filter((c) => !c.li.hidden);
    if (shown.length === 1) shown[0].li.querySelector("button").click();
  });
  const close = make("button", { type: "submit", value: "cancel", class: "button button-secondary board-picker-close" }, words.close);
  pickerForm.append(search, lists, none, close);
  picker.append(pickerForm);
  // Closed without adding: focus goes back to the button that opened it.
  picker.addEventListener("close", () => {
    if (picker.returnValue !== "added") addSummary.focus();
    picker.returnValue = "";
  });
  document.body.append(picker);

  // ----- saving ---------------------------------------------------------------

  // Numbers for what exists, "n<k>" for what this page made.
  const ref = (id) => (/^\d+$/.test(String(id)) ? Number(id) : String(id));
  function placesOut(thing) {
    return Object.entries(thing.places).map(([l, p]) => ({
      layout: Number(l), parent: ref(p.parent), x: p.x, y: p.y, w: p.w, h: p.h,
    }));
  }

  async function save(next) {
    const body = {
      board: state.board,
      changes: state.changes,
      tabs: Array.from(tabs.values()).map((t) => ({ id: ref(t.id), name: t.name })),
      containers: Array.from(containers.values()).map((c) => ({
        id: ref(c.id), name: c.name, options: c.options, places: placesOut(c),
      })),
      items: Array.from(items.values()).map((i) => (i.isNew
        ? { id: i.id, kind: i.kind, title: i.title, options: i.options, copy_of: i.copyOf, places: placesOut(i) }
        : { id: ref(i.id), places: placesOut(i) })),
    };
    const form = new FormData();
    form.append("board", new Blob([JSON.stringify(body)], { type: "application/json" }), "board.json");
    if (saving) return;
    saving = true;
    if (pencil) pencil.setAttribute("aria-disabled", "true");
    say(words.saving);
    let answer;
    try {
      answer = await fetch(board.dataset.saveUrl, {
        method: "POST", credentials: "same-origin", redirect: "manual", body: form,
      });
    } catch (e) {
      answer = null;
    }
    saving = false;
    if (pencil) pencil.removeAttribute("aria-disabled");
    if (answer && answer.status === 204) {
      dirty = false;
      // Back to the board, with a toast that says it was saved.
      const back = board.dataset.leaveUrl + (board.dataset.leaveUrl.includes("?") ? "&" : "?") + "notice=board_saved";
      window.location.href = typeof next === "string" ? next : back;
      return;
    }
    let problems = [];
    try { problems = (await answer.json()).problems || []; } catch (e) { problems = []; }
    showProblems(problems);
  }

  function showProblems(problems) {
    for (const el of board.querySelectorAll(".board-invalid")) {
      el.classList.remove("board-invalid");
      el.removeAttribute("aria-invalid");
    }
    if (!problemsBox) return;
    problemsBox.textContent = "";
    problemsBox.append(make("p", {}, words.not_saved));
    const ul = make("ul");
    for (const problem of problems.length ? problems : [{ id: null, words: words.not_saved }]) {
      ul.append(make("li", {}, problem.words));
      if (problem.id != null) {
        const el = elementOf(problem.id, "item") || elementOf(problem.id, "container");
        if (el) {
          el.classList.add("board-invalid");
          el.setAttribute("aria-invalid", "true");
        }
      }
    }
    problemsBox.append(ul);
    problemsBox.scrollIntoView({ block: "nearest" });
  }

  window.addEventListener("beforeunload", (event) => {
    if (!dirty) return;
    event.preventDefault();
    event.returnValue = "";
  });
  document.addEventListener("keydown", (event) => {
    if ((event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey && !event.repeat
        && event.key.toLowerCase() === "e") {
      if (document.querySelector("dialog[open]")) return;
      const focus = document.activeElement;
      if (focus && (focus.isContentEditable || /^(input|textarea|select)$/i.test(focus.tagName))) return;
      event.preventDefault();
      save();
    }
  });

  // ----- start ----------------------------------------------------------------

  for (const [id] of items) {
    const el = elementOf(id, "item");
    if (el) cardTools(el, id, "item");
  }
  for (const [id] of containers) {
    const el = elementOf(id, "container");
    if (el) cardTools(el, id, "container");
  }
  // Items made before boards had places: give them one now.
  for (const item of items.values()) {
    if (Object.keys(item.places).length === 0) {
      const definition = kinds.get(item.kind);
      if (placeIn(item, currentTab, definition ? definition.w : 2, definition ? definition.h : 1)) changed();
    }
  }
  draw();
})();
