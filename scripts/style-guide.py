#!/usr/bin/env python3
"""Writes themes/STYLE-GUIDE-default.html, the style guide of the Default theme (v3).

The guide carries the theme's own files (theme.json, colour.css, light.css) word for word, and
its tables and examples are read from them in the browser, so it cannot say something the theme
does not. tests/style_guide.rs fails when the files have changed and the guide was not rebuilt.

Run it from anywhere: python3 scripts/style-guide.py
"""
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
THEME = ROOT / "themes" / "standard"
OUT = ROOT / "themes" / "STYLE-GUIDE-default.html"


def carried(name):
    text = (THEME / name).read_text(encoding="utf-8").rstrip()
    if "</script" in text.lower():
        raise SystemExit(f"{name} holds </script, so the guide cannot carry it")
    return text


PAGE = r"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Bottleship: the Default theme (v3)</title>
<!-- Made by scripts/style-guide.py. Do not edit by hand: change that script or the theme, then run it. -->
<style>
  body { margin: 0; padding: 1.5rem; background: #16171d; color: #eceef6; font: 15px/1.5 system-ui, sans-serif; }
  main { max-width: 92rem; margin: 0 auto; }
  h1 { font-size: 1.5rem; margin: 0 0 .25rem; }
  h2 { font-size: 1.125rem; margin: 2rem 0 .5rem; }
  p { margin: .25rem 0 .75rem; max-width: 70ch; }
  table { border-collapse: collapse; width: 100%; font-size: .875rem; }
  th, td { text-align: left; vertical-align: top; padding: .35rem .75rem .35rem 0; border-bottom: 1px solid #383b4b; }
  code { font: .85rem ui-monospace, monospace; }
  .chip { display: inline-block; width: .875rem; height: .875rem; margin-right: .4rem; border: 1px solid #6b7088; vertical-align: -2px; }
  .parts { display: flex; flex-wrap: wrap; gap: .4rem; margin: 0 0 .75rem; }
  .parts button { font: inherit; color: inherit; background: none; border: 1px solid #6b7088; border-radius: .5rem; padding: .3rem .7rem; cursor: pointer; }
  .parts button[aria-pressed="true"] { background: #eceef6; color: #0b0c12; }
  .two { display: grid; grid-template-columns: repeat(auto-fit, minmax(34rem, 1fr)); gap: 1rem; }
  .two h3 { font-size: .875rem; margin: 0 0 .35rem; }
  iframe { width: 100%; height: 100rem; border: 1px solid #6b7088; border-radius: .5rem; }
  .two.tables { grid-template-columns: repeat(auto-fit, minmax(20rem, 1fr)); }
</style>
</head>
<body>
<main>
<h1>Bottleship: the Default theme (v3)</h1>
<p>The theme called <code>standard</code> in the code. Its files are the truth: <code>themes/standard/theme.json</code>,
<code>colour.css</code> (dark, and every control) and <code>light.css</code> (the light side). The tables and the examples
below are read from them.</p>

<h2>Rules</h2>
<table>
  <thead><tr><th>Part</th><th>v3</th><th>Not (v2)</th></tr></thead>
  <tbody>
    <tr><td>Colour of a page</td><td>The colour of its own icon in the menu or the Settings list (<code>--here</code>): Proxy green, Cloudflare orange, Alerts pink. No part: teal.</td><td>One indigo for everything.</td></tr>
    <tr><td>Buttons</td><td>Small corners (<code>--radius-sm</code>), outlined in the page's colour, see-through. The main one leads by a tint. In light: black, or white with a black edge.</td><td>Pills; filled indigo, white or grey.</td></tr>
    <tr><td>Choosing one of a few</td><td>Outlined buttons side by side; the chosen one tinted, edge in full colour (black in light). The radio stays, unseen, for keys and screen readers. A list whose answers carry an explanation stays a list, with small dots.</td><td>Big round circles.</td></tr>
    <tr><td>Ticks and small dots</td><td>1.125rem, the page's colour.</td><td>Browser grey, or larger.</td></tr>
    <tr><td>Fields</td><td>Edge in the page's colour, never fainter than 3:1.</td><td>A grey edge.</td></tr>
    <tr><td>Links</td><td>The page's colour towards the text colour. In light: black, underlined in running text.</td><td>Lavender.</td></tr>
    <tr><td>Tags and badges</td><td>Small corners, outlined.</td><td>Grey or white pills.</td></tr>
    <tr><td>Good and up</td><td>Green. Always with a word or a shape too.</td><td>Blue.</td></tr>
    <tr><td>Focus</td><td>A band in the page's colour with a dark edge. More contrast keeps its own.</td><td>Lavender.</td></tr>
    <tr><td>App pictures</td><td>As their designers made them.</td><td>Tinted or grey.</td></tr>
    <tr><td>Light side</td><td>Black words, icons and lines; the colour is in the backgrounds; white cards.</td><td>A grey page with indigo.</td></tr>
  </tbody>
</table>

<h2>Colour of the part you are in</h2>
<p>Press a part to see the examples in its colour.</p>
<div class="parts" id="parts"></div>

<h2>Every control, dark and light</h2>
<div class="two">
  <section><h3>Dark</h3><iframe id="dark" title="Controls, dark"></iframe></section>
  <section><h3>Light</h3><iframe id="light" title="Controls, light"></iframe></section>
</div>

<h2>Colours</h2>
<p>From <code>theme.json</code>. <code>light.css</code> paints over most of the light set on the app's own pages: the second
pair of tables shows what each frame above really uses.</p>
<div class="two tables" id="palettes"></div>
<div class="two tables" id="used"></div>
</main>

<script type="application/json" id="theme-json">
@@THEME_JSON@@
</script>
<script type="text/css" id="colour-css">
@@COLOUR_CSS@@
</script>
<script type="text/css" id="light-css">
@@LIGHT_CSS@@
</script>
<script>
"use strict";
const text = (id) => document.getElementById(id).textContent;
const theme = JSON.parse(text("theme-json"));
const vars = (set) => Object.entries(set).map(([name, value]) => `--${name}: ${value};`).join(" ");
const variables =
  `:root { color-scheme: light dark; ${vars(theme.light)} --on-dark: 0; --font-body: "Bottleship geist", system-ui, sans-serif; --font-display: var(--font-body); --corner-radius: 0.875rem; --corner-radius-sm: 0.5rem; --corner-pill: 999px; }
   :root[data-mode="light"] { color-scheme: light; ${vars(theme.light)} --on-dark: 0; }
   :root[data-mode="dark"] { color-scheme: dark; ${vars(theme.dark)} --on-dark: 1; }`;
const face = [400, 700].map((w) => `@font-face { font-family: "Bottleship geist"; src: url(../static/fonts/geist-${w === 400 ? "regular" : "bold"}.woff2) format("woff2"); font-weight: ${w}; }`).join("");
// The app writes light.css with LIGHT replaced by the selector of a light page.
const lightSide = text("light-css").replace(/\bLIGHT\b/g, ':root:root:root[data-mode="light"]:not(.a11y-contrast)');
const sheet = (face + variables + text("colour-css") + lightSide).replace(/url\(\/static\//g, "url(../static/");

// [part, icon, --here, --here-2]
const PARTS = [
  ["Dashboards", "layout-dashboard", "dash-violet", "dash-violet"], ["Hosts, Proxy", "server", "lit-orange", "lit-pink"],
  ["Containers, App access", "box", "lit-green", "lit-teal"], ["Network, Cloudflare", "network", "lit-sky", "lit-teal"],
  ["Status checks", "activity", "lit-red", "lit-orange"], ["Activity, Sign-in", "history", "lit-amber", "lit-orange"],
  ["Settings, and no part", "settings", "lit-teal", "lit-sky"], ["Users", "users", "lit-violet", "lit-violet"],
  ["Appearance, Alerts, Email, Invites", "palette", "lit-pink", "lit-pink"], ["Search engines, Reports, Access tokens", "search", "lit-blue", "lit-blue"],
  ["Apps, Menubar, Import, Tables", "layout-grid", "lit-lime", "lit-lime"],
  ["Plugins", "wrench", "lit-slate", "lit-slate"],
];
const icon = (name) => `<svg class="icon" aria-hidden="true"><use href="../static/icons/ui.svg#${name}"></use></svg>`;
const radios = (name, words) => words.map((w, i) => `<div class="choice"><input type="radio" id="${name}${i}" name="${name}" ${i === 0 ? "checked" : ""}><label for="${name}${i}">${w}</label></div>`).join("");

const SAMPLE = `<main id="main">
<header class="page-head"><h1>A settings page</h1><p class="lead">What the page is for, in one or two sentences.</p></header>
<section class="card part"><h2>Buttons</h2>
  <p><button class="button">Save branding</button> <button class="button button-secondary">Check now</button> <button class="button button-danger">Delete site</button> <button class="button" disabled>Switched off</button></p>
  <p><button class="bell-read">Mark read</button> <button class="how-button" type="button">i</button></p>
</section>
<section class="card part"><h2>Choosing one of a few</h2>
  <form><fieldset class="field"><legend class="label">How it is shown</legend><div class="choices">${radios("shown", ["List", "Cards", "Table"])}</div></fieldset>
  <fieldset class="field"><legend class="label">With explanations: a list, small dots</legend><div class="choices">
    <div class="choice"><input type="radio" id="m0" name="m" checked><div><label for="m0">Tunnel</label><p class="hint">Nothing on your router has to open.</p></div></div>
    <div class="choice"><input type="radio" id="m1" name="m"><div><label for="m1">Direct</label><p class="hint">Your router sends visitors to this server.</p></div></div>
  </div></fieldset></form>
  <p class="label">A short row of values</p>
  <div class="pick" role="radiogroup"><input type="radio" id="k0" name="k" checked><label for="k0">7 days</label><input type="radio" id="k1" name="k"><label for="k1">30 days</label><input type="radio" id="k2" name="k"><label for="k2">90 days</label></div>
  <p class="label">Ways of seeing one thing</p>
  <nav class="choice" aria-label="Sample"><ul><li><a href="#main" aria-current="true">All <span class="choice-count">12</span></a></li><li><a href="#main">Up</a></li><li><a href="#main">Down</a></li></ul></nav>
</section>
<section class="card part"><h2>Ticks</h2>
  <div class="choices"><div class="choice"><input type="checkbox" id="t0" checked><label for="t0">Ticked</label></div><div class="choice"><input type="checkbox" id="t1"><label for="t1">Not ticked</label></div><div class="choice"><input type="checkbox" id="t2" disabled><label for="t2">Switched off</label></div></div>
</section>
<section class="card part"><h2>Fields</h2>
  <label class="label" for="f0">Name</label><input class="text-input" id="f0" value="Media server">
  <label class="label" for="f1">Who can see it</label><select id="f1"><option>Admins only</option></select>
  <label class="label" for="f2">Message</label><textarea class="text-input" id="f2" rows="2">Shown to anyone signing in.</textarea>
</section>
<section class="card part"><h2>Links, tags and state</h2>
  <p>The apps a dashboard can show are in <a href="#main">Apps, On dashboards</a>.</p>
  <p><span class="status-light status-up">&#9679; Up</span> <span class="status-light status-down">&#9670; Down</span> <span class="status-light status-unknown">Not checked</span> <span class="local-badge">Home network only</span> <span class="tab-count">15</span></p>
</section>
</main>`;

const frames = ["dark", "light"].map((mode) => {
  const frame = document.getElementById(mode);
  // The order of the app: the theme's sheet, then bottleship.css.
  frame.srcdoc = `<!doctype html><html lang="en" data-mode="${mode}"><head><meta charset="utf-8"><style>${sheet}</style><link rel="stylesheet" href="../static/bottleship.css"></head><body class="in-settings">${SAMPLE}</body></html>`;
  return new Promise((done) => frame.addEventListener("load", () => done([mode, frame]), { once: true }));
});

const parts = document.getElementById("parts");
let chosen = 6;
function paint(loaded) {
  const [, icon_, here, here2] = PARTS[chosen];
  for (const [, frame] of loaded) {
    const body = frame.contentDocument.body;
    body.style.setProperty("--here", `var(--${here})`);
    body.style.setProperty("--here-2", `var(--${here2})`);
  }
  [...parts.children].forEach((b, i) => b.setAttribute("aria-pressed", String(i === chosen)));
}
const row = (name, value) => `<tr><td><code>--${name}</code></td><td><span class="chip" style="background:${value}"></span><code>${value}</code></td></tr>`;
const table = (title, rows) => `<section><h3>${title}</h3><table><tbody>${rows}</tbody></table></section>`;
document.getElementById("palettes").innerHTML = ["dark", "light"].map((mode) =>
  table(`theme.json, ${mode}`, Object.entries(theme[mode]).map(([n, v]) => row(n, v)).join(""))).join("");

Promise.all(frames).then((loaded) => {
  PARTS.forEach(([name, symbol], i) => {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = name;
    button.addEventListener("click", () => { chosen = i; paint(loaded); });
    parts.append(button);
  });
  paint(loaded);
  const names = ["text", "muted", "background", "surface", "border", "link", "done", "problem", "important",
    "lit-violet", "dash-violet", "lit-sky", "lit-teal", "lit-green", "lit-lime", "lit-amber", "lit-orange", "lit-red", "lit-pink", "lit-blue", "lit-slate", "radius", "radius-sm"];
  document.getElementById("used").innerHTML = loaded.map(([mode, frame]) => {
    const style = frame.contentWindow.getComputedStyle(frame.contentDocument.body);
    return table(`In use, ${mode}`, names.map((n) => row(n, style.getPropertyValue(`--${n}`).trim())).join(""));
  }).join("");
  for (const [, frame] of loaded) frame.style.height = `${frame.contentDocument.body.scrollHeight + 24}px`;
});
</script>
</body>
</html>
"""


def main():
    page = PAGE
    for mark, name in (("@@THEME_JSON@@", "theme.json"), ("@@COLOUR_CSS@@", "colour.css"), ("@@LIGHT_CSS@@", "light.css")):
        page = page.replace(mark, carried(name))
    OUT.write_text(page, encoding="utf-8")
    print(f"wrote {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
