// Default's globe (2026-12-19): a real Earth behind the top of every page
// with the menu, in the colour of the part
// you are in and turning slowly.
// The owner's choices come from the body's data-globe (src/theme/globe.rs):
// style, placing, colour, size, strength, turning, speed.
// Drawn with d3-geo (Natural Earth shapes); the dotted look with cobe.
(function () {
  "use strict";
  const body = document.body, root = document.documentElement;
  const content = document.querySelector(".page-body");
  if (!body.dataset.globe || !content || typeof d3 === "undefined" || typeof topojson === "undefined") return;
  const [picked, place, tint, sizeWord, strengthWord, turnWord, speedWord] = body.dataset.globe.split(",");
  // A dashboard's top panel, when there is one: the globe ends where it does.
  const day = document.querySelector("[data-day]");
  const size = Number(sizeWord) / 100, strength = Number(strengthWord) / 100, speed = Number(speedWord) / 100;
  const turning = turnWord === "on";

  // The map arrives after the first picture: the globe's edge and air are
  // drawn at once, so changing page doesn't flash.
  // Coastlines and borders are kept in short pieces, and land in its separate
  // shapes, each with the circle on the globe that holds it: only what is in
  // view is drawn. The whole world is far too much to redraw many times a second.
  let coasts = null, borders = null, shapes = null;

  const stage = document.createElement("div");
  stage.className = "globe-stage";
  stage.setAttribute("aria-hidden", "true");
  const flat = document.createElement("canvas");
  // The fades are a still layer over the globe (bottleship.css), not a mask:
  // a mask has the whole picture put together again on every redraw.
  const fade = document.createElement("div");
  fade.className = "globe-fade";
  stage.append(flat, fade);
  const ctx = flat.getContext("2d");

  // Dots need WebGL; without it the coastlines are drawn.
  let style = picked, cobe = null, dots = null, dotsBox = null, globe = null;
  if (style === "dots") {
    const gl = document.createElement("canvas");
    if (!(gl.getContext("webgl2") || gl.getContext("webgl"))) style = "lines";
  }
  body.appendChild(stage);

  const probe = document.createElement("span");
  probe.hidden = true;
  body.appendChild(probe);
  const paint = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const lightDevice = matchMedia("(prefers-color-scheme: light)");
  const contrast = matchMedia("(prefers-contrast: more), (forced-colors: active)");
  const still = matchMedia("(prefers-reduced-motion: reduce)");
  // Set when redraws keep arriving late: the soft edge of the coasts goes.
  let lean = false, late = 0;
  // The planet's own colours, where the page gives it some (Default's light
  // dashboards): [its middle, its edge].
  let sea = null;
  let ink = "", rgb = [0.5, 0.45, 0.95], dark = true, shown = true, inView = true, geo = null;
  // It goes on turning from where the last page left it.
  let lon = 12;
  try { lon = Number(sessionStorage.getItem("globe-lon") ?? 12) || 0; } catch (e) { /* no storage */ }
  window.addEventListener("pagehide", () => {
    try { sessionStorage.setItem("globe-lon", String(lon)); } catch (e) { /* no storage */ }
  });
  const dpr = Math.min(window.devicePixelRatio || 1, 2);

  // A colour as the page works it out, in numbers from 0 to 1.
  function numbers(colour) {
    paint.clearRect(0, 0, 1, 1);
    paint.fillStyle = colour;
    paint.fillRect(0, 0, 1, 1);
    return [...paint.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => v / 255);
  }

  function colours() {
    // --on-dark is the stylesheet's own word for which side the page is on.
    dark = getComputedStyle(root).getPropertyValue("--on-dark").trim() !== "0";
    stage.classList.toggle("on-light", !dark);
    if (tint !== "theme") {
      const own = dark ? tint : "color-mix(in srgb, " + tint + " 76%, black)";
      body.style.setProperty("--here", own);
      body.style.setProperty("--here-2", own);
    }
    const worked = (colour) => { probe.style.color = colour; return getComputedStyle(probe).color; };
    sea = day && getComputedStyle(body).getPropertyValue("--globe-sea").trim()
      ? [worked("var(--globe-sea)"), worked("var(--globe-sea-edge)")] : null;
    ink = sea ? "#ffffff" : worked("var(--here, var(--link))");
    rgb = numbers(ink);
  }

  function measure() {
    const box = content.getBoundingClientRect(), rem = parseFloat(getComputedStyle(root).fontSize);
    const left = box.left + window.scrollX, top = box.top + window.scrollY;
    const W = Math.round(body.clientWidth - left);
    // Down to the foot of a dashboard's top panel, or else as far as the
    // theme's own light goes, fading as it does.
    const panel = day ? day.getBoundingClientRect().bottom + window.scrollY : null;
    const low = panel ?? top + 13.75 * rem;
    const H = Math.round(place === "horizon" ? panel ?? 28 * rem : low), open = low - top;
    // The horizon fades out under the words, and downward where no panel ends it.
    stage.classList.toggle("on-horizon", place === "horizon");
    stage.classList.toggle("fades-down", place === "horizon" && panel === null);
    let R, cx, cy, lat;
    if (place === "horizon") {
      // A very large Earth seen near its edge: a circle of 108.55rem, centred at 90% across.
      R = 108.55 * rem * size;
      cx = body.clientWidth * 0.9 - left;
      cy = (112.6 - 108.55) * rem + R;
      lat = -24;
    } else if (place === "rising") {
      R = low * 0.66 * size;
      cx = W * 0.74;
      cy = low * 0.99;
      lat = 6;
    } else {
      R = open * 0.44 * size;
      cx = W - Math.max(R, open * 0.44) - 70;
      cy = top + open / 2;
      lat = 22;
    }
    geo = { W, H, R, cx, cy, lat };
    stage.style.left = left + "px";
    stage.style.width = W + "px";
    stage.style.height = H + "px";
    flat.width = W * dpr;
    flat.height = H * dpr;
  }

  const unit = ([lon, lat]) => {
    const a = (lon * Math.PI) / 180, b = (lat * Math.PI) / 180;
    return [Math.cos(b) * Math.cos(a), Math.cos(b) * Math.sin(a), Math.sin(b)];
  };
  const apart = (a, b) => Math.acos(Math.max(-1, Math.min(1, a[0] * b[0] + a[1] * b[1] + a[2] * b[2])));

  // The circle that holds these points: [middle, radius, what].
  function held(points, what) {
    const units = points.map(unit), sum = [0, 0, 0];
    for (const u of units) for (let i = 0; i < 3; i++) sum[i] += u[i];
    const long = Math.hypot(...sum) || 1, middle = sum.map((v) => v / long);
    let radius = 0;
    for (const u of units) radius = Math.max(radius, apart(middle, u));
    return [middle, radius, what];
  }
  function pieces(mesh) {
    const all = [];
    for (const line of mesh.coordinates) {
      for (let at = 0; at < line.length - 1; at += 24) {
        const piece = line.slice(at, at + 25);
        all.push(held(piece, piece));
      }
    }
    return all;
  }
  function read(world) {
    coasts = pieces(topojson.mesh(world, world.objects.land));
    borders = pieces(topojson.mesh(world, world.objects.countries, (a, b) => a !== b));
    const land = topojson.feature(world, world.objects.land);
    shapes = (land.features ?? [land]).flatMap((feature) => {
      const g = feature.geometry, polygons = g.type === "Polygon" ? [g.coordinates] : g.coordinates;
      return polygons.map((polygon) => held(polygon[0], polygon));
    });
  }

  // The circle that holds what the canvas shows of the globe.
  function view(proj) {
    const { W, H, R, cx, cy } = geo, points = [];
    for (let i = 0; i <= 8; i++) {
      for (let j = 0; j <= 8; j++) {
        const x = (W * i) / 8 - cx, y = (H * j) / 8 - cy, out = Math.max(1, Math.hypot(x, y) / (R * 0.999));
        points.push(proj.invert([cx + x / out, cy + y / out]));
      }
    }
    return held(points, null);
  }

  function cobeState() {
    const { W, H, R, cx, cy, lat } = geo, scale = (2.5 * R) / H;
    const mix = (to, k) => rgb.map((v) => v * (1 - k) + to * k);
    // On a planet of its own colour the dots are light laid over it (light.css).
    const bright = dark || sea;
    return {
      width: W, height: H, devicePixelRatio: dpr, scale,
      offset: [(2 * (cx - W / 2)) / scale, (2 * (cy - H / 2)) / scale],
      phi: Math.PI * 1.5 - (lon * Math.PI) / 180, theta: (lat * Math.PI) / 180,
      dark: bright ? 1 : 0, diffuse: bright ? 1.4 : 0.6, mapSamples: place === "horizon" ? 160000 : 24000,
      mapBrightness: (bright ? 7 : 1.3) * strength, mapBaseBrightness: bright ? 0.02 : 0,
      baseColor: bright ? mix(1, 0.1) : mix(1, 0.3), markerColor: rgb,
      glowColor: sea ? [0, 0, 0] : dark ? rgb.map((v) => v * 0.55) : mix(1, 0.7), markers: [],
    };
  }

  function draw() {
    const { W, H, R, cx, cy, lat } = geo;
    if (style === "dots") {
      if (globe) globe.update(cobeState());
      else if (cobe) globe = cobe(dots, cobeState());
      flat.hidden = Boolean(cobe && !sea);
      if (!sea) return;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, W, H);
    const proj = d3.geoOrthographic().translate([cx, cy]).scale(R).rotate([-lon, -lat])
      .clipAngle(90).clipExtent([[-4, -4], [W + 4, H + 4]]);
    // On a light page the lines are dark, as the words are: drawn faintly.
    // White on a planet of its own colour: as strong as the picture the owner picked.
    const k = strength * (dark ? 1.45 : sea ? 0.72 : 0.5);
    // Each shape is worked out once, then filled or stroked as often as needed.
    const shape = (thing) => { const made = new Path2D(); d3.geoPath(proj, made)(thing); return made; };
    const stroke = (made, alpha, width) => {
      ctx.globalAlpha = Math.min(1, alpha * k); ctx.lineWidth = width; ctx.strokeStyle = ink; ctx.stroke(made);
    };
    const fill = (made, alpha) => {
      ctx.globalAlpha = Math.min(1, alpha * k); ctx.fillStyle = ink; ctx.fill(made);
    };
    ctx.lineJoin = "round";
    // The glow of the air around the planet.
    const spread = Math.min(R * 0.06, 70), air = ctx.createRadialGradient(cx, cy, R - spread, cx, cy, R + spread);
    air.addColorStop(0, "transparent");
    air.addColorStop(0.5, ink);
    air.addColorStop(1, "transparent");
    ctx.globalAlpha = Math.min(1, (dark ? 0.18 : 0.3) * k);
    ctx.fillStyle = air;
    ctx.beginPath();
    ctx.arc(cx, cy, R + spread, 0, 2 * Math.PI);
    ctx.fill();
    const sphere = shape({ type: "Sphere" }), grid = (degrees) => shape(d3.geoGraticule().step([degrees, degrees])());
    // Land and lines: only those in view, and without the smoothing that the
    // map's many points don't need.
    const seen = coasts ? view(proj) : null;
    const inView = (all) => all.filter(([middle, radius]) => apart(middle, seen[0]) <= radius + seen[1]).map((one) => one[2]);
    const flatShape = (type, all) => {
      proj.precision(0);
      const made = shape({ type, coordinates: inView(all) });
      proj.precision(0.7);
      return made;
    };
    // The sea. On a planet of its own colour the lines alone are lost, so its
    // land is filled too.
    const filled = style === "solid" || (sea && style === "lines");
    if (sea) {
      const deep = ctx.createRadialGradient(cx, cy, R * 0.97, cx, cy, R);
      deep.addColorStop(0, sea[0]);
      deep.addColorStop(1, sea[1]);
      ctx.globalAlpha = 1;
      ctx.fillStyle = deep;
      ctx.fill(sphere);
    }
    fill(sphere, filled ? 0.1 : 0.05);
    if (style === "dots") {
      // The dots are cobe's.
    } else if (filled) {
      stroke(grid(30), 0.09, 1);
      if (shapes) {
        const land = flatShape("MultiPolygon", shapes);
        fill(land, dark ? 0.3 : 0.34);
        stroke(land, 0.75, 0.9);
      }
      const lit = ctx.createRadialGradient(cx - R * 0.45, cy - R * 0.85, 0, cx, cy, R);
      lit.addColorStop(0, "rgb(255 255 255/.16)");
      lit.addColorStop(0.55, "transparent");
      lit.addColorStop(1, dark ? "rgb(0 0 0/.14)" : sea ? "rgb(255 255 255/.36)" : "rgb(0 0 0/.45)");
      ctx.globalAlpha = 1;
      ctx.fillStyle = lit;
      ctx.fill(sphere);
    } else if (style === "countries") {
      stroke(grid(10), 0.1, 1);
      if (shapes) {
        fill(flatShape("MultiPolygon", shapes), 0.09);
        stroke(flatShape("MultiLineString", borders), 0.45, 0.8);
        stroke(flatShape("MultiLineString", coasts), 0.85, 1.1);
      }
    } else {
      stroke(grid(15), 0.16, 1);
      if (coasts) {
        const coast = flatShape("MultiLineString", coasts);
        if (!lean) stroke(coast, 0.16, 4.5);
        stroke(coast, 0.95, 1.2);
      }
    }
    stroke(sphere, 0.85, 1.6);
    ctx.globalAlpha = 1;
  }

  // Everything again: the colours, the size and one frame. More contrast
  // (the person's switch or the device's) takes the globe away.
  function apply() {
    shown = !(contrast.matches || root.classList.contains("a11y-contrast"));
    stage.hidden = !shown;
    body.classList.toggle("has-globe", shown);
    if (!shown) {
      body.style.removeProperty("--here");
      body.style.removeProperty("--here-2");
      return;
    }
    colours();
    measure();
    draw();
  }

  apply();
  const resized = new ResizeObserver(() => { if (shown) { measure(); draw(); } });
  resized.observe(body);
  if (day) resized.observe(day);
  new IntersectionObserver((entries) => { inView = entries[entries.length - 1].isIntersecting; }).observe(stage);
  new MutationObserver(apply).observe(root, { attributes: true, attributeFilter: ["class", "data-mode", "data-set"] });
  lightDevice.addEventListener("change", apply);
  contrast.addEventListener("change", apply);

  // Now what the drawing needs.
  (async () => {
    if (style === "dots") {
      try {
        cobe = (await import("/static/vendor/cobe/cobe-2.2.0.js")).default;
        dotsBox = document.createElement("div");
        dots = document.createElement("canvas");
        dotsBox.appendChild(dots);
        stage.appendChild(dotsBox);
      } catch (e) {
        style = "lines";
      }
    }
    if (style !== "dots") {
      try {
        const answer = await fetch("/static/vendor/world-atlas/countries-50m-2.0.2.json");
        if (!answer.ok) return;
        read(await answer.json());
      } catch (e) {
        return;
      }
    }
    if (shown) { measure(); draw(); }
  })();

  if (!turning) return;
  // Thirty pictures a second is smooth at this speed. A machine that can't
  // keep up is given fewer, so the rest of the page (the Network map's
  // traffic above all) keeps moving.
  // The Network map's page gets half as many to begin with, for the same reason.
  const often = document.querySelector('script[src="/static/network-graph.js"]') ? 64 : 32;
  let last = performance.now(), wait = often, drew = null;
  requestAnimationFrame(function tick(now) {
    requestAnimationFrame(tick);
    if (drew !== null) {
      late = now - drew > 25 ? late + 1 : 0;
      if (late >= 5) lean = true;
      // More than two screen frames late: draw less often.
      wait = now - drew > 50 ? Math.min(250, wait * 1.5) : Math.max(often, wait * 0.8);
      drew = null;
    }
    if (now - last < wait) return;
    const step = Math.min(now - last, 1000);
    last = now;
    if (!shown || !inView || still.matches || root.classList.contains("a11y-calm")) return;
    // On the horizon the edge moves 37 px a second at 100%.
    const degrees = place === "horizon" ? (37 / geo.R) * (180 / Math.PI) : 2;
    lon -= (step * degrees * speed) / 1000;
    if (lon < -180) lon += 360;
    draw();
    drew = now;
  });
})();
