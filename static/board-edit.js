// Edit mode for boards (roadmap step 48; the new editor, 2026-12-11).
// Loaded only on an admin's board page opened with ?edit=1. Every change
// happens on a copy of the board in this page, and "Save board" sends the
// whole board at once to /admin/board/save, which checks all of it again
// and saves it or refuses it whole.
//
// - Every empty cell is a button: press one, or drag across several, and
//   choose what goes there. The choices show as they would look on the board.
// - A card's pencil opens its settings beside it; the card changes as they
//   are typed. Cancel puts it back as it was.
// - Drag a card to move it, drag one of its eight handles to resize it (a
//   mouse after 4 px, a finger after a 200 ms hold). With the keyboard:
//   Enter or Space picks the focused card up, arrows move it, Shift and
//   arrows resize it, Enter puts it down, Escape puts it back.
// - A card put down on exactly one other swaps places with it; otherwise
//   what it covers is pushed down. Nothing moves up into a gap.
// - Every change can be undone (Ctrl/Cmd+Z) and done again.
// - Leaving with changes that aren't saved asks first. Ctrl/Cmd+E saves.
//
// Places are shown by setting each card's grid-area from the script (the
// page's strict rules allow that; they don't allow style="" in the HTML).
// Names and words go in as text only. The one exception is a card's inside
// and its settings form: those are drawn by Bottleship, as on the page
// itself, and parsed without running anything in them.
"use strict";

(function () {
  // Clocks tick here too, in the viewer's own zone unless the clock chose one,
  // as on the board itself (#288, #326): edit mode doesn't load dashboard.js.
  function tickClocks() {
    const now = new Date();
    for (const clock of document.querySelectorAll("[data-clock-zone]")) {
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
  tickClocks();
  setInterval(tickClocks, 1000);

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
  // A kind's usual size is given for a Base of ten columns. A finer layout
  // keeps the card's look by taking more cells; Mobile keeps its own.
  function inCells(n, l) {
    return l.columns > 10 ? Math.max(1, Math.round(n * l.columns / 10)) : n;
  }
  // `usual`: w and h are a kind's usual size, to be scaled for each layout.
  function placeIn(thing, parent, w, h, usual = false) {
    const found = {};
    for (const l of layouts) {
      const { cols, rows } = area(parent, l);
      const taken = children(parent, l).filter((c) => c.thing !== thing).map((c) => c.p);
      const place = firstFree(taken, cols, Math.min(usual ? inCells(w, l) : w, cols), usual ? inCells(h, l) : h, rows);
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

  // ----- card decks (#583): the data -----------------------------------------
  // A deck is a container whose own containers are its cards. A card fills
  // its deck, less the row the card names take (as src/boards/save.rs).
  const isDeck = (id) => Boolean(containers.get(id)?.options.deck);
  const isCard = (id) => containers.has(id) && isDeck(parentOf(containers.get(id)));
  const cardsOf = (deck) => Array.from(containers.keys()).filter((id) => parentOf(containers.get(id)) === deck);
  function syncDecks() {
    for (const [id, deck] of containers) {
      if (!deck.options.deck) continue;
      for (const cardId of cardsOf(id)) {
        const card = containers.get(cardId);
        for (const l of layouts) {
          const p = placeOf(deck, l);
          if (p) card.places[key(l.id)] = { parent: id, x: 0, y: 0, w: p.w, h: Math.max(1, p.h - 1) };
        }
      }
    }
  }

  // ----- showing it ----------------------------------------------------------

  // Every card this page has had, also the ones taken off the board: Undo
  // puts those back.
  const els = new Map();
  const elementOf = (id, kind) => {
    const name = (kind === "item" ? "i" : "c") + id;
    return els.get(name) || document.getElementById(name);
  };
  const panels = new Map();
  for (const tabPanel of board.querySelectorAll(".board-tab-panel")) panels.set(tabPanel.dataset.tab, tabPanel);
  const gridOf = (section) => document.getElementById("g" + section);

  function draw() {
    syncDecks();
    drawDecks();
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
    drawCells();
  }

  function words_placed(p) {
    return words.placed.replace("{x}", p.x + 1).replace("{y}", p.y + 1).replace("{w}", p.w).replace("{h}", p.h);
  }

  // ----- undo and redo -------------------------------------------------------

  const past = [], future = [];
  const written = () => JSON.stringify([Array.from(tabs), Array.from(containers), Array.from(items)]);
  let now = written();
  // Places given to items that had none: worth saving, not worth undoing.
  let mustSave = false;

  // Call after every change the person made: what was there before it can be
  // brought back.
  function changed() {
    syncDecks();
    const next = written();
    if (next !== now) {
      past.push(now);
      if (past.length > 200) past.shift();
      future.length = 0;
      now = next;
    }
    showChanged();
  }
  function showChanged() {
    dirty = mustSave || past.length > 0;
    if (problemsBox) problemsBox.textContent = "";
    if (undoButton) undoButton.disabled = past.length === 0;
    if (redoButton) redoButton.disabled = future.length === 0;
  }
  function travel(from, to, text) {
    closePanel(false);
    if (!from.length || dragging || picked) return;
    to.push(now);
    now = from.pop();
    bringBack();
    showChanged();
    say(text);
  }
  // The board as `now` has it: everything since is dropped.
  function bringBack() {
    const before = new Map();
    for (const section of sections()) for (const [el, box] of rectsOf(section)) before.set(el, box);
    const [oldTabs, oldContainers, oldItems] = JSON.parse(now);
    for (const [into, list] of [[tabs, oldTabs], [containers, oldContainers], [items, oldItems]]) {
      into.clear();
      for (const [id, thing] of list) into.set(id, thing);
    }
    if (!tabs.has(currentTab)) currentTab = tabs.keys().next().value;
    for (const [id, tabPanel] of panels) {
      if (!tabs.has(id)) tabPanel.remove();
      else if (!tabPanel.isConnected) board.append(tabPanel);
    }
    for (const [name, el] of els) {
      if (!(name[0] === "i" ? items : containers).has(name.slice(1))) el.remove();
    }
    const put = (id, thing, kind) => {
      const el = elementOf(id, kind);
      const grid = gridOf(parentOf(thing));
      // A card's element is put in its deck by drawDecks.
      if (el && grid && el.parentElement !== grid) grid.append(el);
    };
    // Containers can be inside one another, so the outer ones go in first.
    drawDecks();
    for (let pass = 0; pass < 5; pass++) for (const [id, c] of containers) put(id, c, "container");
    drawDecks();
    for (const [id, i] of items) {
      put(id, i, "item");
      const el = elementOf(id, "item");
      if (el) wear(el, i.face);
    }
    showTab(currentTab);
    drawDecks();
    for (const section of sections()) glide(section, before, null);
  }
  const sections = () => Array.from(tabs.keys()).concat(Array.from(containers.keys()));

  // ----- what a card shows -----------------------------------------------------

  // A card set up here shows what Bottleship drew for its settings. Each
  // drawing has a number, kept with the item, so Undo can go back to it.
  const faces = new Map();
  const shownFace = new WeakMap();
  const firstFace = new WeakMap();
  const TOOLS = ".board-card-tools, .board-resize";
  const inside = (el) => Array.from(el.childNodes).filter((n) => !(n instanceof Element && n.matches(TOOLS)));
  const parsed = (html) => Array.from(new DOMParser().parseFromString(html, "text/html").body.childNodes)
    .map((node) => document.importNode(node, true));
  function newFace(card) {
    faces.set(faces.size + 1, { html: card.face, look: card.look });
    return faces.size;
  }
  function wear(el, face) {
    if ((shownFace.get(el) || 0) === (face || 0)) return;
    if (!firstFace.has(el)) firstFace.set(el, { nodes: inside(el), look: el.className });
    for (const node of inside(el)) node.remove();
    const to = face ? faces.get(face) : firstFace.get(el);
    el.prepend.apply(el, face ? parsed(to.html) : to.nodes);
    el.className = to.look;
    shownFace.set(el, face || 0);
    tickClocks();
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
    els.set((kind === "item" ? "i" : "c") + id, el);
    if (el.querySelector(":scope > .board-card-tools")) return;
    el.setAttribute("tabindex", "0");
    el.setAttribute("aria-describedby", cardHint().id);
    if (kind === "container") el.setAttribute("aria-roledescription", words.container);
    // One corner menu holds the card's tools, so a small card never spills.
    const menu = make("details", { class: "board-card-tools board-card-menu" });
    const summary = make("summary", { "aria-label": words.menu, title: words.menu });
    summary.append(icon("ellipsis"));
    // A popover: over everything, so a small card can't cut it off.
    const tools = make("div", { class: "board-card-menu-list", popover: "manual" });
    menu.append(summary, tools);
    // Only one menu open at a time; Escape closes it.
    menu.addEventListener("toggle", () => {
      if (!menu.open) {
        if (tools.matches(":popover-open")) tools.hidePopover();
        return;
      }
      tools.showPopover();
      for (const other of board.querySelectorAll(".board-card-menu[open]")) if (other !== menu) other.open = false;
      placeMenu(summary, tools);
    });
    menu.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && menu.open) { event.stopPropagation(); menu.open = false; summary.focus(); }
    });
    const thing = kind === "item" ? items.get(id) : containers.get(id);
    if (kind === "item") {
      tools.append(iconButton("pencil", words.change, () => { menu.open = false; openSettings(id); }));
    }
    if (kind === "container") {
      tools.append(iconButton("settings", words.deck_settings, () => { menu.open = false; containerSettings(id); }));
    }
    if (kind === "item" && kinds.has(thing.kind)) {
      tools.append(iconButton("layout-grid", words.duplicate, () => { menu.open = false; duplicate(id); }));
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
    // The two most used, with no menu between (a mouse's: on touch screens
    // the menu has both).
    const quick = make("div", { class: "board-card-tools board-card-quick" });
    const quickButton = (name, text, onClick, extra) => {
      const b = button("", onClick, Object.assign({ "aria-label": text, title: text, tabindex: "-1" }, extra || {}));
      b.append(icon(name));
      quick.append(b);
    };
    if (kind === "item") quickButton("pencil", words.change, () => openSettings(id));
    quickButton("x", words.remove, () => remove(id, kind), { class: "board-card-remove" });
    el.append(quick);
    el.addEventListener("contextmenu", (event) => {
      if (event.target.closest(".board-cell") || dragging || pending || matchMedia("(pointer: coarse)").matches) return;
      event.preventDefault();
      event.stopPropagation();
      menu.open = true;
    });
    el.addEventListener("dblclick", (event) => {
      if (kind !== "item" || event.target.closest(TOOLS)) return;
      event.stopPropagation();
      openSettings(id);
    });
    // Eight handles, as Homarr's: each moves its own edges (#116).
    for (const edge of Object.keys(EDGES)) {
      el.append(make("span", { class: "board-resize board-resize-" + edge, "data-resize": edge, "aria-hidden": "true" }));
    }
    fillMoveTo(move, id, kind);

    el.addEventListener("pointerdown", (event) => pointerDown(event, id, kind));
    // A finger has no pencil to hover for: a tap on the card opens its
    // settings (holding it drags it).
    el.addEventListener("click", (event) => {
      if (kind !== "item" || lastTouch !== "touch" || dragged || event.target.closest(TOOLS)) return;
      event.stopPropagation();
      event.preventDefault();
      openSettings(id);
    });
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
      if (inside(cId) || c.options.deck) continue;
      const deck = isCard(cId) && containers.get(parentOf(c));
      const name = deck ? deck.name + " / " + cardName(cId) : c.name || cId;
      select.append(make("option", { value: cId }, words.container + ": " + name));
    }
  }

  let dragging = null;
  let lastTouch = "";
  let dragged = false;
  document.addEventListener("pointerdown", (event) => { lastTouch = event.pointerType; dragged = false; }, true);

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
  board.addEventListener("touchmove", (event) => {
    if (dragging || (marking && marking.on)) event.preventDefault();
  }, { passive: false });

  function begin(waiting, now) {
    const { id, kind, handle, down } = waiting;
    stopWaiting();
    dragged = true;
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
    if (event.key === "Delete" && !picked) {
      event.preventDefault();
      remove(id, kind);
      return;
    }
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
    // A deck's names and buttons work while editing.
    if (event.target.closest(".board-card-tools, .board-cell, .deck-head")) return;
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

  // A new item of this kind in this spot (a section and, when the person
  // chose one, a place in the layout being arranged). Null when it's full.
  // `tall`: the rows this card needs, when more than its kind's (roomFor).
  function addItem(definition, section, rect, tall) {
    const id = newId();
    const item = { id, kind: definition.kind, title: "", options: {}, places: {}, isNew: true };
    if (!placeIn(item, section, rect ? rect.w : definition.w, rect ? rect.h : definition.h, !rect)) {
      say(words.full);
      return null;
    }
    if (rect) Object.assign(placeOf(item), { x: rect.x, y: rect.y, w: rect.w, h: rect.h });
    // The other layouts would copy this one's height in cells, and a phone's
    // cells are about twice as big: give each its own.
    if (tall && tall.rows > definition.h) {
      for (const l of layouts) {
        if (l.id === layout.id) continue;
        const place = placeOf(item, l);
        const { cols, rows } = area(section, l);
        const taken = children(section, l).filter((c) => c.thing !== item).map((c) => c.p);
        const h = rows == null ? rowsIn(tall, l) : Math.min(rowsIn(tall, l), rows);
        const found = firstFree(taken, cols, place.w, h, rows);
        if (found) Object.assign(place, found);
      }
    }
    items.set(id, item);
    if (!settle(section, item, null)) {
      items.delete(id);
      say(words.full);
      return null;
    }
    const card = newCard(id, definition.name);
    gridOf(section).append(card);
    cardTools(card, id, "item");
    return id;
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
      // What an app or link card opens.
      app: source.isNew ? source.app : undefined,
      address: source.address || undefined,
      face: source.face,
    };
    const parent = parentOf(source);
    if (!placeIn(copy, parent, p ? p.w : definition.w, p ? p.h : definition.h, !p)) {
      say(words.full);
      return;
    }
    items.set(copy.id, copy);
    const card = newCard(copy.id, source.title || definition.name);
    const original = elementOf(id, "item");
    if (original) {
      card.replaceChildren(...inside(original).map((node) => node.cloneNode(true)));
      card.className = original.className;
      shownFace.set(card, source.face || 0);
    }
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
    if (isCard(target)) shownCards.set(parentOf(containers.get(target)), target);
    changed();
    draw();
    if (el) el.focus();
  }

  function remove(id, kind) {
    const el = elementOf(id, kind);
    if (kind === "item") {
      items.delete(id);
    } else {
      // What was inside goes to where the container was.
      if (isDeck(id)) emptyDeck(id);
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
    say(words.removed);
  }

  // ----- card decks (#583): their names, tools and settings -------------------
  const shownCards = new Map();
  const cardName = (id) => containers.get(id).name
    || words.deck_card.replace("{number}", cardsOf(parentOf(containers.get(id))).indexOf(id) + 1);

  function showCard(deck, id, focus) {
    shownCards.set(deck, id);
    drawDecks();
    if (focus) document.getElementById("t" + id)?.focus();
  }

  function cardElement(id) {
    let card = elementOf(id, "container");
    if (!card) {
      card = make("div", { class: "deck-card", id: "c" + id, role: "tabpanel", "aria-labelledby": "t" + id });
      card.append(make("ul", { class: "board-grid", id: "g" + id }));
    }
    els.set("c" + id, card);
    return card;
  }

  // Draws each deck's card names and puts its cards inside it. Called with
  // every draw, so it only touches what has changed.
  function drawDecks() {
    for (const [id, c] of containers) {
      const li = elementOf(id, "container");
      const section = li?.querySelector(":scope > section, :scope > details");
      if (!section) continue;
      const frame = section.querySelector(":scope > .board-frame");
      if (!c.options.deck) {
        if (!section.classList.contains("deck")) continue;
        section.classList.remove("deck");
        frame.classList.remove("deck-cards");
        section.querySelector(":scope > .deck-head").remove();
        frame.replaceChildren(make("ul", { class: "board-grid", id: "g" + id }));
        section.prepend(make("h2", { class: "board-container-title" }, c.name));
        section.dataset.drawn = "";
        continue;
      }
      const cards = cardsOf(id);
      let shown = shownCards.get(id);
      if (!cards.includes(shown)) shown = cards[0];
      shownCards.set(id, shown);
      for (const cardId of cards) cardElement(cardId).classList.toggle("is-shown", cardId === shown);
      const drawn = JSON.stringify([c.name, c.options.showLabel, shown, cards.map(cardName)]);
      section.classList.add("deck");
      frame.classList.add("deck-cards");
      for (const cardId of cards) {
        const card = elementOf(cardId, "container");
        if (card.parentElement !== frame) frame.append(card);
      }
      // Its own grid and the server's card headings have no place here.
      frame.querySelector(":scope > ul.board-grid")?.remove();
      for (const heading of frame.querySelectorAll(":scope > .deck-card > .deck-card-name")) heading.remove();
      if (section.dataset.drawn === drawn) continue;
      section.dataset.drawn = drawn;
      section.querySelector(":scope > .deck-head")?.remove();
      section.querySelector(":scope > h2.board-container-title")?.remove();
      section.prepend(deckHead(id, cards, shown));
    }
  }

  function deckHead(deck, cards, shown) {
    const c = containers.get(deck);
    const head = make("div", { class: "deck-head" });
    if (c.options.showLabel && c.name) head.append(make("h2", { class: "board-container-title" }, c.name));
    const nav = make("nav", { class: "board-pills deck-pills" });
    const list = make("ul", { role: "tablist", "aria-label": words.deck_cards.replace("{name}", c.name) });
    for (const id of cards) {
      const on = id === shown;
      const name = make("a", { role: "tab", href: "#c" + id, id: "t" + id, "aria-controls": "c" + id, "aria-selected": String(on), tabindex: on ? "0" : "-1" }, cardName(id));
      name.addEventListener("click", (event) => { event.preventDefault(); showCard(deck, id); });
      const item = make("li", { role: "presentation" });
      item.append(name);
      list.append(item);
    }
    nav.append(list);
    const step = (by, focus) => showCard(deck, cards[(cards.indexOf(shown) + by + cards.length) % cards.length], focus);
    nav.addEventListener("keydown", (event) => {
      const back = rtl() ? -1 : 1;
      const by = { ArrowRight: back, ArrowLeft: -back }[event.key];
      if (!by) return;
      event.preventDefault();
      event.stopPropagation();
      step(by, true);
    });
    const tools = make("div", { class: "deck-tools" });
    for (const [name, text, by] of [["arrow-left", words.deck_previous, -1], ["arrow-right", words.deck_next, 1]]) {
      const arrow = button("", () => step(by), { class: "icon-button", "aria-label": text, title: text });
      arrow.append(icon(name));
      tools.append(arrow);
    }
    tools.append(iconButton("plus", words.deck_add, () => addCard(deck), { class: "button button-secondary deck-add" }));
    const menu = make("details", { class: "deck-menu" });
    const summary = make("summary", { class: "icon-button", "aria-label": words.deck_menu, title: words.deck_menu });
    summary.append(icon("ellipsis"));
    const choices = make("div", { class: "board-card-menu-list" });
    const at = cards.indexOf(shown);
    choices.append(
      iconButton("plus", words.deck_add, () => addCard(deck), { class: "deck-menu-add" }),
      iconButton("pencil", words.deck_rename, () => renameCard(shown)),
      iconButton("arrow-left", words.deck_earlier, () => moveCard(deck, shown, -1), at > 0 ? {} : { disabled: "" }),
      iconButton("arrow-right", words.deck_later, () => moveCard(deck, shown, 1), at < cards.length - 1 ? {} : { disabled: "" }),
      iconButton("x", words.deck_remove, () => removeCard(deck, shown), cards.length > 1 ? {} : { disabled: "" }),
    );
    menu.append(summary, choices);
    menu.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && menu.open) { event.stopPropagation(); menu.open = false; summary.focus(); }
    });
    tools.append(menu);
    head.append(nav, tools);
    return head;
  }

  function newCardIn(deck) {
    const id = newId();
    containers.set(id, { id, name: "", options: { showLabel: true, collapsible: false }, places: { [key(base.id)]: { parent: deck, x: 0, y: 0, w: 1, h: 1 } }, isNew: true });
    return id;
  }
  function addCard(deck) {
    if (cardsOf(deck).length >= 32) { say(words.full); return; }
    const id = newCardIn(deck);
    shownCards.set(deck, id);
    changed();
    draw();
    document.getElementById("t" + id)?.focus();
  }
  function renameCard(id) {
    const deck = parentOf(containers.get(id));
    ask(words.deck_rename, false, (name) => {
      containers.get(id).name = name;
      changed();
      draw();
      document.getElementById("t" + id)?.focus();
    }, cardName(id), words.finished);
    shownCards.set(deck, id);
  }
  function moveCard(deck, id, by) {
    const cards = cardsOf(deck);
    const other = cards[cards.indexOf(id) + by];
    if (!other) return;
    // The order of the containers is the order of the cards.
    const all = Array.from(containers);
    const a = all.findIndex(([at]) => at === id), b = all.findIndex(([at]) => at === other);
    [all[a], all[b]] = [all[b], all[a]];
    containers.clear();
    for (const [at, thing] of all) containers.set(at, thing);
    const frame = elementOf(deck, "container").querySelector(".deck-cards");
    for (const card of cardsOf(deck)) frame.append(elementOf(card, "container"));
    changed();
    draw();
    document.getElementById("t" + id)?.focus();
  }
  // Puts everything on `from` onto `into`, each in the first free place.
  // False, with nothing moved, when it doesn't all fit.
  function moveContents(from, into) {
    const moving = children(from, base);
    const before = moving.map((child) => JSON.stringify(child.thing.places));
    for (const child of moving) {
      if (!placeIn(child.thing, into, child.p.w, child.p.h)) {
        moving.forEach((one, i) => { one.thing.places = JSON.parse(before[i]); });
        return false;
      }
    }
    for (const child of moving) {
      const el = elementOf(child.id, child.kind);
      if (el) gridOf(into)?.append(el);
    }
    return true;
  }
  function removeCard(deck, id) {
    const cards = cardsOf(deck);
    const at = cards.indexOf(id);
    const next = cards[at - 1] || cards[at + 1];
    if (!next || !moveContents(id, next)) { say(words.full); return; }
    elementOf(id, "container")?.remove();
    containers.delete(id);
    shownCards.set(deck, next);
    changed();
    draw();
    say(words.removed);
  }

  // How far down a section's cards reach in one layout.
  const reach = (section, l) => children(section, l).reduce((most, c) => Math.max(most, c.p.y + c.p.h), 0);

  // Makes a container a deck: what was in it becomes the first card, and it
  // grows by the row the names take. False when it can't grow that far.
  function makeDeck(id) {
    const deck = containers.get(id);
    if (layouts.some((l) => placeOf(deck, l) && reach(id, l) > 23)) return false;
    const inside = children(id, base);
    const need = new Map(layouts.map((l) => [l, reach(id, l) + 1]));
    const card = newCardIn(id);
    for (const child of inside) setParent(child.thing, card);
    deck.options.deck = true;
    deck.options.collapsible = false;
    for (const l of layouts) {
      const p = placeOf(deck, l);
      if (!p) continue;
      p.h = Math.min(24, Math.max(p.h, need.get(l)));
      const parent = parentOf(deck);
      // Whatever it now covers goes below it.
      settle(parent, deck, null, l);
    }
    syncDecks();
    // Out of the container's own grid before it is taken away.
    const grid = cardElement(card).querySelector(":scope > ul.board-grid");
    elementOf(id, "container").querySelector(":scope > section > .board-frame").append(cardElement(card));
    for (const child of inside) {
      const el = elementOf(child.id, child.kind);
      if (el) grid.append(el);
    }
    drawDecks();
    return true;
  }
  // Takes a deck's cards apart, one under the other, in the deck itself.
  // False when they would be taller than a container can be.
  function emptyDeck(id) {
    const deck = containers.get(id);
    const cards = cardsOf(id);
    const moving = new Map();
    for (const l of layouts) {
      let down = 0;
      for (const card of cards) {
        for (const child of children(card, l)) {
          moving.set(child.thing, child);
          child.p.y += down;
        }
        down = reach(card, l);
      }
    }
    for (const thing of moving.keys()) setParent(thing, id);
    for (const l of layouts) {
      const p = placeOf(deck, l);
      if (p) p.h = Math.min(24, Math.max(p.h, reach(id, l)));
    }
    deck.options.deck = false;
    for (const card of cards) {
      elementOf(card, "container")?.remove();
      containers.delete(card);
    }
    drawDecks();
    for (const child of moving.values()) {
      const el = elementOf(child.id, child.kind);
      if (el) gridOf(id).append(el);
    }
    return true;
  }
  const tallestAsOne = (id) => Math.max(0, ...layouts.map((l) => cardsOf(id).reduce((sum, card) => sum + reach(card, l), 0)));

  function containerSettings(id) {
    const c = containers.get(id);
    const dialog = make("dialog", { class: "board-dialog", "aria-label": words.deck_settings });
    const form = make("form", { method: "dialog" });
    form.append(make("h2", {}, words.deck_settings));
    const field = (text, attributes, first) => {
      const label = make("label", {}, first ? " " + text : text + " ");
      const input = make("input", attributes);
      if (first) label.prepend(input);
      else label.append(input);
      form.append(label);
      return input;
    };
    const name = field(words.name, { type: "text", maxlength: "64", required: "" });
    name.value = c.name;
    const deck = field(words.deck, { type: "checkbox" }, true);
    deck.checked = Boolean(c.options.deck);
    // A card is not itself a deck.
    deck.disabled = isCard(id);
    const rotate = field(words.deck_rotate, { type: "checkbox" }, true);
    rotate.checked = Boolean(c.options.rotate);
    const seconds = field(words.deck_seconds, { type: "number", min: "3", max: "3600" });
    seconds.value = c.options.seconds || 10;
    form.append(make("p", { class: "tile-host" }, words.deck_note));
    const enable = () => { rotate.disabled = !deck.checked; seconds.disabled = !deck.checked || !rotate.checked; };
    deck.addEventListener("change", enable);
    rotate.addEventListener("change", enable);
    enable();
    form.append(make("button", { type: "submit", value: "ok" }, words.finished),
      make("button", { type: "submit", value: "cancel", formnovalidate: "" }, words.close));
    dialog.append(form);
    document.body.append(dialog);
    dialog.addEventListener("close", () => {
      dialog.remove();
      if (dialog.returnValue !== "ok" || !name.value.trim()) return;
      c.name = name.value.trim();
      if (deck.checked && !c.options.deck && !makeDeck(id)) say(words.full);
      else if (!deck.checked && c.options.deck) {
        if (tallestAsOne(id) > 24) say(words.full);
        else emptyDeck(id);
      }
      if (c.options.deck) {
        c.options.rotate = rotate.checked;
        c.options.seconds = Math.max(3, Math.min(3600, Math.round(Number(seconds.value)) || 10));
      }
      const li = elementOf(id, "container");
      li.querySelector(":scope > section > h2.board-container-title")?.replaceChildren(c.name);
      changed();
      draw();
      li.focus();
    });
    dialog.showModal();
    name.focus();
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
    draw();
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
    list.style.margin = "0";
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
  const MENUS = ".board-card-menu[open], .board-add-menu[open], .board-edit-help-menu[open], .deck-menu[open]";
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
    // One tab needs neither its name nor its tools over the board.
    nav.hidden = tabs.size < 2;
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
    const tabPanel = panels.get(id);
    if (tabPanel) tabPanel.remove();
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

  // Undo, redo and Add widget, then a menu with the rest: a tab, a
  // container, the layout being arranged and how it all works.
  const undoButton = tabTool("undo-2", words.undo, () => travel(past, future, words.undone), { disabled: "" });
  const redoButton = tabTool("redo-2", words.redo, () => travel(future, past, words.redone), { disabled: "" });
  const addButton = iconButton("plus", words.add_widget, () => openPicker(null), { class: "button button-secondary", "data-add-widget": "" });
  const addMenu = make("details", { class: "board-add-menu" });
  const addSummary = make("summary", { class: "icon-button", "aria-label": words.more, title: words.more });
  addSummary.append(icon("ellipsis"));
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
  const addTabButton = iconButton("layout-dashboard", words.add_tab, () => { closeAdd(false); ask(words.add_tab, false, (name) => {
    if (tabs.size >= 5) return;
    const id = newId();
    tabs.set(id, { id, name });
    const tabPanel = make("div", { class: "board-tab-panel", "data-tab": id });
    tabPanel.append(make("ul", { class: "board-grid", id: "g" + id }));
    board.append(tabPanel);
    panels.set(id, tabPanel);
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
  const discardButton = button(words.discard, () => { closePanel(false); leave(board.dataset.leaveUrl); }, { class: "button button-secondary" });
  // Homarr's "New integration": the connections page, asking first about
  // unsaved changes.
  const connectButton = iconButton("plug", words.new_connection, () => { closeAdd(false); leave(board.dataset.connectionsUrl); });
  addList.append(addTabButton, addContainerButton);
  if (board.dataset.connectionsUrl) addList.append(connectButton);
  if (layouts.length > 1) addList.append(layoutLabel);
  addList.append(make("p", { class: "board-edit-how" }, words.how_to));
  if (controls) controls.prepend(undoButton, redoButton, addButton, addMenu, discardButton);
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

  // ----- empty cells -----------------------------------------------------------

  // Every empty cell is a button. They are drawn under the cards, so one
  // that is covered is only hidden, and comes back when the card moves on.
  const cells = new Map();
  let rowsShown = new Map();
  function drawCells() {
    for (const section of sections()) {
      const grid = gridOf(section);
      if (!grid) continue;
      const { cols, rows } = area(section);
      const taken = new Set();
      let lowest = 0;
      for (const c of children(section)) {
        lowest = Math.max(lowest, c.p.y + c.p.h);
        for (let y = c.p.y; y < c.p.y + c.p.h; y++) for (let x = c.p.x; x < c.p.x + c.p.w; x++) taken.add(x + "," + y);
      }
      let count = rows;
      if (rows == null) {
        // Down to the foot of the window, and always two rows to put things in.
        const box = grid.getBoundingClientRect();
        const pitch = box.width ? cellSize(section) : 0;
        const fill = pitch ? Math.floor((window.innerHeight - box.top - window.scrollY - 24) / pitch) : 0;
        count = Math.min(Math.max(lowest + 2, fill, 4), lowest + 24);
        // The page doesn't shrink under a card that is being dragged.
        if (dragging) count = Math.max(count, rowsShown.get(section) || 0);
        rowsShown.set(section, count);
      }
      let mine = cells.get(section);
      if (!mine) cells.set(section, mine = new Map());
      for (const [at, li] of mine) {
        const [x, y] = at.split(",").map(Number);
        if (x >= cols || y >= count) { li.remove(); mine.delete(at); }
      }
      let first = true;
      for (let y = 0; y < count; y++) {
        for (let x = 0; x < cols; x++) {
          const at = x + "," + y;
          let li = mine.get(at);
          if (!li) {
            li = make("li", { class: "board-cell" });
            const b = make("button", { type: "button", "aria-label": words.cell.replace("{x}", x + 1).replace("{y}", y + 1) });
            b.append(icon("plus"));
            li.append(b);
            li.cell = { section, x, y };
            li.style.gridArea = (y + 1) + " / " + (x + 1);
            mine.set(at, li);
          }
          if (li.parentElement !== grid) grid.prepend(li);
          li.hidden = taken.has(at);
          // One stop for the Tab key; the arrows go on from there.
          li.firstChild.tabIndex = !li.hidden && first ? 0 : -1;
          if (!li.hidden) first = false;
        }
      }
    }
  }

  // Pressing a cell, or dragging across several, marks a spot.
  let marking = null;
  let marked = false;
  let spotEl = null;
  function showSpot(section, rect) {
    if (!spotEl) spotEl = make("li", { class: "board-spot", "aria-hidden": "true" });
    spotEl.textContent = rect.w * rect.h > 1 ? rect.w + " × " + rect.h : "";
    spotEl.style.gridArea = (rect.y + 1) + " / " + (rect.x + 1) + " / span " + rect.h + " / span " + rect.w;
    const grid = gridOf(section);
    if (grid && spotEl.parentElement !== grid) grid.append(spotEl);
  }
  function hideSpot() {
    if (spotEl) spotEl.remove();
  }
  board.addEventListener("pointerdown", (event) => {
    const li = event.target.closest(".board-cell");
    if (!li || event.button !== 0 || dragging || pending || marking) return;
    const { section, x, y } = li.cell;
    marking = { section, x, y, rect: { x, y, w: 1, h: 1 }, id: event.pointerId, at: [event.clientX, event.clientY], on: event.pointerType !== "touch" };
    marked = false;
    if (!marking.on) {
      marking.timer = setTimeout(() => {
        if (!marking) return;
        marking.on = true;
        showSpot(section, marking.rect);
      }, 200);
    } else {
      showSpot(section, marking.rect);
    }
    window.addEventListener("pointermove", mark);
    window.addEventListener("pointerup", marksEnd);
    window.addEventListener("pointercancel", marksEnd);
  });
  function mark(event) {
    if (!marking || event.pointerId !== marking.id) return;
    if (!marking.on) {
      // Moving before the hold is up is a scroll.
      if (Math.hypot(event.clientX - marking.at[0], event.clientY - marking.at[1]) > 8) stopMarking();
      return;
    }
    const { section, x, y } = marking;
    const grid = gridOf(section);
    const pitch = cellSize(section);
    if (!grid || !pitch) return;
    const box = grid.getBoundingClientRect();
    const { cols, rows } = area(section);
    const across = rtl() ? box.right - event.clientX : event.clientX - box.left;
    const toX = Math.max(0, Math.min(cols - 1, Math.floor(across / pitch)));
    const toY = Math.max(0, Math.min((rows == null ? y + 24 : rows) - 1, Math.floor((event.clientY - box.top) / pitch)));
    const rect = {
      x: Math.min(x, toX), y: Math.min(y, toY),
      w: Math.min(24, Math.abs(toX - x) + 1), h: Math.min(24, Math.abs(toY - y) + 1),
    };
    // Never over a card: the spot stays as it last fitted.
    if (children(section).some((c) => overlaps(c.p, rect))) return;
    marking.rect = rect;
    showSpot(section, rect);
  }
  function stopMarking() {
    if (marking) clearTimeout(marking.timer);
    marking = null;
    hideSpot();
    window.removeEventListener("pointermove", mark);
    window.removeEventListener("pointerup", marksEnd);
    window.removeEventListener("pointercancel", marksEnd);
  }
  function marksEnd(event) {
    if (!marking || event.pointerId !== marking.id) return;
    const { section, rect, on } = marking;
    stopMarking();
    // A tap that didn't hold is an ordinary press (the click below).
    if (event.type === "pointercancel" || !on) return;
    marked = true;
    setTimeout(() => { marked = false; }, 0);
    openPicker({ section, rect, sized: rect.w * rect.h > 1 });
  }
  board.addEventListener("click", (event) => {
    const li = event.target.closest(".board-cell");
    if (!li || marked) return;
    const { section, x, y } = li.cell;
    openPicker({ section, rect: { x, y, w: 1, h: 1 }, sized: false });
  });
  board.addEventListener("keydown", (event) => {
    const li = event.target.closest && event.target.closest(".board-cell");
    const back = rtl() ? -1 : 1;
    const step = { ArrowLeft: [-back, 0], ArrowRight: [back, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
    if (!li || !step) return;
    event.preventDefault();
    const mine = cells.get(li.cell.section);
    let { x, y } = li.cell;
    for (;;) {
      x += step[0];
      y += step[1];
      const next = mine.get(x + "," + y);
      if (!next) return;
      if (next.hidden) continue;
      li.firstChild.tabIndex = -1;
      next.firstChild.tabIndex = 0;
      next.firstChild.focus();
      return;
    }
  });

  // Where a new card of this size goes: the spot that was dragged out; or
  // around the cell that was pressed, as big as fits without moving anything;
  // or, with no spot, the first free place.
  function rectFor(definition, spot) {
    const { cols, rows } = area(spot.section);
    const w = Math.min(inCells(definition.w, layout), cols), h = rows == null ? inCells(definition.h, layout) : Math.min(inCells(definition.h, layout), rows);
    const taken = children(spot.section).map((c) => c.p);
    if (!spot.rect) return firstFree(taken, cols, w, h, rows);
    if (spot.sized) return spot.rect;
    const at = spot.rect;
    const sizes = [];
    for (let sw = 1; sw <= w; sw++) for (let sh = 1; sh <= h; sh++) sizes.push({ sw, sh });
    sizes.sort((a, b) => b.sw * b.sh - a.sw * a.sh);
    for (const { sw, sh } of sizes) {
      for (let y = at.y; y > at.y - sh && y >= 0; y--) {
        for (let x = at.x; x > at.x - sw && x >= 0; x--) {
          const rect = { x, y, w: sw, h: sh };
          if (x + sw > cols || (rows != null && y + sh > rows)) continue;
          if (!taken.some((t) => overlaps(t, rect))) return rect;
        }
      }
    }
    return at;
  }

  // A card that needs more rows than its kind usually has (an app with
  // graphs or a long list) comes with `tall`: the rows in the kind's own unit,
  // and a phone's rows, which are nearly twice as big.
  const rowsIn = (tall, l) => (l.columns <= 3 ? tall.phone : inCells(tall.rows, l));

  // Where a new card goes. A size the person drew stays. At a chosen cell a
  // tall card grows only while the cells below are free, so nothing already
  // on the board is moved.
  function roomFor(definition, spot, tall) {
    const rect = rectFor(definition, spot);
    if (!rect || spot.sized || !tall || !(tall.rows > definition.h)) return rect;
    const { cols, rows } = area(spot.section);
    const taken = children(spot.section).map((c) => c.p);
    const want = rows == null ? rowsIn(tall, layout) : Math.min(rowsIn(tall, layout), rows);
    if (!spot.rect) return firstFree(taken, cols, rect.w, want, rows) || rect;
    const grown = Object.assign({}, rect);
    while (grown.h < want && (rows == null || grown.y + grown.h < rows)) {
      const next = Object.assign({}, grown, { h: grown.h + 1 });
      if (taken.some((t) => overlaps(t, next))) break;
      grown.h = next.h;
    }
    return grown;
  }

  // ----- the panel: choosing what to add, and a card's settings ----------------

  // Asks Bottleship for a card and its settings form.
  async function askCard(fields) {
    let answer;
    try {
      answer = await fetch(board.dataset.cardUrl, {
        method: "POST", credentials: "same-origin", redirect: "manual",
        body: new URLSearchParams(Object.assign({ board: state.board }, fields)),
      });
      if (answer.status === 200 || answer.status === 422) return await answer.json();
    } catch (e) {
      // Said below.
    }
    return { problems: [words.not_loaded] };
  }
  const freshCards = new Map();
  // `service`: the connected app chosen in the picker; the card starts with
  // that one instead of the first few (#597).
  // `connection`: only that one of them, when it was just connected.
  function freshCard(kind, service, connection) {
    const key = [kind, service || "", connection || ""].join(" ");
    // The app card's form lists the apps, and one may just have been added.
    if (kind === "app") freshCards.delete(key);
    if (!freshCards.has(key)) {
      freshCards.set(key, askCard({ kind, service: service || "", connection: connection || "" }).then((card) => {
        if (card.problems) freshCards.delete(key);
        return card;
      }));
    }
    return freshCards.get(key);
  }

  const looks = {
    app: ["layout-grid", "basics", "violet"], link: ["external-link", "basics", "sky"],
    note: ["notebook-pen", "basics", "amber"], clock: ["clock", "basics", "indigo"], bookmarks: ["bookmark", "basics", "pink"],
    countdown: ["hourglass", "basics", "orange"], graph: ["activity", "basics", "violet"], timer: ["timer", "basics", "red"], iframe: ["app-window", "basics", "teal"],
    weather: ["cloud-sun", "info", "sky"], airquality: ["wind", "info", "green"], rss: ["rss", "info", "orange"], calendar: ["calendar", "info", "red"],
    visitormap: ["globe", "network", "teal"], video: ["clapperboard", "basics", "pink"],
    mediaserver: ["tv", "media", "violet"], latest: ["film", "media", "pink"], mediamissing: ["search", "media", "amber"], requests: ["inbox", "media", "indigo"],
    downloads: ["download", "downloads", "green"], indexers: ["list-ordered", "downloads", "blue"], cameras: ["video", "network", "sky"], dnshole: ["shield-check", "network", "lime"],
    appnews: ["layout-grid", "info", "indigo"],
  };
  const groups = ["basics", "info", "media", "downloads", "network", "other"];

  // The one open panel: { el, spot, id, isNew, opener }.
  let panel = null;
  const sheet = () => window.innerWidth < 720;

  function openPanel(title, anchor) {
    const el = make("section", { class: "board-panel", role: "dialog", "aria-label": title });
    const head = make("div", { class: "board-panel-head" });
    head.append(make("h2", {}, title));
    const shut = tabTool("x", words.close, () => closePanel(false));
    head.append(shut);
    el.append(head);
    document.body.append(el);
    panel = { el, anchor };
    return el;
  }
  // Beside what it is about, or a sheet at the foot of a narrow screen.
  function placePanel() {
    if (!panel) return;
    const { el, anchor } = panel;
    el.classList.toggle("is-sheet", sheet());
    document.body.classList.toggle("has-board-sheet", sheet());
    el.style.left = el.style.top = "";
    if (sheet()) {
      if (anchor && anchor.isConnected) anchor.scrollIntoView({ block: "start", behavior: still() ? "auto" : "smooth" });
      return;
    }
    const at = anchor && anchor.isConnected ? anchor.getBoundingClientRect() : { left: window.innerWidth, right: window.innerWidth, top: 0 };
    const width = el.offsetWidth, edge = 12;
    let left = at.right + edge;
    if (left + width > window.innerWidth - edge) left = at.left - edge - width;
    if (left < edge) left = window.innerWidth - edge - width;
    const top = Math.max(edge, Math.min(Math.max(72, at.top), window.innerHeight - edge - el.offsetHeight));
    el.style.left = left + "px";
    el.style.top = top + "px";
  }
  window.addEventListener("resize", () => { placePanel(); drawCells(); });

  // Closing keeps what was set up, or puts the board back as it was before.
  function closePanel(keep) {
    if (!panel) return;
    const closing = panel;
    const { el, id, isNew, spot } = closing;
    panel = null;
    clearTimeout(closing.timer);
    el.remove();
    hideGhost();
    hideSpot();
    document.body.classList.remove("has-board-sheet");
    if (id) {
      const card = elementOf(id, "item");
      const item = items.get(id);
      if (card) card.classList.remove("board-setting-up");
      if (keep && item && !(isNew && (item.kind === "app" ? !item.app : item.kind === "link" && !item.address))) {
        changed();
        if (card) card.focus();
        return;
      }
      bringBack();
      if (!isNew && card) { card.focus(); return; }
    }
    const cell = spot && spot.rect && cells.get(spot.section) && cells.get(spot.section).get(spot.rect.x + "," + spot.rect.y);
    if (cell && !cell.hidden) cell.firstChild.focus({ preventScroll: true });
    else if (el.contains(document.activeElement) || document.activeElement === document.body) addButton.focus({ preventScroll: true });
  }
  // A press on the board finishes the card being set up (or says what is
  // wrong with it) and does nothing else; scrolling past it doesn't.
  document.addEventListener("pointerdown", (event) => {
    if (!panel || !(event.target instanceof Node) || panel.el.contains(event.target)) return;
    if (!panel.id) closePanel(false);
    else if (board.contains(event.target)) event.stopPropagation();
  }, true);
  document.addEventListener("click", (event) => {
    if (!panel || !panel.id || !(event.target instanceof Node) || !board.contains(event.target)) return;
    event.preventDefault();
    event.stopPropagation();
    if (panel.finish) panel.finish();
    else closePanel(false);
  }, true);
  // Before anything else opens: false when the open card isn't right yet.
  async function panelDone() {
    if (panel && panel.finish) return panel.finish();
    closePanel(false);
    return true;
  }
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !panel || document.querySelector("dialog[open]")) return;
    event.preventDefault();
    event.stopPropagation();
    closePanel(false);
  }, true);

  // What a choice would look like, in its spot.
  let ghost = null;
  function hideGhost() {
    if (ghost) ghost.remove();
    ghost = null;
  }
  function showGhost(definition, spot, card) {
    hideGhost();
    const rect = roomFor(definition, spot, card.tall);
    const grid = gridOf(spot.section);
    if (!rect || !grid) return;
    ghost = make("li", { class: card.look + " board-ghost", "aria-hidden": "true" });
    ghost.inert = true;
    ghost.append.apply(ghost, parsed(card.face));
    ghost.style.gridArea = (rect.y + 1) + " / " + (rect.x + 1) + " / span " + rect.h + " / span " + rect.w;
    grid.append(ghost);
    tickClocks();
    if (!spot.rect) ghost.scrollIntoView({ block: "nearest" });
  }

  // `app`: the picker starts with this app chosen (Settings → Apps sends
  // one here right after it was connected, #597).
  async function openPicker(at, app, connection) {
    if (!(await panelDone())) return;
    const spot = at || { section: currentTab, rect: null, sized: false };
    const el = openPanel(at ? words.add_here : words.add_any, null);
    panel.spot = spot;
    if (spot.rect) {
      showSpot(spot.section, spot.rect);
      panel.anchor = spotEl;
    }
    const search = make("input", { type: "search", class: "text-input board-panel-search", "aria-label": words.search, placeholder: words.search, autocomplete: "off" });
    const lists = make("div", { class: "board-panel-list" });
    const choices = [];
    // A filter by service: the kinds that can show it. Only when some can.
    const services = new Map();
    for (const k of kinds.values()) for (const s of k.services || []) services.set(s.key, s.name);
    const service = make("select", { class: "board-panel-service", "aria-label": words.service });
    service.append(make("option", { value: "" }, words.any_service));
    for (const [key, name] of [...services].sort((a, b) => a[1].localeCompare(b[1]))) service.append(make("option", { value: key }, name));
    if (app && services.has(app)) service.value = app;
    const justConnected = () => (app && service.value === app ? connection : "");
    // Choosing an app here isn't adding it a second time: say so.
    const hint = make("p", { class: "board-panel-hint" });
    const [, before, link, after] = /^(.*?)\[(.*?)\](.*)$/.exec(words.add_hint) || ["", words.add_hint, "", ""];
    hint.append(before, link ? make("a", { href: board.dataset.connectionsUrl }, link) : "", after);
    let wanted = null;
    const preview = (definition) => {
      wanted = definition;
      freshCard(definition.kind, service.value, justConnected()).then((card) => {
        if (wanted === definition && panel && panel.el === el && !card.problems) showGhost(definition, spot, card);
      });
    };
    for (const group of groups) {
      const section = make("section");
      const list = make("ul");
      for (const definition of kinds.values()) {
        const [iconName, groupOf, hue] = looks[definition.kind] || ["layout-grid", "other", "blue"];
        if (groupOf !== group) continue;
        const li = make("li");
        const choose = button("", () => choice(definition), { class: "board-choice", "data-kind": definition.kind });
        const square = make("span", { class: "board-choice-icon tint-" + hue, "aria-hidden": "true" });
        square.append(icon(iconName));
        const text = make("span", { class: "board-choice-words" });
        text.append(make("strong", {}, definition.name), make("span", {}, definition.description));
        if (definition.needs) text.append(make("span", { class: "board-choice-needs" }, words.needs_connection));
        choose.append(square, text);
        choose.addEventListener("pointerenter", (event) => { if (event.pointerType === "mouse") preview(definition); });
        choose.addEventListener("focus", () => preview(definition));
        li.append(choose);
        list.append(li);
        choices.push({ li, definition, text: (definition.name + " " + definition.description).toLowerCase(),
          services: (definition.services || []).map((s) => s.key) });
      }
      if (!list.children.length) continue;
      if (words["group_" + group]) section.append(make("h3", {}, words["group_" + group]));
      section.append(list);
      lists.append(section);
    }
    const none = make("p", { class: "board-panel-none", hidden: "" }, words.no_match);
    const shown = () => choices.filter((c) => !c.li.hidden);
    const refilter = () => {
      const typed = search.value.trim().toLowerCase();
      for (const c of choices) c.li.hidden = !c.text.includes(typed) || (service.value && !c.services.includes(service.value));
      for (const section of lists.children) section.hidden = !section.querySelector("li:not([hidden])");
      none.hidden = shown().length > 0;
      if (typed && shown().length) preview(shown()[0].definition);
      else { wanted = null; hideGhost(); }
    };
    search.addEventListener("input", refilter);
    service.addEventListener("change", refilter);
    el.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && event.target === search) {
        event.preventDefault();
        if (search.value.trim() && shown().length) choice(shown()[0].definition);
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const stops = [search].concat(shown().map((c) => c.li.firstChild));
        const next = stops.indexOf(document.activeElement) + (event.key === "ArrowDown" ? 1 : -1);
        if (stops[next]) stops[next].focus();
      }
    });
    async function choice(definition) {
      wanted = null;
      const card = await freshCard(definition.kind, service.value, justConnected());
      if (!panel || panel.el !== el) return;
      if (card.problems) {
        none.textContent = card.problems.join(" ");
        none.hidden = false;
        return;
      }
      const rect = roomFor(definition, spot, card.tall);
      // The panel goes before the board changes, so nothing is put back.
      closePanel(false);
      const id = addItem(definition, spot.section, rect, spot.sized ? null : card.tall);
      if (!id) return;
      const item = items.get(id);
      Object.assign(item, { title: card.title, options: JSON.parse(JSON.stringify(card.options)), address: card.address || undefined, app: card.app || undefined, face: newFace(card) });
      wear(elementOf(id, "item"), item.face);
      draw();
      openSettings(id, card, spot);
    }
    el.append(search, services.size ? service : "", services.size ? hint : "", lists, none);
    if (service.value) refilter();
    placePanel();
    // Not on a phone, where it would open the keyboard over the choices.
    if (!matchMedia("(pointer: coarse)").matches) search.focus({ preventScroll: true });
    else el.querySelector("button").focus({ preventScroll: true });
  }

  // A card's settings, beside it. `card` and `spot` for one just added.
  async function openSettings(id, card, spot) {
    if (!(await panelDone())) return;
    const item = items.get(id);
    const cardEl = elementOf(id, "item");
    if (!item || !cardEl) return;
    const isNew = !!card;
    const definition = kinds.get(item.kind);
    const el = openPanel(definition ? definition.name : words.settings, cardEl);
    Object.assign(panel, { id, isNew, spot });
    cardEl.classList.add("board-setting-up");
    const which = { kind: item.kind };
    // A copy is like what it is a copy of until it is saved.
    if (!item.isNew) which.id = id;
    else if (item.copyOf) which.id = item.copyOf;
    if (!card) {
      placePanel();
      card = await askCard(Object.assign({
        title: item.title || "", address: item.address || "", app: item.app || "", options: JSON.stringify(item.options || {}),
      }, which));
      if (!panel || panel.el !== el) return;
    }
    const problems = make("div", { class: "board-panel-problems", role: "alert" });
    const complain = (list) => {
      problems.textContent = "";
      for (const text of list || []) problems.append(make("p", {}, text));
    };
    if (card.problems) {
      el.append(problems);
      complain(card.problems);
      placePanel();
      return;
    }
    const form = make("form", { class: "board-panel-form", novalidate: "" });
    const fields = make("div", { class: "board-panel-fields" });
    fields.append.apply(fields, parsed(card.form));
    // Its size, without dragging.
    const size = make("div", { class: "board-panel-size" });
    const steppers = [];
    for (const [label, side, dx, dy, less, more] of [[words.width, "w", 1, 0, words.narrower, words.wider], [words.height, "h", 0, 1, words.shorter, words.taller]]) {
      const group = make("div", { role: "group", "aria-label": label });
      const value = make("output", {});
      const step = (name, text, by) => tabTool(name, text, () => {
        resize(dx * by, dy * by);
        for (const tell of steppers) tell();
      });
      steppers.push(() => { const p = placeOf(items.get(id)); if (p) value.textContent = p[side]; });
      group.append(make("span", {}, label), step("minus", less, -1), value, step("plus", more, 1));
      size.append(group);
    }
    for (const tell of steppers) tell();
    function resize(dx, dy) {
      const thing = items.get(id);
      const p = placeOf(thing);
      const parent = parentOf(thing);
      const { cols, rows } = area(parent);
      const from = Object.assign({}, p);
      p.w = Math.max(1, Math.min(cols - p.x, p.w + dx, 24));
      p.h = Math.max(1, Math.min(rows == null ? 24 : rows - p.y, p.h + dy, 24));
      const before = rectsOf(parent);
      if (!settle(parent, thing, from)) { Object.assign(p, from); complain([words.full]); }
      draw();
      glide(parent, before, cardEl);
    }
    const row = make("p", { class: "board-dialog-actions" });
    row.append(
      make("button", { type: "submit", class: "button" }, isNew ? words.add_widget : words.finished),
      button(words.back, () => closePanel(false), { class: "button button-secondary" }),
    );
    if (!isNew) {
      row.append(button(words.remove, () => { closePanel(false); remove(id, "item"); }, { class: "button button-danger board-panel-remove" }));
      // What the card's menu has, for a finger, which has no menu.
      const rest = make("div", { class: "board-panel-rest" });
      if (definition) rest.append(button(words.duplicate, async () => { if (await panelDone()) duplicate(id); }, { class: "button button-secondary" }));
      if (sections().length > 1) {
        const move = make("select", { class: "board-edit-select", "aria-label": words.move_to });
        fillMoveTo(move, id, "item");
        move.addEventListener("change", async () => { const to = move.value; if (await panelDone()) moveTo(id, "item", to); });
        rest.append(move);
      }
      size.append(rest);
    }
    form.append(fields, size, problems, row);
    el.append(form);
    const mine = panel;
    let asked = 0;
    // The card as the form has it now. False when something isn't right.
    async function refresh(done) {
      if (mine.finishing) return false;
      clearTimeout(mine.timer);
      mine.timer = 0;
      const turn = ++asked;
      const sent = new URLSearchParams(new FormData(form));
      for (const [name, value] of Object.entries(which)) sent.set(name, value);
      sent.set("board", state.board);
      sent.set("typed", "1");
      if (done) sent.set("add", "1");
      let got;
      try {
        const answer = await fetch(board.dataset.cardUrl, { method: "POST", credentials: "same-origin", redirect: "manual", body: sent });
        got = answer.status === 200 || answer.status === 422 ? await answer.json() : { problems: [words.not_loaded] };
      } catch (e) {
        got = { problems: [words.not_loaded] };
      }
      if (turn !== asked) return false;
      if (panel !== mine) return false;
      complain(got.problems);
      if (got.problems) { placePanel(); return false; }
      fill(got);
      cardEl.classList.add("board-setting-up");
      return true;
    }
    function fill(got) {
      const thing = items.get(id);
      Object.assign(thing, { title: got.title, options: got.options, edited: true });
      // While a new address isn't one yet, the old one stays.
      if (thing.kind === "link" && got.address) thing.address = got.address;
      if (thing.isNew && thing.kind === "app" && !thing.copyOf) thing.app = got.app || undefined;
      thing.face = newFace(got);
      wear(cardEl, thing.face);
    }
    // Once at a time: pressed twice, it must not add a new app twice.
    mine.finish = () => {
      if (!mine.finishing) {
        mine.finishing = refresh(true).then((fine) => {
          mine.finishing = null;
          if (fine) closePanel(true);
          return fine;
        });
      }
      return mine.finishing;
    };
    const typed = () => {
      const app = form.elements.card_app;
      const more = form.querySelector("[data-new-app]");
      if (app && more) more.hidden = app.value !== "new";
      clearTimeout(mine.timer);
      mine.timer = setTimeout(() => { mine.timer = 0; refresh(false); }, 250);
    };
    fields.addEventListener("input", typed);
    fields.addEventListener("change", typed);
    form.addEventListener("submit", (event) => { event.preventDefault(); mine.finish(); });
    placePanel();
    cardEl.scrollIntoView({ block: sheet() ? "start" : "nearest" });
    const firstField = form.querySelector("input:not([type=hidden]), select, textarea, button");
    if (firstField && !matchMedia("(pointer: coarse)").matches) firstField.focus({ preventScroll: true });
    else el.querySelector("button").focus({ preventScroll: true });
  }

  // Ctrl/Cmd+Z undoes, with Shift (or Ctrl+Y) does again; not while typing.
  document.addEventListener("keydown", (event) => {
    if (!(event.ctrlKey || event.metaKey) || event.altKey || document.querySelector("dialog[open]")) return;
    const pressed = event.key.toLowerCase();
    if (pressed !== "z" && !(pressed === "y" && !event.shiftKey)) return;
    const at = event.target;
    if (at && at.closest && at.closest("input, textarea, select, [contenteditable]")) return;
    event.preventDefault();
    if (pressed === "y" || event.shiftKey) travel(future, past, words.redone);
    else travel(past, future, words.undone);
  });

  // ----- saving ---------------------------------------------------------------

  // Numbers for what exists, "n<k>" for what this page made.
  const ref = (id) => (/^\d+$/.test(String(id)) ? Number(id) : String(id));
  function placesOut(thing) {
    return Object.entries(thing.places).map(([l, p]) => ({
      layout: Number(l), parent: ref(p.parent), x: p.x, y: p.y, w: p.w, h: p.h,
    }));
  }

  async function save(next) {
    // A card still being set up is finished first, or says what is wrong.
    if (!(await panelDone())) return;
    const body = {
      board: state.board,
      changes: state.changes,
      tabs: Array.from(tabs.values()).map((t) => ({ id: ref(t.id), name: t.name })),
      containers: Array.from(containers.values()).map((c) => ({
        id: ref(c.id), name: c.name, options: c.options, places: placesOut(c),
      })),
      items: Array.from(items.values()).map((i) => (i.isNew
        ? { id: i.id, kind: i.kind, title: i.title, options: i.options, copy_of: i.copyOf, app: i.app, address: i.kind === "link" ? i.address : undefined, places: placesOut(i) }
        : i.edited
          ? { id: ref(i.id), kind: i.kind, title: i.title, options: i.options, address: i.kind === "link" ? i.address : undefined, places: placesOut(i) }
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
    if (el && isCard(id)) els.set("c" + id, el);
    else if (el) cardTools(el, id, "container");
  }
  // Items made before boards had places: give them one now.
  for (const item of items.values()) {
    if (Object.keys(item.places).length === 0) {
      const definition = kinds.get(item.kind);
      if (placeIn(item, currentTab, definition ? definition.w : 2, definition ? definition.h : 1, true)) mustSave = true;
    }
  }
  now = written();
  showChanged();
  draw();
  // Sent here to show an app just connected. Taken off the address, so a
  // reload doesn't ask again.
  const asked = new URL(location.href);
  if (asked.searchParams.has("add")) {
    const app = asked.searchParams.get("add");
    const connection = asked.searchParams.get("connection");
    asked.searchParams.delete("add");
    asked.searchParams.delete("connection");
    history.replaceState(history.state, "", asked);
    openPicker(null, app, connection);
  }
})();
