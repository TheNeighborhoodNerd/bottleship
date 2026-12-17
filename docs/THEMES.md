# How Bottleship looks

Everything about how Bottleship's own pages look is on **Settings → Appearance**. It changes every
Bottleship page at once, for everyone: the sign-in screen, Home, dashboards and Settings. Subdomains
keep their own look.

## Make it yours, without CSS

On the Appearance page, choose:

| Choice | What it does |
|---|---|
| **Theme** | The colours. Built in: **Default** (dark, or light grey for anyone who picks light or whose device is set to light, never white; a colour for every app and menu item, made darker on light grey where needed), **Paper** and **Harbour** (light or dark, following each person's choice or their device), **Plain** (light or dark too, in eight colour sets: **Slate**, **Meadow**, **Blossom**, **Lavender**, **Ember**, **Tide**, **Sunshine** and **Cherry**; until 0.0.2 these were eight separate themes, and a site that used one moved to Plain with that set by itself), **Midnight** (always dark), and nine themes with a whole scene behind the page: **Gothic**, **Punk**, **Pirate**, **Cyberpunk**, **Rainbow Vomit**, **Pride**, **Disability Pride**, **Autistic Pride** and **Starship** (see below). Paper uses the Atkinson Hyperlegible typeface and Harbour Nunito. Themes you add (below) appear here too. |
| **Colours** | For Plain and the fun themes: which of the theme's colour sets everyone sees, unless they pick their own on their account page. Other themes ignore it. |
| **Accent colour** | Optional: pick a ready-made colour, use the colour picker, or write one like `#1a4fbf`. Links, buttons and "important" notices use it. Bottleship tells you as you type whether it can be read on the theme ("Readable." or "Too faint"), and refuses a colour that can't, suggesting the nearest one that can. On a theme with a light and a dark side, a colour that reads on either side is taken, and on the other side Bottleship picks a readable shade of it by itself. |
| **Font** | The theme's own, your device's usual font, or one of the fonts that come with Bottleship: **Atkinson Hyperlegible** (made to be easy to read), **Literata** (like a book), **Nunito** (rounded), **Geist** (plain, the Default theme's own) and **OpenDyslexic** (heavier at the bottom, for readers with dyslexia). |
| **Corners** | The theme's own, square, small, or round (Default is round). |
| **Background picture** | Optional, PNG, JPEG or WebP, up to 4 MB. Shown behind the sign-in screen and pages open to everyone, with the words on a plain box so they stay readable. Never on the pages people use once signed in, and not for people who turned on high contrast. |

**Midnight's night sky.** Midnight brings its own picture: a deep blue night sky with stars, the
Milky Way and a crescent moon, behind *every* page, signed in or not. It is part of the theme, so
its word colours are checked against the brightest part of the sky, not only the plain
background. People who turned on high contrast (or whose device asks for more contrast) get plain
deep blue instead. If you add your own background picture, yours shows on the sign-in screen and
public pages, and the sky everywhere else.

**The fun themes.** Gothic, Punk, Pirate, Cyberpunk, Rainbow Vomit and Pride each bring a moving scene
behind every page, their own typefaces and their own shapes, built from the mockups approved on
2026-11-17:

- **Gothic:** a moonlit woodland (painted for Bottleship), with fog rolling along the
  ground, eyes opening in the dark now and then, bats hanging in the branches that fly off when the
  pointer comes near, a colony crossing the sky, the real moon in tonight's phase, and every edge
  ragged like tattered cloth. Colours: Nevermore, Blood moon, Poison, Raven,
  Wraith, Rosewood.
- **Punk:** a basement flyer wall with a swinging bare bulb, circle-As sprayed, stencilled and
  stuck on as stickers, torn flyers, a label-tape menu whose words are cut out like a ransom note, a
  stapled zine on Home with the site name cut out the same way, and boxes photocopied, taped up with
  duct tape and pinned with safety pins. Screen readers hear the menu's words whole; with Larger text,
  high contrast or the OpenDyslexic font the letters are plain. Colours: Hot pink, Acid green, Safety
  orange, Riot blue, Purple haze, Canary, Tomato.
- **Pirate:** a pirate ship with black, tattered sails rocking under the moon, a Jolly Roger waving
  at the masthead, and a crew that shows as skeletons whenever the moon comes out from behind the
  clouds; fog on the water. Every page is a sheet of an old sea chart: aged paper with stains and
  fold creases, scorched and torn edges, the chart's rhumb lines and a compass rose faint in the
  ink, and boxes and tables ruled in ink. Home's sheet has a dotted route to an X and
  skull-and-crossbones corners; menus are planks with a rope edge, an X marks the page you are on,
  and lists use gold coins. With less motion the moon stays out. Colours: Stormy dusk, Tropical
  noon (light), Blood moon, Ghost ship, Midnight sea, Coral reef (light), and **Captain's cabin**,
  the dark one: no open sea, the cabin's plank wall by a lantern's slow light, the chart laid
  out under it.
- **Cyberpunk:** a circuit board of chips, coils, connectors and traces, violet glows, scanlines and pixel-stepped corners (the Neighborhood
  Nerd's Night colours). Colours: Ultraviolet, Ice, Toxic, Redline, Amber, Vapor, Moonlight.
  **Cyberpunk's circuit board** on the Appearance page sets how strongly each part of the board shows, as a
  percentage: board lines (0 to 40, starting at 14), chips (0 to 50, starting at 16), glows (0 to 100,
  starting at 75) and the running lights along the bottom (0 to 60, starting at 35), and the chips'
  colour: the same as the lines, neon, or electric as the board first was. The starting numbers are
  the Neighborhood Nerd site's own board. Every colour set follows them in its own colours.
- **Rainbow Vomit:** hot pink to violet, an airbrushed rainbow, a mirror ball throwing light, clouds
  of butterflies flapping at different depths, and falling glitter. A unicorn stands in the corner and
  blinks now and then. It is a button: poke it (click, tap, or Tab to it and press Enter) and it turns
  queasy; poke it again and it throws up a rainbow that falls, pools and splashes; once more and it
  stands again. The rainbow and its pool take the colour set's colours, and its mane and tail are the
  theme's rainbow. It shows only where there is room beside the page, never on a dashboard or with
  high contrast. With less motion nothing moves: each poke shows the next pose, still. Its frames
  are one picture, `themes/glitter/art/glitter-3-unicorn.webp`, made from the owner's finished
  drawing by `scripts/glitter_unicorn_sheet.py`, and fetched only when the unicorn shows. Colours: Hot pink, Holographic, Mermaid (all light), Magenta, Pink nightmare, Galaxy. (Called Glitter until 2026-11-22; its key is still `glitter`.)
- **Pride:** by day a parade under a huge rainbow with flag bunting and balloons; by night a club
  with lasers, mirror balls and a crowd dancing. Its 18 colour sets are pride flags: ten day
  parades (Progress, Trans, Lesbian, Pan, Nonbinary, Intersex, Genderfluid, Genderqueer, Aromantic,
  Polysexual) and eight nights at the club (Rainbow, Bi, Gay men, Ace, Trans, Lesbian, Agender,
  Demisexual).
- **Disability Pride:** the Disability Pride flag's straight, soft stripes across the page. It never
  moves or flashes, whatever a person's settings, because the flag was redrawn that way to be safe
  for people who get migraines or seizures. Colours: Charcoal flag, Daylight (light), Low light,
  Evergreen, Skyline.
- **Autistic Pride:** a cosy, quiet room: a cat asleep on a weighted blanket, a monstera and a
  trailing pothos, a desk with noise-cancelling headphones and a lamp, shelves of special interests
  (books, crystals, a model rocket, a dinosaur, a train, marbles), a rug woven as a colour wheel (the
  spectrum as a wheel, not a line), and the infinity sign as a neon sign on the wall. The sign is
  gold, rainbow or red, each for night and day, plus Quiet night and Quiet day with hardly any colour.
  The only thing that moves is the lamp's light, slowly fading up and down (by night; by day the lamp
  is off), and with less motion nothing moves. Its symbols are ones autistic people chose for
  themselves (never puzzle pieces, never blue on its own); keep it that way when adding to it.
- **Starship:** the computer panel of a starship: black glass, a curved frame where the top bar
  meets the menu, the bar in pieces with black gaps, a menu of colour blocks with black words and
  pill-shaped buttons, in the Antonio typeface for titles, the menu and buttons (ordinary text stays
  in the readable Atkinson Hyperlegible, in lower case, and your own font choice, such as
  OpenDyslexic, wins everywhere). Made-up code numbers sit on the frame (hidden from screen readers),
  a wrong password is met with "Access denied" above the real message, and the bars slowly drift in
  colour over a minute and a half; nothing flashes, red alert included, and with less motion nothing
  moves. Colours: Bridge (orange, peach, lilac and blue), Deep blue, Red alert and Engineering. It
  uses no name, logo, ship, sound or show font of the series it brings to mind. Idea and layout follow
  Pi-hole's own LCARS theme (see `THIRD-PARTY-NOTICES.md`).

Each colour set is light or dark by itself, so the light/dark switch is hidden while a fun theme is
live. Plain's colour sets are each a light and a dark pair, so with Plain the switch stays and
works as with any other theme. Every set is checked for readable words, on its boxes and on the brightest part of its
scene. If you add your own background picture, it replaces the scene on the sign-in screen and
public pages. High contrast takes the scene and the shapes away; less motion stops it moving.

Your logo and site name are on the **Branding** tab of **Settings → Appearance**.

### The pictures of each theme

Each built-in theme on the Appearance page shows a real screenshot of Bottleship in that theme: one per
colour set, and a light and a dark one where a theme has both. The theme in use is shown large
above the list. Uploaded theme packages show their own `preview.png` or `preview.webp`, or a small
drawing in their colours.

The screenshots live in `themes/<theme>/previews/` and are made by a script, never by hand. After
changing a theme's colours, scene or fonts, take them again on a computer with Chromium:

```sh
cargo build && scripts/theme-previews.sh
```

It starts a throwaway Bottleship on port 8599, photographs the sign-in screen in every theme, set
and mode with motion off, saves small WebP files (about 25 KB each, 3 MB in all at most) and writes
the list Bottleship builds them in from (`src/theme/previews_list.rs`). A test fails when a theme or
colour set has no picture or the pictures grow past that size, so CI catches a forgotten one.

### Apply, and Undo

**Apply** makes your choices the live look at once, for everyone, the sign-in screen included.
There is no preview step (2026-11-20): the built-in themes are known to work, and an accent
colour that can't be read is refused before anything changes, with a readable one suggested.

After an Apply, the Appearance page shows **Undo**. It puts back the look from before the last Apply,
picture and all. Undo goes back one step only; a second Undo has nothing to go back to.

If a look ever hides the Appearance page's own buttons (for example custom CSS), use the way out below.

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

The whole package may be up to 6 MB, with at most 8 files. There is never CSS in a package.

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

### Keep it readable

Bottleship refuses a theme whose colours are too faint, and says which pair failed ("Links on
boxes are 3.1 to 1; they need 4.5 to 1"):

- Words (`text`, `muted`, `link`, `problem`, `done`, `important`) on `background` **and**
  `surface`: at least **4.5 to 1**.
- `button-text` on `button`: at least 4.5 to 1.
- `border` on `background` and `surface`, and the focus band: at least 3 to 1.

Removing (or switching off) the plugin of a theme that's in use puts the site back on Default.

## Each person's own look

On their account page, under **How Bottleship looks for me**, everyone can turn on:

- **High contrast:** white and yellow on black, with no background picture. It wins over any
  theme.
- **Larger text:** a quarter bigger everywhere.
- **Less motion:** nothing slides or fades, and a fun theme's scene stands still.

With a fun theme live, everyone can also pick its **Colours** there: the site's choice, or any of
the theme's colour sets. Only they see it.

These only change what that person sees, on every device they sign in on. People who aren't
signed in get their device's own settings (more contrast, less motion) automatically.

## Your own CSS

For anything the Appearance page can't do, upload a CSS file at the bottom of the Appearance page. It comes
after Bottleship's own stylesheet, so it can change anything. Use the colour names above
(`var(--link)` and so on) so it keeps working with every theme. Bottleship's pages load files only
from Bottleship itself, so pictures and fonts from other sites won't appear, and a stylesheet
can't run scripts.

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
