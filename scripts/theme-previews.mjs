// Photographs Bottleship's sign-in screen in every built-in theme, colour
// set and mode (#469). Run through scripts/theme-previews.sh, which starts
// the throwaway server this talks to and turns the pictures into WebP.
//
// Arguments: <address> <database> <out folder>. Needs Playwright (the
// `playwright` package, found through NODE_PATH) and a Chromium
// (CHROMIUM, default /usr/bin/chromium).
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";

// Through require, so NODE_PATH can point at an installed Playwright.
const { chromium } = createRequire(import.meta.url)("playwright");

const [address, database, out] = process.argv.slice(2);
const themes = join(import.meta.dirname, "..", "themes");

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

const sql = (text) => execFileSync("sqlite3", [database, text]);
const quoted = (text) => (text === null ? "NULL" : `'${text.replaceAll("'", "''")}'`);

const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium",
});
// A fresh Bottleship asks for its first account before anything else.
{
  const page = await browser.newPage();
  await page.goto(`${address}/setup`);
  await page.fill('input[name="setup_code"]', "PREVIEW-SETUP-CODE-0000");
  await page.fill('input[name="username"]', "Sample");
  await page.fill('input[name="password"]', "a sample password for pictures");
  await page.fill('input[name="password_again"]', "a sample password for pictures");
  await page.locator('input[name="username"]').evaluate((input) => input.form.requestSubmit());
  await page.waitForLoadState("networkidle");
  await page.close();
}
for (const shot of shots) {
  sql(
    `UPDATE site_looks SET theme = ${quoted(shot.key)}, colour_set = ${quoted(shot.set)} WHERE id = 1;`,
  );
  const context = await browser.newContext({
    viewport: { width: 1000, height: 600 },
    deviceScaleFactor: 1,
    colorScheme: shot.mode,
    reducedMotion: "reduce",
  });
  const page = await context.newPage();
  await page.goto(`${address}/login`, { waitUntil: "networkidle" });
  await page.evaluate(() => document.fonts.ready);
  const file = join(out, shot.key, `${shot.name}.png`);
  execFileSync("mkdir", ["-p", join(out, shot.key)]);
  await page.screenshot({ path: file, animations: "disabled" });
  await context.close();
  console.log(`${shot.key}/${shot.name}`);
}
await browser.close();
