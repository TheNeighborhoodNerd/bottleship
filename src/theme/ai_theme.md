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
