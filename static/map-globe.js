// The visitor map's globe (#517). Draws the countries named in the stage's
// data-countries attribute as markers on a globe, with cobe (static/vendor/cobe, MIT). It
// does nothing at all when the browser has no WebGL: the page's flat map and
// its table of numbers stay as they are. The table is the source of the
// numbers; the globe is only a picture, so it is hidden from screen readers.
(function () {
  "use strict";
  var stage = document.querySelector("[data-map-stage]");
  if (!stage) return;

  function webgl() {
    try {
      var probe = document.createElement("canvas");
      return !!(probe.getContext("webgl2") || probe.getContext("webgl"));
    } catch (error) {
      return false;
    }
  }
  if (!webgl()) return;
  // cobe is a module; loaded here (not with import) so the page never waits for it.
  import("/static/vendor/cobe/cobe-2.2.0.js").then(function (cobe) {
    start(cobe.default);
  }, function () {});

  function start(createGlobe) {

  var countries;
  try {
    countries = JSON.parse(stage.getAttribute("data-countries")).countries;
  } catch (error) {
    return;
  }
  if (!Array.isArray(countries) || countries.length === 0) return;

  var reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
  var small = window.matchMedia("(max-width: 37.5em)");

  // Theme colours: four hidden swatches read through the page's own CSS, then
  // turned into the 0 to 1 numbers cobe wants. A canvas turns any CSS colour
  // (color-mix and all) into plain red, green and blue.
  var paint = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  function rgb(element) {
    var colour = getComputedStyle(element).color;
    paint.clearRect(0, 0, 1, 1);
    paint.fillStyle = "#000";
    paint.fillStyle = colour;
    paint.fillRect(0, 0, 1, 1);
    var d = paint.getImageData(0, 0, 1, 1).data;
    return [d[0] / 255, d[1] / 255, d[2] / 255];
  }
  function colours() {
    var found = {};
    stage.querySelectorAll("[data-map-colour]").forEach(function (swatch) {
      found[swatch.getAttribute("data-map-colour")] = rgb(swatch);
    });
    var page = found.page || [0, 0, 0];
    var light = 0.2126 * page[0] + 0.7152 * page[1] + 0.0722 * page[2];
    found.dark = light < 0.5 ? 1 : 0;
    return found;
  }

  // Marker size grows with the square root of a country's share, so one busy
  // country does not hide the rest.
  var most = countries.reduce(function (top, c) { return Math.max(top, c.visits); }, 1);
  var SMALLEST = 0.03;
  var LARGEST = 0.09;
  var markers = countries.map(function (c) {
    return {
      location: [c.lat, c.lon],
      size: SMALLEST + (LARGEST - SMALLEST) * Math.sqrt(c.visits / most),
    };
  });

  // cobe's angles for a latitude and longitude, to face that place.
  function facing(lat, lon) {
    return [Math.PI * 1.5 - (lon * Math.PI) / 180, (lat * Math.PI) / 180];
  }
  var start = facing(countries[0].lat, countries[0].lon);

  var frame = document.createElement("div");
  frame.className = "map-globe-frame";
  frame.tabIndex = 0;
  frame.setAttribute("role", "group");
  frame.setAttribute("aria-label", stage.getAttribute("data-globe-label") || "");
  var canvas = document.createElement("canvas");
  canvas.className = "map-globe";
  canvas.setAttribute("aria-hidden", "true");
  frame.appendChild(canvas);
  stage.appendChild(frame);
  stage.classList.add("map-live");

  var state = {
    phi: start[0],
    theta: Math.max(-0.6, Math.min(0.6, start[1])),
    flatten: 0,
    target: 0,
  };
  var size = 0;
    var high = 0;
  var dpr = Math.min(window.devicePixelRatio || 1, 2);
  var palette = colours();
  var globe = null;
  var settled = false; // the user has taken hold: no more turning on its own
  var held = false; // pointer or focus is on it: pause
  var dragging = false;
  var visible = true;
  var onScreen = true;
  var frameRequest = 0;
  var last = 0;

  function options() {
    return {
      width: Math.round(size * dpr),
      height: Math.round(high * dpr),
      devicePixelRatio: dpr,
      phi: state.phi,
      theta: state.theta,
      flatten: state.flatten,
      dark: palette.dark,
      diffuse: 1.2,
      mapSamples: small.matches ? 8000 : 16000,
      mapBrightness: palette.dark ? 6 : 2,
      baseColor: palette.base || [0.3, 0.3, 0.3],
      markerColor: palette.marker || [0.3, 0.5, 1],
      glowColor: palette.glow || [0.4, 0.4, 0.6],
      markers: markers,
    };
  }

  function measure() {
    var box = frame.getBoundingClientRect();
    var wide = Math.round(box.width);
    var tall = Math.round(box.height);
    if (wide < 40 || tall < 20 || (wide === size && tall === high)) return false;
    size = wide;
    high = tall;
    return true;
  }

  function draw() {
    if (!globe) return;
    globe.update({
      phi: state.phi,
      theta: state.theta,
      flatten: state.flatten,
      width: Math.round(size * dpr),
      height: Math.round(high * dpr),
    });
  }

  function running() {
    return visible && onScreen;
  }

  function turning() {
    return !reduced.matches && !settled && !held && !dragging && state.target === 0 && state.flatten === 0;
  }

  function tick(now) {
    frameRequest = 0;
    if (!running()) return;
    var step = last ? Math.min(now - last, 100) : 16;
    last = now;
    var busy = false;
    if (state.flatten !== state.target) {
      var move = step / 700;
      state.flatten = state.flatten < state.target
        ? Math.min(state.target, state.flatten + move)
        : Math.max(state.target, state.flatten - move);
      busy = true;
    }
    if (turning()) {
      state.phi += step * 0.00012;
      busy = true;
    }
    draw();
    if (busy) frameRequest = requestAnimationFrame(tick);
    else last = 0;
  }
  function wake() {
    if (!frameRequest && running()) frameRequest = requestAnimationFrame(tick);
  }

  function open() {
    measure();
    if (!size) {
      size = 480;
      high = 480;
    }
    globe = createGlobe(canvas, options());
    wake();
  }

  // Turning by hand: drag, or the arrow keys when it has focus.
  var from = null;
  canvas.addEventListener("pointerdown", function (event) {
    dragging = true;
    settled = true;
    from = [event.clientX, event.clientY];
    canvas.setPointerCapture(event.pointerId);
  });
  canvas.addEventListener("pointermove", function (event) {
    if (!dragging || !from) return;
    var per = 1 / (size * 0.4);
    state.phi += (event.clientX - from[0]) * per;
    state.theta = Math.max(-1.2, Math.min(1.2, state.theta + (event.clientY - from[1]) * per));
    from = [event.clientX, event.clientY];
    draw();
  });
  function letGo() {
    dragging = false;
    from = null;
  }
  canvas.addEventListener("pointerup", letGo);
  canvas.addEventListener("pointercancel", letGo);
  frame.addEventListener("keydown", function (event) {
    var by = 0.15;
    if (event.key === "ArrowLeft") state.phi -= by;
    else if (event.key === "ArrowRight") state.phi += by;
    else if (event.key === "ArrowUp") state.theta = Math.min(1.2, state.theta + by);
    else if (event.key === "ArrowDown") state.theta = Math.max(-1.2, state.theta - by);
    else return;
    event.preventDefault();
    settled = true;
    draw();
  });
  frame.addEventListener("pointerenter", function () { held = true; });
  frame.addEventListener("pointerleave", function () { held = false; wake(); });
  frame.addEventListener("focusin", function () { held = true; });
  frame.addEventListener("focusout", function () { held = false; wake(); });

  // Globe or flat map: cobe unrolls the globe (flatten 0 to 1 and back).
  var buttons = document.querySelectorAll("[data-map-mode]");
  var switcher = document.querySelector("[data-map-switch]");
  function choose(mode) {
    state.target = mode === "flat" ? 1 : 0;
    // The flat map is twice as wide as it is tall: the frame changes shape with it.
    frame.classList.toggle("map-flat", state.target === 1);
    if (measure()) draw();
    if (reduced.matches) state.flatten = state.target;
    buttons.forEach(function (button) {
      button.setAttribute("aria-pressed", String(button.getAttribute("data-map-mode") === mode));
    });
    wake();
    draw();
  }
  buttons.forEach(function (button) {
    button.addEventListener("click", function () { choose(button.getAttribute("data-map-mode")); });
  });
  if (switcher) switcher.hidden = false;

  // Draw nothing while nobody can see it.
  document.addEventListener("visibilitychange", function () {
    visible = !document.hidden;
    last = 0;
    wake();
  });
  if ("IntersectionObserver" in window) {
    new IntersectionObserver(function (entries) {
      onScreen = entries[entries.length - 1].isIntersecting;
      last = 0;
      wake();
    }).observe(frame);
  }
  if ("ResizeObserver" in window) {
    new ResizeObserver(function () {
      if (measure()) { draw(); wake(); }
    }).observe(frame);
  }
  reduced.addEventListener("change", wake);
  // A new theme or light/dark switch: read the colours again.
  new MutationObserver(function () {
    palette = colours();
    if (globe) globe.update({
      dark: palette.dark,
      mapBrightness: palette.dark ? 6 : 2,
      baseColor: palette.base,
      markerColor: palette.marker,
      glowColor: palette.glow,
    });
  }).observe(document.documentElement, { attributes: true, attributeFilter: ["data-mode", "data-theme", "class"] });

  open();
  choose("globe");
  }
})();
