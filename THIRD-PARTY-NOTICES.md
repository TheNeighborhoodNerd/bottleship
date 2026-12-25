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
- Also: which service answers on a camera (554), remote desktop (3389), UPS monitor (3493) or VNC
  (5900) port, and whether a VNC server offers no sign-in (`PROBE_PORTS` and `vnc_no_password` in
  `ghostship/proto/src/services.rs`, `probe` in `ghostship/src/services.rs`), following Scanopy's
  client probes (`backend/src/server/services/impl/patterns.rs`, `ClientProbe`) and its VNC probe
  (`backend/src/daemon/utils/app_probe/vnc.rs`). Changes: one try, once a day, never signing in;
  only "answered as its protocol" and whether a VNC lets anyone in are sent, never the answer.
- Also: the virtual machines of a libvirt host (`ghostship/src/vms.rs`, `ghostship/proto/src/vms.rs`,
  `src/network/vms.rs`), following Scanopy's libvirt reading
  (`backend/src/daemon/discovery/integration/libvirt` and `.../hypervisor`, read at `0b6e79d`).
  Changes: libvirt's own protocol over its read-only Unix socket instead of `virsh` over SSH; read
  only always, so no guest-agent reads and no operating system, host name or address from libvirt
  (a machine is joined to its address by its cards' hardware addresses, as Scanopy joins it to its
  swept host); only a name, state, size and hardware addresses are kept. Scanopy's code is not
  used: the `libvirt-pure` crate (MIT or Apache-2.0) speaks libvirt's protocol.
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

## Default's globe

Served from Bottleship itself (no CDN), each file unchanged except where said.

- [d3-array](https://github.com/d3/d3-array) 3.2.5 and [d3-geo](https://github.com/d3/d3-geo) 3.1.2,
  Copyright (c) 2010-2026 Mike Bostock (d3-geo also (c) 2008-2012 Charles Karney): ISC,
  [licenses/ISC-d3-array.txt](licenses/ISC-d3-array.txt) and
  [licenses/ISC-d3-geo.txt](licenses/ISC-d3-geo.txt).
- [topojson-client](https://github.com/topojson/topojson-client) 3.1.0, Copyright (c) 2012-2019
  Michael Bostock: ISC, [licenses/ISC-topojson-client.txt](licenses/ISC-topojson-client.txt).
- [world-atlas](https://github.com/topojson/world-atlas) 2.0.2 (`countries-50m.json`), Copyright (c)
  2013-2019 Michael Bostock: ISC, [licenses/ISC-world-atlas.txt](licenses/ISC-world-atlas.txt). Its
  shapes are [Natural Earth](https://www.naturalearthdata.com)'s, which are in the public domain.
- [Natural Earth](https://www.naturalearthdata.com) states and provinces (`states-50m.json`, from
  its admin-1 lines at 1:50m, cut down to names and shapes for Bottleship): public domain.
- [cobe](https://github.com/shuding/cobe) 2.2.0, Copyright (c) 2021 Shu Ding: MIT,
  [licenses/MIT-cobe.txt](licenses/MIT-cobe.txt). It draws the dotted look, in browsers with WebGL.
  Changed for Bottleship only so that it keeps the page's content rule; a comment at the top of the
  file says how. Its land picture is cobe's, from Wikimedia's blank world map
  (https://de.wikipedia.org/wiki/Datei:World_map_blank_without_borders.svg).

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

## Libraries under other permissive licences

Built into Bottleship unmodified, as published on crates.io. Each is named in `deny.toml` as the
one crate accepted under its licence.

- `webpki-roots` 1.0.12 (https://github.com/rustls/webpki-roots): Mozilla's CA certificates as
  data, under the Community Data License Agreement - Permissive 2.0,
  [licenses/CDLA-Permissive-2.0-webpki-roots.txt](licenses/CDLA-Permissive-2.0-webpki-roots.txt).
  The MySQL driver (`mysql_async`) needs it to build. Bottleship's database checks do not use it:
  they trust the certificates of the computer they run on.
- `xxhash-rust` 0.8.21 (https://github.com/DoumanAsh/xxhash-rust): the Boost Software License 1.0
  (the permissive licence, not the Business Source License),
  [licenses/BSL-1.0-xxhash-rust.txt](licenses/BSL-1.0-xxhash-rust.txt). The Redis driver (`redis`)
  needs it.

## Data shipped in the container image

### IP to Country Lite (DB-IP)

- Source: https://db-ip.com/db/download/ip-to-country-lite (the month is set in the `Dockerfile`)
- Licence: Creative Commons Attribution 4.0 International (CC BY 4.0),
  https://creativecommons.org/licenses/by/4.0/
- Credit: **IP Geolocation by DB-IP** (https://db-ip.com)
- Used for: the country of each visit on the Visitors page (#460), looked up in memory inside
  Bottleship. Only the two-letter country code is counted, as a daily total. The list itself is
  unchanged.

### IP to City Lite (DB-IP)

- Source: https://db-ip.com/db/download/ip-to-city-lite (the same month as the country list)
- Licence: Creative Commons Attribution 4.0 International (CC BY 4.0),
  [licenses/CC-BY-4.0-db-ip.txt](licenses/CC-BY-4.0-db-ip.txt)
- Credit: **IP Geolocation by DB-IP** (https://db-ip.com)
- Used for: the city of each stream on the Map (#517), looked up inside Bottleship and only while
  an admin has it turned on. The list itself is unchanged.
