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

## Pi-hole's web interface (the Starship theme)

- Source: https://github.com/pi-hole/web, `style/themes/lcars.css` (read at commit `b985503`)
- Copyright (C) 2017 Pi-hole, LLC
- Licence: European Union Public Licence 1.2, [licenses/EUPL-1.2-pi-hole.txt](licenses/EUPL-1.2-pi-hole.txt).
  The EUPL names the GNU AGPL v3 as compatible, so the Starship theme may follow it under Bottleship's own licence.
- What follows it: the idea and layout of the Starship theme (`themes/starship/`): the curved
  corner that joins the top bar to the menu column, the bar in pieces with black gaps, a menu of
  colour blocks that take a colour by group, pill buttons with their words at the end, and the
  menu's lighter shade on hover. The stylesheet is written afresh for Bottleship's own pages
  and colour variables (nothing is copied line for line); the notice is kept anyway.
  Star Trek and LCARS are trademarks of their owner: no name, logo, badge, ship, sound or show font is used.

## Scanopy (network discovery)

- Source: https://github.com/scanopy/scanopy (0.20.5, read at commit `0b6e79d`)
- Copyright (C) 2025 mayanayza, as named in Scanopy's own `LICENSE.md` (read at commit `0b6e79d`)
- Licence: GNU Affero General Public License v3.0 only (AGPL-3.0-only), the same as Bottleship's
  own. Scanopy's `backend/Cargo.toml` (read at `0b6e79d`) says
  `license = "AGPL-3.0-only OR LicenseRef-Scanopy-Commercial"`: Scanopy also offers a separate
  commercial licence, which we do not use. Scanopy's text:
  [licenses/AGPL-3.0-scanopy.txt](licenses/AGPL-3.0-scanopy.txt) (the same as Bottleship's own
  [LICENSE](LICENSE) apart from the copyright line in the appendix; the "or any later version"
  in that appendix is the licence's standard how-to-apply template, not Scanopy's grant).
- What follows it: the list of multicast DNS (DNS-SD) service types asked about and what each
  means (`ghostship/proto/src/kinds.rs`), and the browse in `ghostship/src/names.rs` (one question
  sent again after half a second, as Scanopy found devices drop questions), from a study of Scanopy
  (2026-12-13). Changes from Scanopy: a service counts only for the address that
  answered (Scanopy trusts addresses inside the answer), one type per question so answers fit 512
  bytes, never from port 5353, fixed words instead of the device's own text, and off unless the
  machine allows `sweep`.
- Also: reading an SSH server's identification line on port 22 (`ghostship/src/services.rs`) and
  matching it with Recog (`src/network/recog.rs`, Scanopy's XML reader and pattern rules). Changes:
  only the SSH line is kept, never a banner before it; one try, not Scanopy's retries; two plain
  results in place of Scanopy's OS and device types.
- Also: which switch port a machine is plugged into, read from its own lldpd through
  `lldpcli -f json` (`ghostship/src/lldp.rs`, `ghostship/proto/src/lldp.rs`), following Scanopy's
  `daemon/discovery/service/lldpd.rs` and its test sample. Changes: only short plain names are kept
  (not the switch's description or management addresses), at most 16 neighbours.
- Also: which app answers on an app port (`APP_QUESTIONS` in `ghostship/proto/src/services.rs`),
  using the paths and texts of Scanopy's `server/services/definitions` for Jellyfin, Plex, Seerr
  (Jellyseerr/Overseerr), Sonarr, Radarr, Lidarr, Prowlarr and Immich. Changes: one question per
  known app port, once a day, plain HTTP only, matched on the machine; only "answered as its app"
  is sent, never the answer.
- Also: the network map grouped by network and role, and the Workloads tab
  (`src/web/pages/network_groups.rs`, `src/web/pages/network_workloads.rs`), follow the layout of
  Scanopy's logical and workloads views (studied 2026-12-13); no Scanopy code is in them.

## Material Design Icons (the `mdi-` symbols)

- Source: https://github.com/Templarian/MaterialDesign-SVG, npm package `@mdi/svg` 7.4.47
- Copyright the Pictogrammers (https://pictogrammers.com) and the icons' own contributors, Google
  among them
- Licence: Pictogrammers Free License, [licenses/Pictogrammers-mdi.txt](licenses/Pictogrammers-mdi.txt):
  the icons are under the Apache License 2.0, [licenses/Apache-2.0-mdi.txt](licenses/Apache-2.0-mdi.txt)
- What is used: the outline of each symbol (`src/icons/mdi.deflate`, packed by
  `scripts/mdi_icons.py`). Changes: only the outlines are kept; Bottleship draws each in black or
  white on a coloured square.

## Rapid7 Recog (SSH fingerprints)

- Source: https://github.com/rapid7/recog, release 3.3.2 (commit `1714aaed`), `xml/ssh_banners.xml`
- Copyright 2014, Rapid7, Inc.
- Licence: BSD 2-Clause, [licenses/BSD-2-Clause-recog.txt](licenses/BSD-2-Clause-recog.txt)
- What uses it: `src/network/recog/ssh_banners.xml`, unchanged, read by `src/network/recog.rs` to
  name the software and system an SSH line says it runs.

## cobe (the visitor globe)

- Source: https://github.com/shuding/cobe, version 2.2.0 (npm package `cobe`), kept as
  `static/vendor/cobe/cobe-2.2.0.js` and served from Bottleship itself (no CDN)
- Copyright (c) 2021 Shu Ding
- Licence: MIT, [licenses/MIT-cobe.txt](licenses/MIT-cobe.txt)
- What it does: draws the globe on Admin, Map in browsers that have WebGL. Changed for Bottleship in
  one place: its land picture, which cobe holds inside the file as an inline address, is saved as
  `static/vendor/cobe/land.png` (made from that address, unchanged) and loaded from there, because
  the admin pages only allow pictures from Bottleship itself. A comment at the top of the file says so.
  The land picture is cobe's, from Wikimedia's blank world map (https://de.wikipedia.org/wiki/Datei:World_map_blank_without_borders.svg).

## SimpleWebAuthn browser (passkeys in the browser)

- Source: https://github.com/MasterKale/SimpleWebAuthn, version 14.2.0 (npm package
  `@simplewebauthn/browser`), kept unchanged as
  `static/vendor/simplewebauthn/browser-14.2.0.umd.min.js` and served from Bottleship itself (no CDN)
- Copyright (c) 2020 Matthew Miller
- Licence: MIT, [licenses/MIT-simplewebauthn.txt](licenses/MIT-simplewebauthn.txt)
- What it does: asks the browser to make or use a passkey (adding one, signing in, confirming it is
  you, and the passkey choice offered on the username field), turns the browser's answer into text,
  and tells apart why a passkey could not be used ("already added", "wrong address", cancelled).
  `static/passkeys.js` is Bottleship's own and calls it.

## xterm.js (a container's console)

- Source: https://github.com/xtermjs/xterm.js, version 5.5.0 (npm package `@xterm/xterm`) and its
  fit add-on 0.10.0 (`@xterm/addon-fit`), kept unchanged as `static/vendor/xterm/xterm-5.5.0.js`,
  `static/vendor/xterm/xterm-5.5.0.css` and `static/vendor/xterm/addon-fit-0.10.0.js` and served from
  Bottleship itself (no CDN). Each package was checked against npm's published sha512 integrity.
- Copyright (c) 2017-2019, The xterm.js authors; (c) 2014-2016, SourceLair Private Company;
  (c) 2012-2013, Christopher Jeffrey
- Licence: MIT, [licenses/MIT-xterm.txt](licenses/MIT-xterm.txt) and
  [licenses/MIT-xterm-addon-fit.txt](licenses/MIT-xterm-addon-fit.txt)
- What it does: draws the terminal on a container's Console page (Settings → Machines), the only
  admin page that needs JavaScript to work.

## Extism

`vendor/extism/` is [Extism](https://github.com/extism/extism) 1.41.0 by Dylibso, Inc., changed
for Bottleship, under the BSD 3-Clause licence in `vendor/extism/LICENSE`.

## Libraries under the Mozilla Public License 2.0

Built into Bottleship unmodified, as published on crates.io, where their source is (and at the
addresses below). Licence: [licenses/MPL-2.0.txt](licenses/MPL-2.0.txt).

- `cssparser`, `cssparser-macros` (https://github.com/servo/rust-cssparser), `selectors`
  (https://github.com/servo/stylo) and `dtoa-short` (https://github.com/upsuper/dtoa-short): read
  the pages and styles of uploaded websites.
- `webauthn-rs`, `webauthn-rs-core`, `webauthn-rs-proto`, `webauthn-attestation-ca`
  (https://github.com/kanidm/webauthn-rs) and `crypto-glue`
  (https://github.com/kanidm/crypto-glue): passkeys.

`cbindgen` (https://github.com/mozilla/cbindgen) has the same licence; it only runs while Bottleship
is built, and none of it is in Bottleship.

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

### Starship's typeface

Antonio, Copyright 2013 The Antonio Project Authors (https://github.com/googlefonts/antonioFont),
SIL Open Font License 1.1, [static/fonts/antonio-OFL.txt](static/fonts/antonio-OFL.txt). Cut to Latin
at weights 400 and 700 (see `static/fonts/README.md`).

### Gothic's woodland

The painting of a moonlit purple woodland (the `gothic-6-` pictures in `themes/gothic/art/`) was
made for Bottleship by the project's owner and is part of Bottleship under its own licence.
`scripts/gothic_woods.py` turns it into WebP pictures and draws the fog and the eyes on it.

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
