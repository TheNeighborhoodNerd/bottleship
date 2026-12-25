# Bottleship design system

This is the one place where Bottleship's look is decided. Every screen follows it. The values
live as CSS variables: colours in each theme (`src/web/theme.rs`, and later `theme.json`) and
everything else at the top of the shared-look section of `static/bottleship.css`. Pages use the
variable names, never raw values. When a decision changes, change it here and in the code
together.

**Direction:** a calm, sturdy homelab front door, modelled on how Organizr v3 is *laid out*
(not how it looks). Content comes first, then quiet tools around it. The primary user is a
competent homelabber: happy to try things and look things up, not always a web developer. Show
options where they're used; don't hide them. The look should feel solid and friendly, not like an
enterprise console or a marketing site. It isn't based on a survey of other sites (no UXKIN
account). The references are Organizr v3's layout and Bottleship's own Default theme.

## Layout

| Part | Rule |
|---|---|
| Top bar | `--bar-h` (3.5rem). Menu button, brand (icon + name, tagline on wide screens), then the light/dark switch and the account menu at the end. Sticky. |
| Top bar strip | `--strip-h` (2.75rem). Pages and subdomains as pill tabs under the top bar (Default theme only, on by default, each person can turn it off on Account). The first 6 show, the rest are under More, and the current one is always a tab (ring and heavier label, never colour alone). A tab is at most 12rem wide (it shrinks, with an ellipsis, only when the row is crowded) with the full name in `title`. Hidden under 48rem: the drawer holds the same items. |
| Sidebar | `--side-w` (15.5rem) open, `--rail-w` (4rem) folded. First the person's own menu (Home, Dashboards, Status, Network, Machines: each person shows, hides and orders them on Account → Your menu, #324), a divider, then the apps, sites and pages, then Settings pinned at the bottom (admins). **A theme decides how the menu looks, never what is in it**: group labels are a look, the items are the same in every theme. Users is in Settings only. Folded, the labels stay in the page, visually hidden, plus a `title` tooltip. |
| Phone (< 48rem) | The sidebar becomes a drawer over the page, opened by the menu button. The settings menu becomes a scrolling row of chips. |
| Content | `main` up to 60rem wide, text lines at most ~70 characters. |
| Settings pages | Two columns: the settings menu (12rem, sticky) and the page. One column on phones. |

Everything works with no JavaScript. Switches are small forms, and `static/shell.js` only makes
them instant.

## Colour

The Default theme (v3) has its own page, `themes/STYLE-GUIDE-default.html`: every control in dark
and light, read from the theme's files. In Default each part has a colour, its icon's (`--here`):
links, edges, ticks, badges and focus take it. There is no one accent.

Colours belong to the theme. Every theme supplies these names, in light and dark, and a test
checks contrast: **4.5:1** for text, **3:1** for borders, icons and focus.

| Token | Role |
|---|---|
| `--text` | Body text, icons |
| `--muted` | Hints, secondary text, group labels |
| `--background` | Page ground (`--layer-0`) |
| `--surface` | Cards, top bar, sidebar (`--layer-2`) |
| `--border` | Input borders, dividers that must be seen |
| `--link` | Links, current item (also `--accent`). Default: the part's colour towards the text colour; black on its light side. |
| `--button` / `--button-text` | Primary button colour and the words on it. Default draws an outline and a tint in the part's colour, not a fill; its light side fills black. |
| `--focus` / `--focus-outline` | The focus ring. Always visible and never removed. |
| `--problem` / `--done` / `--important` | Error, success and notice states. Never shown by colour alone: always a word or an icon as well. |

Derived (in `bottleship.css`, from the above): `--layer-1`, `--layer-3`, `--hairline`
(faint separators), `--accent-soft` (hover and current-in-settings fill) and `--accent-glow`.

App colours (in `bottleship.css`, every theme): an app with no picture shows its first letter on a
square, `--app-<hue>` with its letter in `--app-<hue>-ink` (white or near-black, whichever reads at
4.5:1 or more). Twelve hues; well-known apps have a fixed one (`src/theme/app_colours.rs`: Jellyfin
violet, Home Assistant sky, Immich orange, Nextcloud pink, Audiobookshelf amber, Forgejo green, as on
the website), others one from their name. A theme may restyle a pair but not drop the squares; a test
checks every pair still reads. High contrast shows a plain letter in a ring.

The per-person mode: `:root[data-mode="light"|"dark"]` overrides the device's
`prefers-color-scheme`. With no attribute, the device decides.

Avoid: purple-to-blue gradients, glass effects, gradient text, and more than one accent. Default
is the exception to the last: one colour per part, as above.

## Type

- **Family:** the system UI stack (`system-ui, …`). Code and addresses use the `ui-monospace`
  stack. Step 24 adds bundled Atkinson Hyperlegible, Literata and Nunito as theme choices.
- **Scale (rem):** 0.75 group labels (uppercase, +0.08em) · 0.875 small and menus · 1 body ·
  1.125 h2 · 1.375 h1 on phones · 1.75 h1.
- **Weights:** 400 body, 650 headings, 700 h1 and the brand.
- **Wordmark:** while the site is still called "Bottleship", its name in the top bar is the logo,
  drawn in Pirata One (bundled as Corsair) in every theme, -0.02em, never for headings or text
  (BRAND.md). An owner's own name uses the theme's font.
- Body text never goes below 1rem. Everything is in rem, so the browser's text size is respected.

## Space, shape, depth

- **Space:** `--s1`…`--s7` = 0.25, 0.5, 0.75, 1, 1.5, 2, 3 rem. Use `gap`, not margins between siblings.
- **Radius:** `--radius-sm` 0.5rem (inputs, menu items), `--radius` 0.875rem (cards), `--pill`
  (buttons, chips, the account button). Default has no pills: its buttons, choices, tags and the
  account button all take `--radius-sm`.
- **Depth:** one shadow, `--lift`, only on cards that float (dashboards, the drawer), plus
  `--edge-light`. Most surfaces get a border and no shadow.
- **Motion:** 150–200 ms ease for folding and the drawer. None under `prefers-reduced-motion`.

## Components

| Component | Rules |
|---|---|
| Primary button | One per form. The label says what happens ("Save branding"). Default: small corners, outlined in the part's colour with a light tint; black on the light side. Other layouts: pill, `--button` fill. |
| Secondary button | Default: small corners, a fainter outline in the part's colour, no tint; white with a black edge on the light side. Other layouts: pill, outline in `--link`. |
| Danger button | Small corners in Default (a pill elsewhere), transparent, 2px border and words in `--problem`: the thicker border makes it differ by more than colour. For what can't be undone. |
| Icon button | 2.5rem square (2.75rem on touch), `aria-label` always set, hover `--accent-soft`. |
| Sidebar item | Icon 1.25rem + label, `aria-current="page"` on the current one. Default: each icon in its own colour with no box; the current item is tinted in it (a white patch on the light side's band). Other layouts: `--button` fill with `--button-text`. |
| Settings menu item | Icon 1rem + short label. Current: `--accent-soft` fill and bold (Default: the part's colour). |
| Choosing one of a few | Default: outlined buttons side by side, the chosen one tinted (black on the light side); the radio stays, unseen. A list whose answers carry an explanation stays a list with small dots. |
| Ticks and small dots | Default: 1.125rem, in the part's colour. The label is part of the target. |
| Card | `--surface`, 1px `--hairline` or `--border`, `--radius`. Use it to set something apart, not on every block. |
| Notice | Card with a 4px start-edge stripe in the state colour, plus a heading that says the state. |
| Form field | Label above, hint under the label, the problem under the hint (linked by `aria-describedby`), then the input. |
| Empty state | What this is, why it's empty, how to add the first one, with a link to where. |
| Page head | `ui::page_head`: the h1, a lead of one or two sentences (what the page is for), the rest folded under "How this works", then at most one "See also" link. Every settings page. |
| Section | `ui::section`: one `section.card` holding its h2, an optional hint, what is set now, then its form(s). No h2 outside its card, no card without an h2. |
| Lone checkbox | `ui::checkbox_field`: a `.field` with the hint under the label, beside the box. |

**One rule per component in `bottleship.css`** (#201, 2026-11-23): `.button`, `.label`, `.hint`,
`.notice`, `.text-input` and `.table-wrap` each have one rule, near the top of the file. Change
that rule; don't add a second `.button { … }` further down. A later rule with the same
selector silently wins, which is how most of the #201 P1s happened.

## Icons and images

- **UI icons:** Lucide (ISC), from one sprite (`static/icons/ui.svg`), 2px stroke, `currentColor`.
  Decorative icons get `aria-hidden="true"`, and the text beside them carries the meaning.
- **App icons:** selfh.st (CC BY 4.0, credited in Settings → Branding), stored as WebP. Uploaded
  icons are PNG/WebP/ICO. **No SVG from outside, ever.**
- **Brand:** the built-in logo is the website's ship in a bottle, in `static/brand/`. Owners replace it in
  Branding.

## Words

Short menu labels (one word where possible: Users, Sign-in, Proxy, Notices). Buttons start with
a verb. Errors say what went wrong and how to fix it. Plain language: clear, not
dumbed down. Name things by what they do (`Mode: Prebuilt / Build your own`); no branded or cute
feature names.

**Buttons** (decided by Claude, 2026-11-23, #201): verb + object, no "the" or "a": "Save
connection", "Add redirect", "Post notice". **Add** is for a new item in a list (a token, a
table, an invite link); **Make** only for a new secret Bottleship generates (a key, a password).
A button in a table row may be one word (Save, Remove, Delete), because the row names what it
is about and the screen-reader words add the name. A form's heading uses the same verb as its
button ("Add a table" / "Add table").

**Alerts:** everything Bottleship tells you (in the app, by email, ntfy, Discord…) is an
*alert*; what Suricata flags is a *security alert* (2026-12-04, #467: alerts across the app).
