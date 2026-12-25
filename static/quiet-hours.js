// Quiet hours on Settings, Alerts (2026-12-23): a line from noon to noon, drawn
// from the From and Until fields, that can be dragged and moved with the arrow
// keys. The fields are what is sent; without this script they are all there is.
(function () {
  var part = document.querySelector(".quiet-hours");
  if (!part) return;
  var line = part.querySelector(".quiet-line");
  var from = part.querySelector("#quiet_from");
  var until = part.querySelector("#quiet_until");
  if (!line || !from || !until) return;
  var nights = line.querySelectorAll(".quiet-night");
  var length = line.querySelector(".quiet-length");
  var zone = part.querySelector(".quiet-zone");
  var change = part.querySelector(".quiet-change");
  var ends = part.querySelector("[data-until]");
  var STEP = 15;
  var DAY = 1440;

  function read(field) {
    var m = /^(\d\d):(\d\d)/.exec(field.value);
    return m ? Number(m[1]) * 60 + Number(m[2]) : null;
  }
  function two(n) {
    return (n < 10 ? "0" : "") + n;
  }
  function clock(m) {
    return two(Math.floor(m / 60)) + ":" + two(m % 60);
  }
  // From `a` forward to `b`, in minutes.
  function gap(a, b) {
    return (b - a + DAY) % DAY;
  }
  // Where a time is on the line, in percent from its start at noon.
  function at(m) {
    return gap(DAY / 2, m) / 14.4;
  }
  function rtl() {
    return getComputedStyle(line).direction === "rtl";
  }
  // The stored times: the note about the clocks changing is about these.
  function stored() {
    return Array.prototype.map
      .call(part.querySelectorAll('input[name^="quiet_"]'), function (el) {
        return el.name === "quiet_urgent" ? "" : el.type === "checkbox" ? el.checked : el.value;
      })
      .join();
  }
  var before = stored();

  function words(minutes) {
    var h = Math.floor(minutes / 60);
    var m = minutes % 60;
    var shape = m === 0 ? line.dataset.hours : h === 0 ? line.dataset.minutes : line.dataset.both;
    return shape.replace("{h}", h).replace("{m}", m);
  }

  function place(night, start, width) {
    night.hidden = width <= 0;
    night.style.insetInlineStart = start + "%";
    night.style.inlineSize = width + "%";
  }

  // The length, in the wider piece of the night: without its moon when that is
  // too much, beside the night when the words alone won't fit.
  function label(minutes, pieces) {
    length.hidden = minutes === 0;
    if (length.hidden) return;
    length.lastElementChild.textContent = words(minutes);
    var wide = pieces[0][1] >= pieces[1][1] ? pieces[0] : pieces[1];
    var all = line.clientWidth;
    var start = (wide[0] * all) / 100;
    var width = (wide[1] * all) / 100;
    var moon = length.firstElementChild;
    moon.style.display = "";
    var own = length.offsetWidth;
    if (own + 16 > width) {
      moon.style.display = "none";
      if (length.offsetWidth + 16 > width) moon.style.display = "";
      own = length.offsetWidth;
    }
    var where = start + (width - own) / 2;
    if (own + 16 > width) {
      where = start + width + 16;
      if (where + own > all) where = start - own - 16;
    }
    length.style.insetInlineStart = where + "px";
  }

  function draw() {
    var a = read(from);
    var b = read(until);
    if (change) change.hidden = stored() !== before;
    if (a === null || b === null) return;
    var minutes = gap(a, b);
    var start = at(a);
    var stop = at(b) || 100;
    var pieces = [[start, stop - start], [0, 0]];
    if (minutes === 0) pieces = [[start, 0], [0, 0]];
    // A time across noon is in two pieces, one at each end of the line.
    else if (stop < start) pieces = [[start, 100 - start], [0, stop]];
    place(nights[0], pieces[0][0], pieces[0][1]);
    place(nights[1], pieces[1][0], pieces[1][1]);
    label(minutes, pieces);
    line.querySelectorAll(".quiet-grip").forEach(function (grip) {
      var first = grip.dataset.grip === "from";
      var time = first ? a : b;
      grip.style.insetInlineStart = (first ? start : stop) + "%";
      grip.setAttribute("aria-valuenow", time);
      grip.setAttribute("aria-valuetext", clock(time));
    });
    if (zone) {
      var next = b < a ? zone.dataset.next.replace("{}", clock(b)) + " " : "";
      zone.textContent = minutes === 0 ? zone.dataset.same : next + zone.dataset.zone;
    }
    if (ends) ends.textContent = clock(b);
  }

  function set(field, m) {
    var value = clock((m + DAY) % DAY);
    if (field.value === value) return;
    field.value = value;
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }

  line.addEventListener("keydown", function (event) {
    var grip = event.target.closest(".quiet-grip");
    if (!grip) return;
    var right = rtl() ? -STEP : STEP;
    var by = { ArrowRight: right, ArrowLeft: -right, ArrowUp: STEP, ArrowDown: -STEP }[event.key];
    if (!by) return;
    event.preventDefault();
    var first = grip.dataset.grip === "from";
    var time = read(first ? from : until);
    var other = read(first ? until : from);
    if (time === null || other === null) return;
    // One end stops short of the other: stepping past would turn a short time
    // into nearly a whole day.
    var room = by > 0 ? gap(time, other) : gap(other, time);
    if (room !== 0 && room <= STEP) return;
    set(first ? from : until, time + by);
  });

  var held = null;
  line.addEventListener("pointerdown", function (event) {
    var grip = event.target.closest(".quiet-grip");
    var night = event.target.closest(".quiet-night");
    if (event.button !== 0 || (!grip && !night) || from.matches(":disabled")) return;
    var a = read(from);
    var b = read(until);
    if (a === null || b === null) return;
    event.preventDefault();
    if (grip) grip.focus({ preventScroll: true });
    held = { end: grip ? grip.dataset.grip : "both", x: event.clientX, a: a, b: b, moved: false };
    line.setPointerCapture(event.pointerId);
  });

  line.addEventListener("pointermove", function (event) {
    if (!held) return;
    var across = event.clientX - held.x;
    // A press alone changes nothing.
    if (!held.moved && Math.abs(across) < 3) return;
    held.moved = true;
    var by = ((rtl() ? -across : across) / line.clientWidth) * DAY;
    if (held.end === "both") {
      by = Math.round(by / STEP) * STEP;
      set(from, held.a + by);
      set(until, held.b + by);
      return;
    }
    var first = held.end === "from";
    var time = first ? held.a : held.b;
    by = Math.round((time + by) / STEP) * STEP - time;
    var minutes = gap(held.a, held.b) + (first ? -by : by);
    minutes = Math.min(DAY - STEP, Math.max(STEP, minutes));
    if (first) set(from, held.b - minutes);
    else set(until, held.a + minutes);
  });

  function drop() {
    held = null;
  }
  line.addEventListener("pointerup", drop);
  line.addEventListener("pointercancel", drop);

  part.addEventListener("input", draw);
  part.addEventListener("change", draw);
  line.hidden = false;
  new ResizeObserver(draw).observe(line);
  draw();
})();
