# Third-party notices

Bottleship is AGPL-3.0-only and its code is its own. Parts of it are written to look and behave
like the open-source projects below, from studying how they work; where a piece of logic follows
one closely (such as the board editor's drop rule, from Homarr's `dnd/engine.ts`), a comment says
so. These notices credit those projects and keep their licences beside Bottleship's.

## Homarr

- Source: https://github.com/homarr-labs/homarr (2.14, read at commit `7b95630`)
- Copyright (c) 2024 Meier Lukas, Thomas Camlong and Homarr Labs
- Licence: Apache License 2.0, [licenses/Apache-2.0-homarr.txt](licenses/Apache-2.0-homarr.txt)
- What follows it: the boards (grid, layouts, items, edit mode, widgets and their options, search),
  from the dissection in `docs/plans/reference/2026-11-25-homarr/`. Changes from Homarr: written in
  Rust and server-drawn HTML, working without JavaScript, Bottleship's own names, look and theme
  colours.

Other projects Bottleship's features are compared with (Uptime Kuma, Wizarr, Beszel, Organizr,
Homepage) were only studied, or their own files are imported; a project is added here if a part of
Bottleship comes to follow its code closely.

## Extism

`vendor/extism/` is [Extism](https://github.com/extism/extism) 1.41.0 by Dylibso, Inc., changed
for Bottleship, under the BSD 3-Clause licence in `vendor/extism/LICENSE`.

## Data shipped in the container image

### IP to Country Lite (DB-IP)

- Source: https://db-ip.com/db/download/ip-to-country-lite (the month is set in the `Dockerfile`)
- Licence: Creative Commons Attribution 4.0 International (CC BY 4.0),
  https://creativecommons.org/licenses/by/4.0/
- Credit: **IP Geolocation by DB-IP** (https://db-ip.com)
- Used for: the country of each visit on the Visitors page (#460), looked up in memory inside
  Bottleship. Only the two-letter country code is counted, as a daily total. The list itself is
  unchanged.

## Art in the themes

### Gothic's woodland

The painting of a moonlit purple woodland (`themes/gothic/art/gothic-5-woods.webp`) was made for
Bottleship by the project's owner and is part of Bottleship under its own licence.
`scripts/gothic_woods.py` turns it into the WebP picture and draws the fog and the eyes on it.

### Rainbow Vomit's unicorn

The unicorn (`themes/glitter/art/glitter-3-unicorn.webp`) was drawn by the project's owner and is part
of Bottleship under its own licence.

### Rainbow Vomit's butterflies and mirror ball

All from OpenClipart, public domain, CC0 1.0 Universal
(https://creativecommons.org/publicdomain/zero/1.0/). No credit is required; it is given here anyway.
`scripts/glitter_openclipart.py` draws each once at the size the page shows it and keeps it as a
WebP picture inside its SVG; the drawings are unchanged.

- "Prismatic Butterfly Remix" by GDJ (https://openclipart.org/detail/267004), after Philip
  Barrington's "Butterfly Yellow Red" (https://openclipart.org/detail/266968): the big butterfly
  (`themes/glitter/art/glitter-3-wing.svg`).
- "Prismatic Butterfly 7", "Prismatic Butterfly 7 Variation 2" and "Variation 4", and "Prismatic
  Butterfly 4 Variation 3" and "Variation 4", all by GDJ (https://openclipart.org/detail/238090,
  238091, 238093, 238079, 238080): the butterflies of the swarms
  (`themes/glitter/art/glitter-3-swarm-a.svg` to `-d.svg`).
- "Disco Ball" by eeyrsja (https://openclipart.org/detail/19522): the mirror ball
  (`themes/glitter/art/glitter-3-ball.svg`).

### Pride's dancers, DJ, march and town

All from OpenClipart, public domain, CC0 1.0 Universal
(https://creativecommons.org/publicdomain/zero/1.0/). No credit is required; it is given here anyway.
`scripts/pride_openclipart.py` makes each smaller with svgo (nothing visible changes), crops it, and
places it; the drawings are unchanged.

- "Disco Dancer" and "Disco Dancer 1" to "Disco Dancer 5" by Merlin2525
  (https://openclipart.org/detail/173767, 173762, 173763, 173764, 173765, 173766): the club's
  crowd and its DJ (`themes/pride/art/pride-2-crowd-a.svg`, `-crowd-b.svg`, `-dj.svg`).
- "protest march" by worker (https://openclipart.org/detail/213878): the march
  (`themes/pride/art/pride-2-parade-a.svg`, `-parade-b.svg`).
- "Cityscape By Rani26 Silhouette" by GDJ (https://openclipart.org/detail/315408): the town
  (`themes/pride/art/pride-2-town.svg`).

### Punk's anarchy marks

From OpenClipart, public domain, CC0 1.0 Universal
(https://creativecommons.org/publicdomain/zero/1.0/). `scripts/punk_openclipart.py` makes each
smaller with svgo and crops it; the drawings are unchanged, and the set colours them.

- "Circle A - Red Version" by j4p4n (https://openclipart.org/detail/352583): the sprayed mark
  (`themes/punk/art/punk-4-anarchy.svg`).
- "Aranchy" by Steren (https://openclipart.org/detail/6583): the painted mark
  (`themes/punk/art/punk-4-stencil.svg`).

### Pirate's ship, flag and skull

All three from OpenClipart, public domain, CC0 1.0 Universal
(https://creativecommons.org/publicdomain/zero/1.0/). No credit is required; it is given here anyway.
Tidied by `scripts/pirate_openclipart.py` (the editor's metadata removed, numbers rounded, the ship
cropped to its own bounds); the drawings are unchanged.

- "Tall Ship" by Last-Dino (https://openclipart.org/detail/104821): the ship
  (`themes/pirate/art/pirate-4-ship.svg`).
- "Jolly Roger" by zeimusu (https://openclipart.org/detail/49243): the flag at the masthead
  (`themes/pirate/art/pirate-4-flag.svg`).
- "Skull 07" by liftarn (https://openclipart.org/detail/1011): the skull and crossbones in the
  chart's corners (`themes/pirate/art/pirate-4-skull.svg`).
