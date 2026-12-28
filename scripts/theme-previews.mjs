// Photographs a filled dashboard in every built-in theme, colour set and mode
// (#469). Run through scripts/theme-previews.sh, which starts the throwaway
// server this talks to and turns the pictures into WebP.
//
// Arguments: <address> <database> <icons database> <out folder>. Needs
// Playwright (the `playwright` package, found through NODE_PATH) and a
// Chromium (CHROMIUM, default /usr/bin/chromium).
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";

// Through require, so NODE_PATH can point at an installed Playwright.
const { chromium } = createRequire(import.meta.url)("playwright");

const [address, database, icons, out] = process.argv.slice(2);
const themes = join(import.meta.dirname, "..", "themes");
const demo = join(import.meta.dirname, "theme-previews-demo.py");
// The account in the header. The same word as PERSON in the demo script.
const person = "Sam";
const password = "a sample password for pictures";

// What to photograph: the same names as src/theme/previews.rs `wanted`.
const shots = [];
for (const key of readdirSync(themes).sort()) {
  const manifest = join(themes, key, "theme.json");
  if (!existsSync(manifest) || key === "high-contrast") continue;
  const theme = JSON.parse(readFileSync(manifest, "utf8"));
  const setsFile = join(themes, key, "sets.json");
  // Pirate has a scene but no sets: a light and a dark side, like Default.
  const sets = existsSync(setsFile) ? JSON.parse(readFileSync(setsFile, "utf8")).sets : [];
  if (sets.length) {
    for (const set of sets) {
      shots.push({ key, set: set.key, name: set.key, mode: set.mode || "light" });
      if (set.dark) shots.push({ key, set: set.key, name: `${set.key}-dark`, mode: "dark" });
    }
  } else {
    shots.push({ key, set: null, name: "light", mode: "light" });
    if (theme.dark) shots.push({ key, set: null, name: "dark", mode: "dark" });
  }
}

// The invented data, fresh before each picture, so its checks are recent.
const fill = (shot) =>
  execFileSync("python3", ["-I", demo, "fill", database, icons, shot.key, shot.set ?? ""], {
    stdio: "inherit",
  });

// Posters for the invented films and series, by how their rows begin.
const posters = [
  ["The Long", "#f6b26b", "#6a994e", "THE LONG", "ORCHARD",
    '<circle cx="70" cy="60" r="22" fill="#fff3c4"/><path d="M0 130q35-30 70 0t70 0v80H0z" fill="#386641"/><circle cx="35" cy="122" r="16" fill="#a7c957"/><circle cx="100" cy="116" r="20" fill="#a7c957"/>'],
  ["Station", "#0b1026", "#3a506b", "STATION", "NINE",
    '<circle cx="70" cy="85" r="34" fill="none" stroke="#5bc0be" stroke-width="7"/><path d="M36 85h68M70 51v68" stroke="#5bc0be" stroke-width="4"/>'],
  ["Paper", "#2b2d42", "#8d99ae", "PAPER", "MOONS",
    '<circle cx="50" cy="70" r="26" fill="#edf2f4"/><circle cx="92" cy="98" r="16" fill="#ef233c"/>'],
  ["The Light", "#023047", "#219ebc", "LIGHTHOUSE", "KEEPERS",
    '<path d="M58 150l6-80h12l6 80z" fill="#fff"/><path d="M76 66l64-24v44z" fill="#ffb703" opacity=".8"/><rect x="62" y="58" width="16" height="14" fill="#fb8500"/>'],
  ["Copper", "#7f2704", "#fd8d3c", "COPPER", "SKY",
    '<circle cx="70" cy="100" r="36" fill="#ffd8a8"/><path d="M0 130l40-34 30 26 34-40 36 48v80H0z" fill="#4a1500"/>'],
  ["Bread", "#5e548e", "#e0b1cb", "BREAD &amp;", "THUNDER",
    '<path d="M78 40L50 92h20l-10 44 36-58H74z" fill="#ffe066"/>'],
  ["Night", "#10002b", "#5a189a", "NIGHT", "FERRY",
    '<path d="M20 110h100l-16 26H36z" fill="#e0aaff"/><rect x="48" y="90" width="44" height="20" fill="#c77dff"/><circle cx="106" cy="44" r="12" fill="#fff"/>'],
];

function poster(row) {
  const found = posters.find(([start]) => row.trim().startsWith(start)) || posters[2];
  const [, top, bottom, first, second, art] = found;
  return `<svg xmlns="http://www.w3.org/2000/svg" width="280" height="420" viewBox="0 0 140 210"><defs><linearGradient id="g" x2="0" y2="1"><stop stop-color="${top}"/><stop offset="1" stop-color="${bottom}"/></linearGradient></defs><path fill="url(#g)" d="M0 0h140v210H0z"/>${art}<path d="M0 158h140v52H0z" fill="#000" opacity=".45"/><g fill="#fff" font-family="DejaVu Sans" font-weight="700" font-size="17" text-anchor="middle"><text x="70" y="180">${first}</text><text x="70" y="200">${second}</text></g></svg>`;
}

const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium",
});

// A fresh Bottleship asks for its first account before anything else, and
// signs it in. The sign-in is kept for every picture.
async function signIn() {
  const context = await browser.newContext();
  const page = await context.newPage();
  await page.goto(`${address}/setup`);
  await page.fill('input[name="setup_code"]', "PREVIEW-SETUP-CODE-0000");
  await page.fill('input[name="username"]', person);
  await page.fill('input[name="password"]', password);
  await page.fill('input[name="password_again"]', password);
  await page.locator('input[name="username"]').evaluate((input) => input.form.requestSubmit());
  await page.waitForURL((url) => url.pathname !== "/setup");
  await page.goto(`${address}/account`, { waitUntil: "networkidle" });
  if (new URL(page.url()).pathname === "/login") {
    await page.fill('input[name="username"]', person);
    await page.fill('input[name="password"]', password);
    await page.press('input[name="password"]', "Enter");
    await page.waitForURL((url) => url.pathname !== "/login");
  }
  if ((await page.locator(".bell-menu").count()) === 0) {
    throw new Error(`not signed in: ${page.url()}`);
  }
  const state = await context.storageState();
  await context.close();
  return state;
}

async function photograph(shot, signedIn) {
  const name = `${shot.key}/${shot.name}`;
  fill(shot);
  const context = await browser.newContext({
    viewport: { width: 1500, height: 900 },
    deviceScaleFactor: 1,
    colorScheme: shot.mode,
    reducedMotion: "reduce",
    storageState: signedIn,
  });
  const page = await context.newPage();
  // Which row each picture's key belongs to, learnt on the first load.
  const rows = new Map();
  await page.route("**/dashboard/line-picture**", (route) => {
    const key = new URL(route.request().url()).searchParams.get("p");
    return route.fulfill({ contentType: "image/svg+xml", body: poster(rows.get(key) || "") });
  });
  await page.goto(`${address}/dashboard?id=1`, { waitUntil: "load" });
  const found = await page.evaluate(() =>
    [...document.querySelectorAll('img[src*="line-picture"]')].map((picture) => [
      new URL(picture.src).searchParams.get("p"),
      picture.closest("li")?.innerText || "",
    ]),
  );
  for (const [key, row] of found) rows.set(key, row);
  await page.reload({ waitUntil: "networkidle" });
  // Bottleship may try a connected app meanwhile, and then an item asks for
  // its key: write the data again.
  const asksForKey = () => page.evaluate(() => /needs its/.test(document.body.innerText));
  for (let tries = 0; tries < 3 && (await asksForKey()); tries++) {
    fill(shot);
    await page.reload({ waitUntil: "networkidle" });
  }
  if (await asksForKey()) throw new Error(`${name}: an item asks for a key`);
  const items = await page.locator(".board-grid > .tile").count();
  if (items < 20) throw new Error(`${name}: only ${items} items on the dashboard`);
  if ((await page.locator("#whats-new").count()) > 0) {
    throw new Error(`${name}: the What's new window is open`);
  }
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(500);
  mkdirSync(join(out, shot.key), { recursive: true });
  await page.screenshot({ path: join(out, shot.key, `${shot.name}.png`), animations: "disabled" });
  await context.close();
  console.log(name);
}

try {
  const signedIn = await signIn();
  for (const shot of shots) await photograph(shot, signedIn);
} finally {
  await browser.close();
}
