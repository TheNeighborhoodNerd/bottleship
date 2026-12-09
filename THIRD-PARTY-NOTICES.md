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
