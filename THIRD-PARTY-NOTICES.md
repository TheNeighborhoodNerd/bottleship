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
- Also: the ports, addresses and texts that name many more apps (`ghostship/proto/src/apps.rs`), from
  the `Endpoint` patterns of the same definitions. Changes: ordinary words count only in a page's
  title, weak texts are left out, at most ten addresses a port, addresses that redirect in current
  versions are replaced, port 9100 is never asked, and only the port and the listed name are sent.
- Also: the first messages that name services which aren't the web
  (`ghostship/proto/src/apps/asks.rs`), from `backend/src/daemon/utils/app_probe`. Changes: written
  out as bytes, no codec crates; no anonymous LDAP bind and no SMB session; sign-in, session and
  industrial-control protocols left out.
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

## Rapid7 Recog (fingerprints)

- Source: https://github.com/rapid7/recog, release 3.3.2 (commit `1714aaed`), `xml/ssh_banners.xml`
- Copyright 2014, Rapid7, Inc.
- Licence: BSD 2-Clause, [licenses/BSD-2-Clause-recog.txt](licenses/BSD-2-Clause-recog.txt)
- What uses it: `src/network/recog/ssh_banners.xml`, unchanged, read by `src/network/recog.rs` to
  name the software and system an SSH line says it runs.
- Also: patterns from `xml/html_title.xml`, `http_cookies.xml`, `http_servers.xml` and
  `http_wwwauth.xml` that name an app by its web answer (`ghostship/proto/src/apps/prints.rs`).
  Changes: shortened to what names the app, a few left out or brought up to date.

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

## bollard-stubs

`vendor/bollard-stubs/` is bollard-stubs 1.53.1-rc.29.3.1 from the
[bollard](https://github.com/fussybeaver/bollard) project, changed for Bottleship, under the
Apache-2.0 licence in `vendor/bollard-stubs/LICENSE`.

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

## Programs shipped in the Ghostship image

### journalctl and the libraries it needs

Ghostship's image carries Debian's own `journalctl` (part of systemd) and the shared libraries it is
linked with, unmodified, in `/usr/lib/ghostship/journal`. Ghostship starts it as a program of its own
to read a host's system logs; nothing of it is built into Ghostship or Bottleship. The image is built
with Debian 13 (trixie) packages by `ghostship/journal-files.sh`.

- `journalctl`, `libsystemd-shared` (https://systemd.io): LGPL-2.1 or later
- `libacl` (https://savannah.nongnu.org/projects/acl): LGPL-2 or later
- `libaudit` (https://github.com/linux-audit/audit-userspace): LGPL-2.1
- `libcap-ng` (https://github.com/stevegrubb/libcap-ng): LGPL-2.1 or later
- `libblkid`, `libmount` (https://github.com/util-linux/util-linux): LGPL-2.1 or later
- `libcrypt` (https://github.com/besser82/libxcrypt): LGPL-2.1 or later
- `libseccomp` (https://github.com/seccomp/libseccomp): LGPL-2.1
- `libcap` (https://sites.google.com/site/fullycapable), `libpam` (https://github.com/linux-pam/linux-pam):
  BSD 3-Clause (each also offered under the GPL)
- `libcrypto` (https://www.openssl.org): Apache-2.0
- `liblz4` (https://lz4.org): BSD 2-Clause; `libzstd` (https://facebook.github.io/zstd): BSD 3-Clause;
  `libpcre2-8` (https://www.pcre.org): BSD 3-Clause; `zlib` (https://zlib.net): the zlib licence
- `liblzma` (https://tukaani.org/xz): 0BSD; `libselinux` (https://github.com/SELinuxProject/selinux):
  public domain

Each package's own copyright file, the full licences and a list of the exact source packages
(`SOURCES`) are in the image, in `/usr/lib/ghostship/journal/licences`. The source of every listed
version is at https://snapshot.debian.org, and of the current ones at
https://packages.debian.org/source/trixie/.

### lldpcli and the libraries it needs

Ghostship's image also carries Debian's own `lldpcli` (part of lldpd) and the shared libraries it is
linked with, unmodified, in `/usr/lib/ghostship/lldp`. Ghostship starts it as a program of its own to
ask a host's lldpd which switch port it is plugged into; nothing of it is built into Ghostship or
Bottleship. The image is built with Debian 13 (trixie) packages by `ghostship/lldp-files.sh`.

- `lldpcli`, `liblldpctl` (https://lldpd.github.io): ISC
- `libreadline` (https://tiswww.case.edu/php/chet/readline/rltop.html): GPL-3 or later
- `libbsd` (https://libbsd.freedesktop.org), `libmd` (https://www.hadrons.org/software/libmd): BSD 3-Clause and similar
- `libtinfo` (https://invisible-island.net/ncurses) and `libxml2` (https://gitlab.gnome.org/GNOME/libxml2): MIT
- `liblzma` (https://tukaani.org/xz): 0BSD; `zlib` (https://zlib.net): the zlib licence

The copyright files, full licences and exact source packages (`SOURCES`) are in the image, in
`/usr/lib/ghostship/lldp/licences`, with the sources in the same places as above.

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
