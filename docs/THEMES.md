# How Bottleship looks

Everything about how Bottleship's own pages look is on **Settings → Appearance**. It changes every
Bottleship page at once, for everyone: the sign-in screen, Home, dashboards and Settings. Subdomains
keep their own look.

There are three ways to change it, from least to most work:

1. **A ready-made theme**: pick one and, if you like, an accent, a font, corners and how pages move ([Make it yours](#make-it-yours-without-css)).
2. **The theme template**: Default's layout with your own colours and pictures, made in the browser
   ([Make your own theme](#make-your-own-theme-the-theme-template)).
3. **Your own CSS or HTML**: full control. CSS changes Bottleship's own pages ([Your own CSS](#your-own-css));
   HTML of your own is for a page you add ([AI-PAGES.md](AI-PAGES.md)).

## Make it yours, without CSS

On the Appearance page, choose:

| Choice | What it does |
|---|---|
| **Theme** | The colours. Built in: **Default** (near-black, or for anyone who picks light or whose device is set to light, black words and icons on colour: the menu and the top are a solid band of the colour of the part you are in, cards are white with a filled title bar, and an app's tile is its own colour; dark is near-black and lit by colour: each app lights its own tile with its picture as its makers drew it, each kind of dashboard item and every page icon has its own colour, and Dashboards, Hosts, Network, Status and Settings each have a light of their own at the top of the page; the top of a dashboard says how its apps are and which were down in the last 24 hours, unless the board's settings turn that off; with icons on one colour Default keeps its earlier, quieter look, and with high contrast the light and the fades go; pages come in out of a soft blur and their items rise in one after another, except with Less motion or on a device set to reduce motion). Themes you add (below) appear here too. |
| **Accent colour** | Optional: pick a ready-made colour, use the colour picker, or write one like `#1a4fbf`. Links, buttons and "important" notices use it. Bottleship tells you as you type whether it can be read on the theme ("Readable." or "Too faint"), and refuses a colour that can't, suggesting the nearest one that can. On a theme with a light and a dark side, a colour that reads on either side is taken, and on the other side Bottleship picks a readable shade of it by itself. |
| **Font** | The theme's own, your device's usual font, or one of the fonts that come with Bottleship: **Atkinson Hyperlegible** (made to be easy to read), **Literata** (like a book), **Nunito** (rounded), **Geist** (plain, the Default theme's own) and **OpenDyslexic** (heavier at the bottom, for readers with dyslexia). |
| **Corners** | The theme's own, square, small, or round (Default is round). |
| **Motion** | How pages move: the theme's own, none, or **Sharpen**, **Glide**, **Drift**, **Bounce**, **Fade**, **Sweep**, **Iris**, **Turn**, **Tide**, **Warp**, **Glitch**, **Stamp**, **Melt**, **Downpour**, **Crumble**, **Pixelate** or **Dissolve**. Page to page needs Chrome, Edge or Safari. Nothing moves for a device that asks for less motion or with **Less motion** under [How Bottleship looks for me](#each-persons-own-look). |
| **Background picture** | Optional, PNG, JPEG or WebP, up to 4 MB. Shown behind the sign-in screen and pages open to everyone, with the words on a plain box so they stay readable. Never on the pages people use once signed in, and not for people who turned on high contrast. |
| **Top bar: pages and subdomains** | Default only, on the strip under the top bar (the one a person turns on from their account page). **A letter and the name** (the default), **a letter** (the name slides out on hover or focus) or **the name only**. An item with no picture of its own gets its first letter on a colour. When the names do not fit, long ones are shortened, then the last items go under **More**; the page you are on always stays in the strip. With a letter and the name, fewer than four names left means letters only. Without JavaScript the strip is drawn as before: six items, then More. |

Your logo and site name are on the **Branding** tab of **Settings → Appearance**.

### The pictures of each theme

Default on the Appearance page shows real screenshots of Bottleship in it, a light and a dark one. The theme in use is named and shown
large above the list, in your light or dark. Uploaded theme packages show their own `preview.png` or `preview.webp`, or a small
drawing in their colours.

The screenshots live in `themes/<theme>/previews/` and are made by a script, never by hand. After
changing a theme's colours or fonts, take them again on a computer with Chromium:

```sh
cargo build && scripts/theme-previews.sh
```

It needs Chromium, Node with the `playwright` package on `NODE_PATH`, Python 3 with Pillow, and the
internet: the app icons are fetched from the icon library, at the version Bottleship pins. Without
the internet, give a database that has them in an `icons` table (`slug`, `content_type`, `data`),
such as a Bottleship database where they were picked: `ICONS_DB=<path>`.

It starts a throwaway Bottleship on port 8599, makes its first account, fills a dashboard with
invented apps and data (`scripts/theme-previews-demo.py`) and photographs it at 1500x900 in each
mode with motion off. The pictures are kept at 1000x600 as small WebP files (48 KB each and 3 MB
in all at most), and the list Bottleship builds them in from is written (`src/theme/previews_list.rs`).
The script says which picture needed a quality under 50, or was too large and kept the old one. A test
fails when a theme has no picture or the pictures grow past that size, so CI catches a forgotten one.

The data counts from the day and time the script runs, so the calendar and the clock differ from
one run to the next. The downloadable themes show the same dashboard: change the data for them too.

### Apply, and Undo

**Apply** makes your choices the live look at once, for everyone, the sign-in screen included.
There is no preview step (2026-11-20): the built-in themes are known to work, and an accent
colour that can't be read is refused before anything changes, with a readable one suggested.

After an Apply, the Appearance page shows **Undo**. It puts back the look from before the last Apply,
picture and all. Undo goes back one step only; a second Undo has nothing to go back to.

If a look ever hides the Appearance page's own buttons (for example custom CSS), use the way out below.

## Make your own theme (the Theme Template)

**Settings → Appearance → Theme Template** makes a theme in the browser. It always has Default's
layout, menu and shapes; the colours, font, corners and pictures are yours.

1. Under **Make a theme**, give it a name and pick the theme to start from.
2. Pick three colours for the light side and three for the dark side: the background, the boxes and
   bars, and the accent (links and buttons). Bottleship works out the other ten, readable, and the
   sample beside the form changes as you pick. An accent too faint to read becomes the nearest shade
   that can be read, and the page says so.
3. Optional: the font, the corners, and a picture for each side.
4. **Save** keeps it; only admins see it. **Apply: everyone sees it** puts it on the site, and **Undo**
   on the Theme tab goes back to the look before.

**Every colour** holds all thirteen colours of each side, for setting them one by one. A colour that
can't be read is refused, with the nearest one that can.

**Pictures** are PNG, JPEG or WebP, up to 4 MB each. Bottleship draws each one again, which
removes hidden details such as where it was taken, and keeps the result itself; nothing is
loaded from another site. A picture shows on the sign-in screen and pages open to everyone, and
also behind pages for people who are signed in, if you tick that. It is dimmed as much as its
brightest and darkest parts need for the words to be readable; the slider can dim it more. People with high
contrast turned on never see it.

A site can have 10 themes of its own. **Make a copy** starts another from one you have.
**Save as a file** gives a theme package (below), and **Open a theme file** takes one, so you can share
themes or move them to another Bottleship. A font inside a package is left out. A package with a
dark picture needs Bottleship 0.0.5 or newer. Deleting the theme everyone sees puts the site back
on Default.

### Make a theme with AI

On the Theme Template tab, open **Make a theme with AI**, copy the text and give it to any AI chat or
coding assistant, a local one too. Paste its answer under **Open a theme file**. Bottleship checks it like any
theme and says which colour can't be read, so you can tell the AI. Bottleship itself never contacts
an AI. These are the rules it is given, word for word:

# Rules for a Bottleship theme

A Bottleship theme is one JSON file with colours, a font and a corner style. It has no CSS: the
layout, the menu and the shapes are always those of Bottleship's Default theme.

1. Answer with one JSON object and nothing else, with exactly these fields:

```json
{
  "format": 1,
  "key": "lagoon",
  "name": "Lagoon",
  "description": "Bright blue and teal, with rounder corners.",
  "light": {
    "text": "#14161c", "muted": "#535a68", "background": "#f4f5f9", "surface": "#ffffff",
    "border": "#7d8494", "link": "#0b5c8a", "focus": "#ffbf47", "focus-outline": "#0b0c0c",
    "problem": "#b42318", "done": "#17703a", "important": "#0b5c8a",
    "button": "#0b5c8a", "button-text": "#ffffff"
  },
  "dark": {
    "text": "#e8ecf4", "muted": "#aab3c5", "background": "#0b141c", "surface": "#13212c",
    "border": "#67788a", "link": "#7cc7ee", "focus": "#ffbf47", "focus-outline": "#ffffff",
    "problem": "#ff9a8d", "done": "#7fd69b", "important": "#7cc7ee",
    "button": "#7cc7ee", "button-text": "#0b141c"
  },
  "font": "system",
  "corners": "round"
}
```

2. `light` is for light screens and `dark` for dark ones. Each has all thirteen colours, written as
   `#` and six lower-case letters or digits: no names, no short forms, no transparency.
3. What each colour is for: `text` words, `muted` quieter words, `background` behind the page,
   `surface` boxes, the top bar and the menu, `border` edges of boxes and fields, `link` links,
   `focus` the band behind a link reached with the keyboard, `focus-outline` the line around it,
   `problem` errors, `done` success, `important` things to notice, `button` and `button-text` main
   buttons.
4. Every word must be readable. Work out the WCAG contrast of these pairs, in both sets, and change
   the colours until each one passes. Bottleship refuses the file otherwise.
   - `text`, `muted`, `link`, `problem`, `done` and `important` on `background`: 4.5 to 1.
   - The same six on `surface`: 4.5 to 1.
   - `button-text` on `button`: 4.5 to 1.
   - `border` on `background` and on `surface`: 3 to 1.
   - `focus` or `focus-outline`, one of the two, on `background`: 3 to 1.
   - Almost black (`#0b0c0c`) on `focus`: 4.5 to 1, so `focus` is a bright colour in both sets.
5. Keep `background` and `surface` close to each other, and `problem` and `done` easy to tell apart
   without relying on red and green alone.
6. `font` is one of `system`, `atkinson`, `literata`, `nunito`, `geist` or `opendyslexic`.
   `corners` is one of `square`, `small` or `round`.
   `motion` may be left out (pages change at once), or be one of `none`, `sharpen`, `glide`,
   `drift`, `bounce`, `fade`, `sweep`, `iris`, `turn`, `tide`, `warp`, `glitch`, `stamp`, `melt`,
   `downpour`, `crumble`, `pixelate` or `dissolve`.
7. `key` is 1 to 32 characters: `a` to `z`, `0` to `9` and hyphens. `name` is up to 40 characters
   and `description` up to 200, in the language I write to you in.
8. Add no other fields. There is no place for CSS, pictures or addresses of other sites. I add a
   background picture afterwards in Bottleship, one for light and one for dark: PNG, JPEG or WebP,
   up to 4 MB each.

## Add a theme (theme packages)

A theme package is a `.zip` file you can share. Since step 27 themes are added as **plugins**: add
a package on **Settings → Plugins** (see [PLUGINS.md](PLUGINS.md)), which reads it as a plugin with
that one theme. It then appears in the Appearance page's theme list to apply. A plugin can also
bring several themes, each in its own `themes/<key>/` folder holding the same files as below.

A package holds only these files (anything else is refused, so a mistake is noticed):

| File | |
|---|---|
| `theme.json` | Required: the colours, font and corners (below) |
| `preview.png` or `preview.webp` | Optional, up to 1 MB: shown in the list |
| `font.woff2` | Optional, up to 512 KB, a WOFF2 font; only with `"font": "own"` |
| `background.png`, `.jpg` or `.webp` | Optional, up to 4 MB |
| `background-dark.png`, `.jpg` or `.webp` | Optional, up to 4 MB: the dark side's own picture (0.0.5 and newer) |

The whole package may be up to 10 MB, with at most 8 files. There is never CSS in a package.
Background pictures are drawn again when a package is added, which removes hidden details such as
where they were taken, and dimmed as much as the words on them need.

```json
{
  "format": 1,
  "key": "lagoon",
  "name": "Lagoon",
  "description": "Bright blue and teal, with rounder corners.",
  "light": {
    "text": "#14161c", "muted": "#535a68", "background": "#f4f5f9", "surface": "#ffffff",
    "border": "#7d8494", "link": "#0b5c8a", "focus": "#ffbf47", "focus-outline": "#0b0c0c",
    "problem": "#b42318", "done": "#17703a", "important": "#0b5c8a",
    "button": "#0b5c8a", "button-text": "#ffffff"
  },
  "dark": { "...": "optional: the same names for dark screens" },
  "font": "system",
  "corners": "round"
}
```

- `key`: 1 to 32 characters, `a` to `z`, `0` to `9` and hyphens. It can't be a built-in theme's.
  Adding a package whose key is already installed replaces it (the Plugins page says so first).
- `name` up to 40 characters, `description` up to 200.
- Every colour is written exactly as `#` and six lower-case letters or digits. All thirteen names
  are required in each set; unknown fields are refused.
- `font`: `system`, `atkinson`, `literata`, `nunito`, `geist`, `opendyslexic`, or `own` (with a `font.woff2`).
- `corners`: `square`, `small` or `round`.
- With a `dark` set, each person's light/dark button switches between the two.

The built-in themes are written the same way, in `themes/<key>/theme.json` in Bottleship's code.

### Full themes (0.0.6)

A theme such as Gothic also has its own CSS, pictures and fonts. That doesn't fit in the package
above, and a file you add by hand still can't hold CSS. A **full theme package** can. It is made for
the signed list of downloads, on Settings → Appearance, under **Get more themes**. The list is at
`bottleship.tech`, and the key that checks it is built in. To use a list of your own instead, set both
`BOTTLESHIP_THEMES_URL` (an `https://` address) and `BOTTLESHIP_THEMES_KEY` (its public key).
With only one of the two set, the tab is not shown, no site is asked, and the log says so at start.

Only Bottleship asks that site, and only when an admin opens Settings → Appearance (any of its tabs) or
presses a button under **Get more themes**; visitors' browsers never do. Each opening asks again (not more
than once every few seconds), so a new theme shows without a Bottleship update. If the site can't be
reached, or its list is refused, **Get more themes** says so and shows the list from before; when a list is
kept and the site is slow to answer, the tab shows that list after 2 seconds. Getting a
theme changes nothing until you apply it. Updating one is different: every site that uses it shows the new
version at once. Removing it puts every site that uses it back on Default.

| File | |
|---|---|
| `theme.json` | As above |
| `about.json` | `format` (1), `version`, `artist`, `licence` (its short name) and `needs` (the oldest Bottleship it works with) |
| `LICENSE.txt` | The theme's licence in full |
| `licences/<name>.txt` | Licences of parts made by others, such as fonts |
| `scene.json` | `format` (1), the font lists for headings (`display`) and words (`body`) under `light`, and the `fonts` |
| `scene.css` | The theme's CSS, up to 256 KB |
| `dark.css` | The dark side, for a theme with a light and a dark side instead of colour sets |
| `sets.json` | The colour sets. None may be called `dashboard`, `dashboard-light` or `dashboard-dark` |
| `art/<name>.svg`, `art/<name>.webp` | Pictures, up to 64 KB for an SVG and 512 KB for a WebP |
| `fonts/<name>.woff2` | Up to 512 KB each |
| `previews/<set>.webp` | One picture for each colour set (or `light.webp` and `dark.webp`) |
| `previews/dashboard.webp` | Optional: a dashboard in the theme, with made-up apps (or `dashboard-light.webp` and `dashboard-dark.webp`) |

The zip may be up to 10 MB and unpack to 16 MB, with at most 160 files. Names are lower-case letters,
digits and hyphens. A full theme holds no programs: no scripts and no HTML. Its CSS names only its own
pictures, as `url(art/<name>)`, and nothing on another site. Its SVG pictures hold only drawing: no
scripts, styles, text, links or animation.

To check one, on a computer with Bottleship:

```sh
bottleship theme-check my-theme.zip
```

It lists everything that is wrong, and changes nothing. It ends with 0 for a good package and 1 for a
refused one; `--json` gives the same answer to another program.

### A list of your own

The address in `BOTTLESHIP_THEMES_URL` is a folder on an `https://` site. It holds `themes.json`, its
signature `themes.json.sig`, and every file the list names, side by side.

```json
{ "format": 1, "serial": 1, "made": "2026-12-25", "themes": [{
  "key": "harbour-lights", "name": "Harbour Lights", "description": "Lamps.", "artist": "Robin",
  "versions": [{
    "version": "1.0.0", "needs": "0.0.6", "published": "2026-12-25",
    "file": "harbour-lights-1.0.0.zip", "bytes": 12345, "sha256": "…",
    "licence": "CC BY 4.0",
    "licence_file": { "file": "harbour-lights-1.0.0.txt", "bytes": 345, "sha256": "…" },
    "previews": [{ "name": "Night", "file": "harbour-lights-night.webp", "bytes": 4567, "sha256": "…" }]
  }]
}] }
```

- No other fields are accepted. `bytes` and `sha256` (in lower case) are those of the file.
- `serial` goes up with every list you publish. Bottleship refuses a lower one than it has seen.
- A theme's `key`, `artist`, `version`, `needs` and `licence` must be the same as in its package.
- A published file keeps its contents: a change is a new version.
- The list may be 1 MB, a licence 64 KB and a picture (WebP) 256 KB. A theme may have 50 versions,
  and a version 40 pictures.

Make a key once, keep it off the web server, and sign the list each time you change it:

```sh
openssl genpkey -algorithm ed25519 -aes-256-cbc -out theme-key.pem
openssl pkeyutl -sign -rawin -inkey theme-key.pem -in themes.json -out themes.json.sig
openssl pkey -in theme-key.pem -pubout -outform DER | tail -c 32 | base64 | tr '+/' '-_' | tr -d '='
```

The last line prints what goes in `BOTTLESHIP_THEMES_KEY`: URL-safe base64 with no `=` at the end.
In ordinary base64 Bottleship says the list isn't signed as it should be.

### Keep it readable

Bottleship refuses a theme whose colours are too faint, and says which pair failed ("Links on
boxes are 3.1 to 1; they need 4.5 to 1"):

- Words (`text`, `muted`, `link`, `problem`, `done`, `important`) on `background` **and**
  `surface`: at least **4.5 to 1**.
- `button-text` on `button`: at least 4.5 to 1.
- `border` on `background` and `surface`, and the focus band: at least 3 to 1.

Removing (or switching off) the plugin of a theme that's in use puts the site back on Default.

## Each person's own look

Everyone can set this for themselves under **How Bottleship looks for me**: admins in **Settings → General**,
members on their account page. An admin who is away from home while admin pages are kept to the
home network finds it on their account page too. They can turn on:

- **High contrast:** white and yellow on black, with no background picture. It wins over any
  theme.
- **Larger text:** a quarter bigger everywhere.
- **Less motion:** nothing slides or fades.

Below those are their colour set, for a theme that has several, and **Rows a page in lists**.

These only change what that person sees, on every device they sign in on. People who aren't
signed in get their device's own settings (more contrast, less motion) automatically.

## Your own CSS

For anything the Appearance page can't do, upload a CSS file at the bottom of the Appearance page. It comes
after Bottleship's own stylesheet, so it can change anything. Use the colour names above
(`var(--link)` and so on) so it keeps working with every theme. Bottleship's pages load files only
from Bottleship itself, so pictures and fonts from other sites won't appear, and a stylesheet
can't run scripts.

### Make custom CSS with AI

Under **Your own CSS** on the Appearance page, open **Make custom CSS with AI**, copy the text and give it to any AI.
It holds your site's colours and these rules, word for word. Save the answer as a `.css` file and upload it.

# Rules for custom CSS in Bottleship

Bottleship loads this stylesheet after its own, on every one of its pages, for everyone.

1. Answer with one CSS file and nothing else, at most 256 KB.
2. Load nothing from other sites: no `@import`, no `url(https://...)`, no `url(data:...)`,
   no web fonts. Bottleship blocks them all. Draw with gradients and borders instead.
3. Use the site's colours through their names, so the CSS works with every theme, light and dark:
   `--text`, `--muted`, `--background`, `--surface`, `--border`, `--link`, `--focus`,
   `--focus-outline`, `--problem`, `--done`, `--important`, `--button`, `--button-text`. To change a
   colour everywhere, a theme is the better way: ask me first if that is what I want.
4. Spacing is `--s1` (smallest) to `--s7` (largest), and corners are `--radius-sm` and `--radius`.
5. These parts of the page are safe to style:
   - `.site-header`: the bar at the top
   - `.sidebar`: the menu at the side
   - `.settings-menu`: the menu in Settings
   - `.page-head`: a page's title
   - `.card`: a box
   - `.button` and `.button-secondary`: buttons
   - `.notice`: a message at the top of a page
   - `.site-footer`: the bottom of the page
   Other names can change in any update. Ask me for the page's HTML rather than guessing one.
6. Never hide or cover anything people need: the menu, buttons, form fields, messages, or the
   outline around what the keyboard is on. Never use `display: none` on one of the parts above.
7. Words need a WCAG contrast of 4.5 to 1 with what is behind them.
8. Put movement inside `@media (prefers-reduced-motion: no-preference)`, and never make anything flash.
9. It must work on a phone 390 pixels wide. Use `rem`, not `px`, for the size of words.
10. Say in one line at the top, as a comment, what the file changes.

## If a look goes wrong

If a look ever hides the buttons you need:

- Open `/theme-off` on Bottleship's address (for example `http://bottleship.lan:8585/theme-off`).
  That browser goes back to plain Default, with no accent, font, corners, picture, custom CSS or
  plugin CSS (`/plugins-off` does the same).
  Nobody else is affected, and a person's own switches stay on. Fix the look, then switch it back
  on from the same page.
- Or run `bottleship theme reset` on the server (for example
  `docker exec <container> bottleship theme reset`). That goes back to Default for everyone,
  clears Undo and removes the custom CSS. Plugins stay installed; switch them off with
  `bottleship plugin off all`.
