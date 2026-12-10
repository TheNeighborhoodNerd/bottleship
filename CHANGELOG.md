# Changes

## 0.0.3 (2026-12-09)

### Security

From a security review of 0.0.2 (2026-12-08). **Start 0.0.3 with a fresh data folder**: there is no
upgrade from 0.0.2 data for this release. If you ever forwarded port 8585 on your router, close it
first.

- **A setup code for new installs.** A fresh Bottleship prints a one-time code in its log, and the
  setup page and the first-run restore ask for it, so nobody who can reach the port can claim the
  Admin account. Lost it? `bottleship setup-code`.
- **Never forward port 8585.** A warning on the setup page, in the log and in the install, quadlet
  and FAQ pages, and a notice on the overview when every visitor seems to come from the container's
  gateway address (the Podman 4 default), with the fix (`Network=pasta`, or Podman 5).
- **Nobody can lock an admin out of signing in** (#498). Admins with two-factor are no longer
  stopped by someone else's wrong passwords; passkeys and sign-ins from home skip the account's
  limit. Wrong two-factor codes have their own count: two free, then a wait that doubles with each
  miss, up to an hour, and the third miss emails the owner that their password may be known. A new
  **Strict account limits** switch (Settings → Proxy, Home network tab) makes home count like
  anywhere else, for setups where "home" can't be trusted. On the server, `bottleship unblock` and
  `reset-password` always get an admin back in.
- **Home-screen icons are stricter** (#499): a file named like an icon (`icon-final.png`) no longer
  opens without sign-in, and each app has a switch to turn the icon exception off.
- **serde_json 1.0.157** for three known flaws (#490), in Bottleship and Ghostship.

### What's new

- **Ping checks** on Status, beside TCP and DNS: **Add a check → A machine (ping)**, for a switch, a
  printer or a camera with nothing else to ask. It is up when the machine answers a ping. Bottleship
  uses Linux's ping socket for programs that aren't root, so the container needs no extra rights.
  Docker allows it as it is. **Podman needs one new line** in `bottleship.container`:
  `Sysctl="net.ipv4.ping_group_range=65532 65532"` (in the install guide now). Ubuntu 24.04 also
  needs a one-time setting on the computer itself (in the uptime guide). Where pings aren't
  allowed, the form says so.
- **The Uptime Kuma import brings ping checks over** as ping checks, instead of leaving them out.
- **What's new after an update** (#491). The first time each person opens Bottleship after an
  update, a short "What's new in version 0.0.3" window says what changed; **Got it** (or Esc) closes
  it until the next version. Admins and Co-Admins also see a **For admins** part. Someone who
  skipped versions sees up to three at once. **What's new** in the account menu shows every
  version's notes. It can be switched off for everyone in Settings → General, and by each person on
  their account page. Never shown on the sign-in, invite or setup pages, or on hosted sites. Without
  scripts it is a box at the top of the page.

### Themes

- **Default has a light side again** (#478): light grey, never white, for anyone who picks light or
  whose device is set to light. Dark stays as it was. App and menu colours are made darker on the
  grey where they need it, and Default gets the light/dark button like other two-sided themes.
- **Pirate, redone** (#478): a black-sailed ship under the moon, its flag and skulls, pages on an old
  sea chart, and a Captain's cabin colour set with the cabin's plank wall instead of open sea.
- **Gothic is a moonlit woodland**, painted for Bottleship: fog rolls along the ground, eyes
  open in the dark now and then, bats hanging in the branches fly a loop and come back when the
  pointer comes near, and a colony and a lone bat cross the sky. The moon shows tonight's real
  phase on the painted moon, and a faint veil behind the page keeps words readable. Each colour set
  turns the painting to its own colour. The castles, rose window and crow are gone.
- **Rainbow Vomit** (#478): new butterflies, in clouds at different depths, a new mirror ball, and a
  unicorn in the corner: poke it (or use the keyboard) and it turns queasy; poke it again and it throws
  up a rainbow in the colour set's colours. It never covers the page.
- **Punk** (#478): a flyer wall with circle-As sprayed, stencilled and stuck on, torn flyers, and page
  headings cut out like ransom notes (screen readers still read plain words).
- **Pride** (#478): dancers, a DJ, a march and a town.
- **Autistic Pride, redrawn** (#478): a cosy, quiet room under a neon infinity sign. Only the lamp's
  glow moves, slowly, and not at all with less motion.
- **App names fit their cards** in every theme.
- Gothic's woodland and Rainbow Vomit's unicorn were made by the project's owner. The other new
  pictures are public domain art. All are credited in `THIRD-PARTY-NOTICES.md`.

## 0.0.2 (2026-12-06)

The next alpha. Its theme is Ghostship at parity with Beszel and Scrutiny, together with the import
and icon work that was waiting for the next alpha.

### Ghostship

- **More readings**: swap, network and disk speed, use per container, each processor core, fans and
  batteries.
- **Busy alerts**: processor, memory, load and network, held for 10 minutes so a spike doesn't page you.
- **Alert limits for each machine**: warning and critical levels for disk, temperature, processor,
  memory, load and network; the standard limits when you set none.
- **Alerts for batteries running down**, storage pools and RAID arrays that aren't healthy, and
  network checks that keep failing.
- **Storage pools**: ZFS, btrfs and Linux RAID, read as files with nothing run.
- **Network checks from the machine** (`GHOSTSHIP_CHECKS`: port, web address, DNS), a heartbeat for an
  outside monitor and the count of waiting package updates, all set on the machine itself.
- **Limits** can be set for every machine at once, with the minutes a reading is held.
- **Graphs** for load, temperature, each disk and the busiest containers, over 1 hour, 6 hours, 24
  hours or 7 days.
- **Drive health** that leaves sleeping drives asleep, and eMMC wear.
- **Guides** for Unraid and TrueNAS SCALE (untested on those systems), and for showing a stand-in
  page when a whole machine is down.
- **A machines table** with disk, temperature, load and version, search, filter and sort, and a mark
  on any figure over its limit.

**Not built yet:** ping and certificate-expiry checks, fan alerts, hardware RAID cards, and Unraid's own
array state. The Unraid, TrueNAS SCALE and take-over guides have not been tried on real systems, and
the ARM image is untested until the dev Pi is available.

### What's new

- **Visitors' real addresses behind a Cloudflare tunnel** (#421). Through a tunnel, every visitor
  used to arrive as `cloudflared`'s one address, so one person's wrong passwords locked out everyone
  and "signed in from somewhere new" was blind. Settings → Proxy now notices the tunnel's address
  and offers to use Cloudflare's `CF-Connecting-IP` for visits from that address only. Anyone else
  sending the same line keeps the address Caddy sees, and tunnel visits still never count as at
  home. For your own Caddy blocks: `import bottleship_tunnel` and `{bottleship_visitor}`.
- **Cyberpunk boxes and buttons match the Neighborhood Nerd site**: the same four-step pixel corners, a
  stepped outline on cards, boxes and ghost buttons (brighter on hover), the violet gradient button in
  semibold, and no neon line under the top bar. The circuit-board background is unchanged.
- **Cyberpunk's circuit board is toned like the Neighborhood Nerd site**: the board's lines are fainter,
  the chips are drawn in the same lavender as the lines instead of bright violet, and the glows and the
  running lights along the foot are softer. The art is unchanged, and every colour set follows in its own colours.
- **Cyberpunk's circuit board can be set on the Look page**: how strongly the board lines, chips, glows
  and running lights show, and the chips' colour. The starting numbers are the site's own board, and
  Undo puts the last ones back like any other look choice.
- **Icons when you import apps** (#406): each app from a Homepage, Organizr or list import is matched
  to the icon library by its icon name or its own name, and the table shows the matched icon beside
  a box, ticked by default, to use it. An app's icon settings also take **a picture from a web
  address** (https, PNG or WebP, 256 KB or less, from the internet only), next to search and
  upload. Both follow the "download app icons" switch in General.
- **The import table fits** (#405): on a wide screen it shows every column instead of cutting the
  last ones off.
- **Install and update with `:latest`**: the Bottleship and Ghostship images are published with a
  `latest` tag next to their version tag, and the install guide pulls `latest`.
- **Every page can show your own HTML** (#464). Paste HTML, or upload one file or a zip, in a page's
  editor; it is shown inside the site's menu or full screen, always walled off from Bottleship
  (sandboxed: it can't see who is looking or change anything), with numbered versions and going
  back like subdomains.
- **Files from other sites are blocked unless you allow them** (#464), on pages and subdomains, so
  visitors aren't tracked by companies they never chose. The editor lists what was blocked; allow
  one site at a time after a warning (a stronger one for known trackers), or press **Keep it
  local** to download those files once and keep them with your page. Videos and maps from an
  allowed site wait until the visitor clicks. Subdomains already up keep the sites they used, and
  admins get a notification. The Privacy template lists the sites you allowed by itself
  (`{{outside services}}`).
- **Help for making a page with AI** (#464): **Make this with AI** and **Fix this with AI** give you
  a prompt to copy into any AI (Bottleship never contacts one), a downloaded version carries the
  rules as `AGENTS.md` for coding assistants, the guide is [Making a page with AI](docs/AI-PAGES.md),
  and `/theme.css` gives a page your site's colours and fonts.
- **Ready-made Homes** (#461): the **Sign in** and **Welcome** page templates. Sign in shows
  pictures from the Jellyfin or Plex libraries you tick on Settings → Homepage (fetched once a
  day, served by Bottleship) behind Bottleship's own sign-in box; Welcome holds your site's
  name, what you write about it, your sign-in message and the pages open to everyone. Any page
  can ask for the sign-in box with `<bottleship-sign-in>`.

### Changed

- **Boarding Pass** (#428): the invite that also makes a new member's accounts in apps, and a
  member asking for an app, now have a name. The invite form, the joining page, "Your apps" on the
  account page and Settings → App access say Boarding Pass; the Invites and App access pages keep
  their names.
- **No plugin library address by default** (#427): Bottleship no longer has a built-in address for
  an online plugin library, so it can never contact one unless `BOTTLESHIP_LIBRARY_URL` is set.
  Plugins come with the image (#426); the testers' guide no longer asks for a library address.
- **Gothic: the real moon, in tonight's phase.** The moon is brighter and looks like the real
  one, with its dark seas and bright craters where they are, and shows the moon's real phase each
  night (a crescent when it is a crescent, full when it is full; as seen from the northern half of
  the world). Its glow fades towards new moon.
- **Gothic: the bats are entirely black**, with no light outline.
- **Cyberpunk works in Firefox and LibreWolf.** Its boxes and secondary buttons were painted
  solid purple over their words there (their stepped outline used a Chrome-only feature); the
  outline is now drawn in a way every browser supports. Ultraviolet's menu is a bluer violet, not
  plum.
- **Your own Home is a page** (#464). Home picks a page for each kind of person, and any page can
  show your own HTML full screen, so the separate upload on Settings → Homepage is gone. A Home
  uploaded before moves over by itself as a page called Home, with its versions and the sites it
  used, and the Homepage screen picks it where it picked your own Home.

- **One set of names: Site, Page and Subdomain.** A site is everything at one domain, a page is
  anything read at the site's address, and a subdomain is an app or uploaded HTML on its own
  address. Screens and guides no longer call uploads "websites"; the README has a short Names
  section, and a test keeps the old word from coming back.
- **No Google in what visitors load.** The Email page lists your own server, Proton, Fastmail
  and Zoho first, then iCloud, Outlook and Gmail (sending through Gmail is your choice, and only
  Bottleship's server talks to it). The guides no longer suggest Google as a sign-in
  service, and the roadmap page uses the system's own fonts instead of Google Fonts. A check in CI
  keeps Google fonts, analytics and reCAPTCHA out.
- **The Mail guide explains Proton Mail Bridge's certificate** (#425): choose "Trust this server's own
  certificate", compare the fingerprint Bottleship shows with Bridge's, and what to do if Bridge's
  certificate changes. The option itself is unchanged; it hasn't been tried with Bridge itself yet.
- **Adding a machine is two steps: name it, start the file Bottleship shows.** The pairing code
  is in the quadlet file and the `docker run` command (`GHOSTSHIP_PAIR_CODE`), and Ghostship pairs
  itself on its first start; a restart never pairs again. A refused code is said once in
  Ghostship's log and not sent again. The authenticator QR code isn't part of setup any more:
  `ghostship qr` shows it when you want Bottleship to change what a machine allows (#444,
  options A and B).
- **"Forgot your password?" is counted per account as well as per address**: 5 tries in 15 minutes
  for the same account from one address, and 20 from one address in all. One person's tries no
  longer stop everyone sharing the address (#415, option 3).
- **A server setting for two-factor at home** (`BOTTLESHIP_SECOND_STEP=not-at-home`): from the home
  network, while Bottleship isn't online, an admin signed in with a password alone may use the pages
  that need two-factor. Environment only, ignored once online, logged and shown in Settings. See
  `docs/HARDENING.md` (#412).
- **Caddy sends safety rules with Bottleship's own pages** (HSTS for a year, Permissions-Policy, and
  same-origin opener and resource policies), on by default, with an Off switch on the Proxy page's
  More tab. Not on hosted websites or apps (#417).
- **Real pictures of every theme** (#469): the Look page shows a screenshot of Bottleship in each
  built-in theme and colour set (light and dark where there are both), and the theme in use large
  at the top. `scripts/theme-previews.sh` takes them again; a test fails when one is missing.
- **Report a problem** (#468): everyone signed in can send the admins a problem or a request
  (**Report to Admin**); admins read, reply and close them under **Settings → Reports**, and replies
  reach the person's Alerts and account page. **Report to Dev** opens the project's public tracker
  with only Bottleship's version filled in; admins choose who sees it. The "Something went wrong"
  page offers Report to Admin instead of pointing members at the server's log.
- **Notifications are called Alerts everywhere**, in the menu, pages and guides (`docs/ALERTS.md`),
  and the page moved to `/alerts` (the old address sends bookmarks on). What Suricata flags is now a
  **security alert**, so the two stay apart (#467).
- **Clearer words** (#467): the gate's messages say where to add an address, the members' menu is
  "Apps and pages", Settings has one name, two-factor has one name and short notices, form errors
  say how to fix them, raw server errors are labelled with a sentence on what to check, and long
  explanations on settings pages are folded under "How this works".
- **One Plain theme instead of eight**: Slate, Meadow, Blossom, Lavender, Ember, Tide, Sunshine
  and Cherry are now the colour sets of a single **Plain** theme, each still light or dark as each
  person likes. A site using one of them moves to Plain with that set by itself, so its colours
  don't change. The Themes page drops from 20 themes to 13 (#470).
- **The plugin library comes inside Bottleship** (#426): **Settings → Plugins → See the library**
  lists the plugins built into this version, and Bottleship never contacts another server for
  them. A plugin still does nothing until you get it and agree to what it asks for. The signed
  online library (either of two keys, #427) stays in the code, switched off.
- **The Themes page shows every theme as a full-width bar** with a small picture in its own colours,
  its own Apply button and Details for its colour sets. Themes keep their place whichever is in use,
  and the pictures don't change with the theme in use (#442).
- **Apps every board can show are now on the Dashboards settings page**, under "App integrations": the list,
  then the form to add or change one. There was a settings page of its own for them; there is one page for
  dashboards now. The "Board apps" menu item is gone, and the old address sends you to the new place.
- **Vibrant accent colours on the Look page.** The ready-made colours were pastel (on dark pages) or muddy
  (on light ones) and hard to tell apart. They are now full-strength and clearly different from each
  other, and still reach the 4.5 to 1 contrast the page needs. "Olive" is now "Lime", since the colour
  is no longer olive. Brown and Grey are unchanged.
- **Gothic's bats** cross the sky as a loose swarm, all heading left, each beating its wings in its own time. A
  small bat crosses the moon, and three bats roost under the crow's branch: when the pointer comes near,
  two take off, circle and come back, while the third sleeps on. With less motion, nothing moves.

### Fixed

- **Settings → Look fits a phone screen in Safari**: the theme cards were wider than an
  iPhone's screen.
- **Screen readers** no longer hear "{}" on each passkey's Remove button.
- **Code plugins run on Wasmtime 50.0.4** (#474): 14 security advisories against Wasmtime 49.0.7,
  published on 2026-12-04, are fixed. They let a plugin crash or stall Bottleship, or corrupt its
  memory, in rare cases.
- **Forgot-password blocks can be lifted**: when too many "Forgot your password?" tries stopped an
  address, the blocked list, its unblock button and `bottleship unblock all` now include it. Before,
  only the 15-minute wait could end it.

### Known limits

- **The security has not been independently reviewed yet.**
- Images are for x86 only, so a Raspberry Pi can't use them.
- People sharing one address are stopped together after five wrong tries. Behind a Cloudflare
  tunnel, turn on real visitor addresses (Settings → Proxy), or this covers every visitor.
- "Home network only" has been tried from one phone network, direct and through a Cloudflare
  tunnel. Other networks and proxies have not been tried.
- Touch dragging on a real phone and a real screen reader have not been tried.

**If you installed 0.0.1,** the images moved to `ghcr.io/theneighborhoodnerd/`: see "Updating" in
the [install guide](docs/INSTALL.md#updating-bottleship).

## 0.0.1 (2026-12-03)

The first version for a few testers. **Its security has not been independently
reviewed.** Findings from our own review that are not fixed here are planned for
0.0.2.

### What's new

- **Visitor map, the map look**: the world with each country shaded by its requests from
  GeoMetrikks, its numbers above and the countries' table below (country shapes: Natural Earth,
  public domain).
- **GeoMetrikks** (GilbN's visitor map) as an app connection, and a **Visitor map** board item:
  requests, visitors and countries over the last day, week or month, and the countries with their
  counts, as a list or a table. Countries and counts only, admins only to start. Guide:
  docs/GEOMETRIKKS.md.
- **Access log for GeoMetrikks** (Settings → Proxy → More, off by default, the Admin's): Caddy writes a
  log of visits for GeoMetrikks' map, without queries or headers, and leaving out addresses with a
  secret in their path (heartbeats); saved only if Caddy takes it. Path set by `BOTTLESHIP_CADDY_ACCESS_LOG`.
- **Posters on board items** (widget faces, part 4): Streams and Latest items can show "Cards with
  pictures", each line beside its poster from your Jellyfin or Plex. Bottleship fetches them while
  it reads the app and keeps them in memory only; viewing a board never asks an app for anything.

### Security

- A security audit of the whole project (#390): no critical or high findings. Fixed: usernames can't
  hold invisible characters (a name that looks exactly like someone else's); someone elsewhere can't
  push out a person's passkey sign-in or block their address that way; the Mail test button is the
  Admin's and counts with invite emails; turning two-factor on signs out other browsers; "admin pages
  only from home" covers Machines and Containers; the activity log is tidied hourly; heartbeat
  addresses are checked before the database; page picture names are encoded.
- The check that keeps an app's key off board items now also covers table cells (shown since the
  table look came in); a line showing the key there is dropped.

- **Network side panel** (Network plan, part 4): a device clicked on the map or in the Clients or
  Gear list opens beside the map, with everything its own page has. Without JavaScript the link opens
  that page as before.
- **Network map** (Network plan, part 3): Wi-Fi links are drawn dashed and cables solid, with a
  legend; an access point linked over Wi-Fi (mesh) shows it, as UniFi reports. Offline gear is greyed.
- **OpenDyslexic** among the fonts on Settings → Look, for readers with dyslexia. It ships inside
  Bottleship like the other fonts, so nothing is fetched from elsewhere. Choosing **Geist** there
  now saves too; before, the database refused it.
- **Air quality** (#116): a board item and an app tile for Open-Meteo's air quality at a place you
  connect: the air quality index (European in Europe, US elsewhere, or the one you choose) and what it
  means, the UV index, PM2.5, PM10, ozone, nitrogen dioxide and pollen. Only the place rounded to
  about 10 km is sent. Homarr's Air Quality items come over with the import.
- **Time-limited access** (#315): an invite can give the accounts it makes a number of days, counted
  from when each person joins (no end, 7, 30, 90 or 365 days, or a number from 1 to 3650). When the time
  is up the account is **locked**, never deleted: they can't sign in by any way (password, code,
  passkey, Jellyfin, Plex or another sign-in service), their open sessions end at once, and the apps
  behind the gate close. They are told "Your access has ended. Ask the admin who invited you." only after
  they have proved who they are. Admins never run out of access. The People page lists who is ending
  soon and who has ended, and an admin can give more time, remove the end, lock or unlock, each with the
  usual rank rule and a line in Activity. A member with a confirmed email gets one warning three days
  before. Admins can ask to hear when someone's access ends (the new "someone's access ends" alert).
- **App actions** (#116): an admin with two-factor can pause and resume everything in qBittorrent and
  NZBGet, and turn Pi-hole's blocking off (for 5 or 30 minutes, or until turned on) and on, from a board
  item's **Actions**. Each is asked after confirming it's you, sent once, and written in Activity with how
  it went; the Admin hears of a Co-Admin's. Only Bottleship's own integrations can act, not plugins'.
- **Tables on boards**: Downloads and Streams items have a **Look** setting, a list (as before) or a
  table with a column for each value and a total row. Streams can now also show what Tracearr sees
  playing on all its servers: who, on what, the quality, direct play or transcode, and how far along,
  with the number streaming and the total bitrate. Like Jellyfin's and Plex's, it starts admins only.
- **Home boards** (#116): anyone signed in can make a board their own home (**Make this my home**, under
  the board), and an admin can give a group a board in Settings → Homepage. A person's own choice comes
  first, then their groups', then the choice for their rank; a board they may not see is passed over.
- **App widgets for boards** (#116): downloads (qBittorrent, NZBGet), missing and queued media (Sonarr,
  Radarr, Lidarr), the newest media and what is playing (Jellyfin, Plex for playing), DNS blocking
  (Pi-hole), media requests (Seerr) and indexers (Prowlarr). Each app is asked only for what an item
  shows. Downloads and what is playing start with admins only. Homarr's import makes these items too. Names from Organizr with `&` or quotes in them are
  shown as they were typed.
- **Background pictures for boards** (#116): a PNG, JPEG or WebP up to 8 MB, on the board's settings
  page, seen by whoever may see the board. Cards stay solid enough to read on it. Pictures go into
  backups.

### Changed

- **Machines looks like every other menu item** when no machine with Ghostship is added yet: no
  dimmed icon and no slanted words. Ghostship is optional, so the menu shouldn't hint that something
  is missing. The tooltip still says what the page needs.
- **No more "Take off my menu" buttons** on Dashboards, Status, Network, Machines, Containers and
  Security. They were in the way once the menu was set up. Choose what is in your menu in the menu
  settings; nothing else about the menu changes.
- **Gothic's bats** cross the sky as a loose swarm, all heading left, each beating its wings in its own time. A
  small bat crosses the moon, and three bats roost under the crow's branch: when the pointer comes near,
  two take off, circle and come back, while the third sleeps on. With less motion, nothing moves.
- **Optional features, off by default** (#301): intrusion alerts (Suricata), Prometheus metrics,
  publishing from Git and contact forms each have a switch in **Settings → Optional features**
  (two-factor admins). A new install starts with all four off and hides them; one that already used a
  feature keeps it on. Switching a feature off hides its pages and menu entry, stops it working and keeps
  what it saved. Upload tokens for websites keep working with Git off.
- **No Google or YouTube search.** Search engines start with DuckDuckGo only. Google and YouTube
  engines, including ones added earlier or brought in from Homarr, are taken out on upgrade, and
  Settings and the import refuse them.
- **Importing from Homepage, Homarr or Organizr** (#296): the list has an **Add** column, ticked to
  start with, with **Tick all** and **Untick all**, instead of "Leave out". Addresses are checked
  while the file is read, and the import ends on a page saying what was added and what wasn't.
  An import skips addresses written as shortened or unusual numbers, and names on Bottleship's or
  Caddy's admin port that couldn't be looked up in time.
- A dashboard's editing pages have a **Delete** link (#296), to the same question as Settings →
  Dashboards.

### Fixed

- **The Caddy page says what "Write the file only" needs** (#422): it still asks Caddy's admin address to
  check the file, and the page, the error for a folder Bottleship can't write, and the Caddy guide now
  say so, including that the folder must be writable for the user Bottleship runs as.
- **Forgot-password blocks can be lifted**: when too many "Forgot your password?" tries stopped an
  address, the blocked list, its unblock button and `bottleship unblock all` now include it. Before,
  only the 15-minute wait could end it.
- An import with a slow or half-broken name server no longer runs out of time and stops half done
  (#296): it saves everything together or nothing.

### What's in it

- **Whole Homarr boards** (#261): the import reads Homarr's own database (1.0 and later) and makes its
  boards here, items where they were, without reading its accounts, keys or passwords. See
  [docs/IMPORT.md](docs/IMPORT.md).
- **Search** (#116): Ctrl or Cmd and K (or the top bar's magnifier) finds boards, what is on them, apps,
  pages and, for admins, settings; `!ddg cats` searches with a search engine (Settings → Search engines).
  It finds only what you may open, and works without JavaScript as a page.
- **More for dashboards** (#116): countdowns, a timer with Pomodoro, a notebook written in Markdown
  (admins can tick its boxes on the board), frames that show another page, the weather, news feeds
  together, and a calendar of what comes next from your apps. All are added with **Edit on the
  board**. Frames are off until you switch them on for a board, and only that board's frame
  addresses can load. A copy of an item now keeps who may see the original.
- **Newer base image:** Bottleship's and Ghostship's containers are built on Debian 13 instead of 12
  (image scan of 2026-11-25, #255), with current certificates and time zones.
- **Settings pages, redesigned** (design reviews #201 and #234): every page opens the same way (a
  heading, one or two sentences, the rest under "How this works"), each part is one card, empty
  lists say what to do next, and long choice lists come in groups. Proxy shows its four steps as
  cards marked Done or To do; Look chooses every theme the same way and has a colour picker;
  durations read "1 day"; the Email services are buttons. Checked against WCAG 2.2 AA with
  axe-core on all 35 pages.
- **Co-Admins and the Admin's own accounts** (security review of 2026-11-23): plugins,
  integrations, the watcher machine, Plex, Jellyfin, sign-in services, the proxy (Caddy, edge
  warnings, Pi-hole) and the proxy's key are the Admin's alone; on a machine the Admin added, a Co-Admin can't control
  containers or services, read logs or change what it allows. The Admin is told when a Co-Admin
  changes backups, app connections, metrics tokens or Git publishing. Settings and sign-in pages
  load no custom or plugin CSS.
- **Alerts keep room for what matters:** 10 of each place's 30 alerts an hour are kept for sign-in
  and Co-Admin alerts, so a flood of others (intrusion alerts included) can't crowd them out; one
  machine gets at most half of the intrusion alerts; and an alert that reached nobody gives its
  place back.
- **Logs explain common problems:** on a container's Logs page, a line like "address already in
  use" or "no space left on device" gets a short explanation under it: what it means and what to
  try. Bottleship knows 18 common ones, and a plugin can add more for its apps
  (`log-help/<key>.json`, see [docs/PLUGINS.md](docs/PLUGINS.md)). The same words every time;
  nothing is sent anywhere.
- **Tuwunel** (Matrix, #265): a tile with its accounts and rooms, and accounts for invites, made with a
  one-use registration token so a name someone already has is never touched. Checked with Tuwunel
  2.0.0. See [docs/MEMBERS.md](docs/MEMBERS.md).
- **Nextcloud Calendar:** a tile with the next two weeks of a Nextcloud calendar, repeating events
  included (Nextcloud works them out). Set-up: [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md).
- **EverShop** (plugin library): a tile with an online shop's orders, sales and today's orders.
  Sign-ins that hand out a token can now send it as `Bearer <token>` (`value` in a `login`
  sign-in, see [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md)).

- **More themes and colours:** two new themes, **Disability Pride** (the flag's straight, soft
  stripes) and **Autistic Pride** (the infinity sign in gold, rainbow or red), both calm and still;
  nine more flags in **Pride**; eight plain colour themes, light and dark; more colour sets in the
  other fun themes; and ready-made accent colours. Default's light side is now light grey, not
  white. The accent check now looks at the colour set you picked. Guide:
  [docs/THEMES.md](docs/THEMES.md).

- **A new logo:** the website's ship in a bottle, in the top bar, the browser tab and on a phone's home
  screen. An icon you chose stays. On narrow phones every button in the top bar stays on the screen.
- **A new Default theme:** the website's dashboard look. Dark is near-black with cobalt, violet and magenta;
  light stays light grey. A wide search field, a round account button, menu groups, and on Home a greeting,
  tiles that say whether each service answers, and, for an admin at home, the machine, uptime and activity.
  Geist is a new font choice. The other themes are as they were.
- **Gothic is torn cloth, Cyberpunk a real board** (#260, #267): every edge in Gothic is ragged, from the
  boxes, top bar, menu and page edges to buttons, fields, tabs and pop-ups, with broken thread for the
  dividing lines, in every colour set; the bats beat their wings. Focus rings stay whole and high
  contrast keeps plain boxes. Cyberpunk's background is one large circuit board with many kinds of part
  (chips, coils, connectors, capacitors) joined by routed traces.
- **Fun themes with scenes:** Gothic, Punk, Pirate, Cyberpunk, and the new **Rainbow Vomit** and
  **Pride** each draw a scene behind the pages, use their own typefaces, and come in colour sets
  (Pirate has a dark and a light ship; Pride has a day parade, a night club and 18 flags). The
  admin picks a set on Settings → Look; each person can pick their own on their account page.
  Scenes switch off for high contrast, less motion and forced colours. Guide:
  [docs/THEMES.md](docs/THEMES.md).

- **The admin menu is tidier:** four groups, **Site, Accounts, Server, System**. Pages, Users
  and Sign-in options have tabs; apps on the server are set up from Pages, like subdomains.
  Applying a theme is one step, with **Undo** in case it goes wrong. Some pages have new
  names: **Proxy**, **Email**, **General**, **Visitors** and **Tolkiens** (where program tokens
  live).

- **Sign in with other services:** AuthPortal, Pocket ID, Authentik, Keycloak, Google and any
  other OpenID Connect service; **sign in with Plex** (only people your server is shared with);
  and **passkeys** (a phone, a security key or this computer's fingerprint or face). One person
  can **link** a password, Plex and Jellyfin to the same account; linking is never automatic.
  Guides: [docs/OTHER-LOGINS.md](docs/OTHER-LOGINS.md), [docs/PLEX.md](docs/PLEX.md),
  [docs/PASSKEYS.md](docs/PASSKEYS.md).

- **Cloudflare** (Settings → Cloudflare): off, a **tunnel** (no ports opened on the router), or
  **direct** (Bottleship keeps your domain's address pointed home). Guide:
  [docs/CLOUDFLARE-TUNNEL.md](docs/CLOUDFLARE-TUNNEL.md).

- **Ghostship**, a small optional container for each machine: its readings (CPU, memory, disks,
  temperatures), a **container map** of what runs where, and a **host watch** that notices
  changed system files and failed SSH sign-ins. Guide: [docs/GHOSTSHIP.md](docs/GHOSTSHIP.md).

- **Network map** (Settings → Network): the devices your router, UniFi, Pi-hole and Ghostship can
  see, drawn as a map and a table, with names and makers filled in where they can be found. A
  device's page shows which services answer, and can **wake** it over the network through a
  machine that saw it. Guide: [docs/NETWORK.md](docs/NETWORK.md).

- **Security page:** **Suricata**'s alerts for admins, by device and port. When an app can be
  opened around the sign-in, the warning says whether anything was aimed at that door in the last
  30 days. Guide: [docs/SURICATA.md](docs/SURICATA.md).

- **More than one site** (Settings → Sites): one Bottleship can run several sites, each on its
  own domain with its own pages, look, name and "page not found" page (chosen on Pages). Visitors
  to a second domain see only that site; signing in there goes through your main domain, and
  Settings stays on the main domain. Users → Page access shows one site at a time. Caddy and
  Cloudflare get each site's domain. Guide: [docs/CLOUDFLARE-TUNNEL.md](docs/CLOUDFLARE-TUNNEL.md).

- **Machines watch more:** Ghostship shows graphics cards, **system services** (apps run directly
  by systemd, like Caddy or Plex) and **drive health** from SMART, and you're alerted when a drive
  says it is failing or has sectors it can't read. Settings → Machines now shows the set-up for
  **Podman** first, as a quadlet file, and the Docker command after it. Guide:
  [docs/GHOSTSHIP.md](docs/GHOSTSHIP.md).

- **Watching more:** widgets keep their numbers and draw them over time, and an **alert** can
  fire on any number. Uptime can check a TCP port or a DNS name, wait for **heartbeats** from
  jobs Bottleship can't see, and checks the certificates of the https apps it watches.
  Bottleship's own numbers are at `/metrics` for Prometheus, behind a scrape token. Integrations
  can read Prometheus numbers too.

- **Many more apps:** built-in integrations for Vaultwarden, Immich, Nextcloud, PeerTube, Invoice
  Ninja, NZBGet, qBittorrent, Audiobookshelf, Komga, Stash, Tracearr, Listenarr, Kapowarr,
  Bookshelf, Sportarr, Whisparr, UniFi Network, Grimoire, Logchef, Warpgate, Proxmox, Home
  Assistant, Forgejo and Gitea, Matomo, Ollama, OctoPrint, World Monitor, Glances and Netdata;
  news feed, weather and server health tiles. Bazarr, AdGuard Home and Transmission moved to the
  plugin library (a plugin whose reads send requests asks for that permission, and the install
  page lists each request).
  Tiles for apps that show private activity start admins-only.

- **Accounts in more apps:** an invite can also make the member's account in Immich, Nextcloud,
  Komga, PeerTube, Audiobookshelf, Seerr, Vaultwarden and Matrix, and a **Stalwart mailbox**.
  When a member leaves, their mailbox is locked, not deleted, so their mail is kept.

- **Import** your apps from Homepage, Homarr or Organizr (Settings → Dashboards). Guide:
  [docs/IMPORT.md](docs/IMPORT.md).

- **The plugin library** is signed with a new key, and Bottleship looks for it at
  `https://bottleship.tech/library`.

- **Code plugin logs say plainly why a call stopped:** "it did too much work in one call" or "it
  ran longer than 2 seconds", instead of the runtime's own words.

- **Far fewer disk writes when idle:** Bottleship no longer rewrites a database page every
  second while nothing is happening (measured on a Raspberry Pi 4: about 470 MB a day idle). Kinder
  to SD cards.

- **Fixed: memory grew with every sign-in.** Each password check uses a 19 MB block, and the
  C library kept the freed blocks: on a Raspberry Pi 4, 180 sign-ins took Bottleship from 39 MB to
  over 1 GB, enough to get it stopped on a 1 GB board. The image now tells the library to hand
  them back; the same test stays at about 21 MB.

- **Code plugins:** a plugin may bring a small program, run sealed off in a WebAssembly sandbox
  (no internet or files, 2 seconds and 32 MB per call, only the permissions you approved). It can
  react to events and draw blocks on pages. Unsigned code needs "Allow unsigned code plugins".
  Guide: [docs/PLUGINS.md](docs/PLUGINS.md#code-plugins).

- **The Standard theme is now called Default** (2026-11-18). Only the name changed; sites
  already using it stay on it.

- **Co-Admins and the Admin's tokens:** a Co-Admin may revoke a program token the Admin made, and
  the Admin gets a notification saying who did it (2026-11-18).

- **Free-space checks:** backups and restores check for disk space before writing (keeping 64 MB
  spare), and say plainly when there isn't enough instead of filling the disk.

- **Uptime and a status page:** every app, connection and website is checked each minute (real
  answers, not just an open port), with history, notifications when something goes down, and a
  public or members-only page at `/status` with the names you choose. Guide:
  [docs/UPTIME.md](docs/UPTIME.md).

- **Notifications** (Settings → Notifications): alerts to ntfy, Gotify, Discord or email, with a
  test button: certificates and domains about to run out, an admin signing in from somewhere new,
  many wrong passwords, failed or missing backups. Guide: [docs/ALERTS.md](docs/ALERTS.md).

- **Accounts in apps (onboarding):** an invite can also make the member's Jellyfin account; members
  can ask for one and an admin agrees (Settings → App access); deleting someone removes the app
  accounts Bottleship made. People see what each app is sent before joining. Guide:
  [docs/MEMBERS.md](docs/MEMBERS.md).

- **Bottleship's API:** tokens for programs (Settings → Tokens), each holding only the powers you
  tick (the same as plugins): read or change a collection's rows, read an app connection, and be
  sent events, signed. Guide: [docs/API.md](docs/API.md).

- **Publish from Git:** pushing to a Forgejo, Gitea or GitHub repository can publish a website's
  new version by itself, either from your build job with a **token** (Settings → Tokens: each
  token publishes one website and nothing else, shown once, revocable, logged) or by Bottleship
  fetching the branch when the Git server's webhook says you pushed. Guide:
  [docs/PUBLISHING.md](docs/PUBLISHING.md).

- **Contact forms:** a line that is only `{{contact form}}` on a page draws a form. Messages are
  kept in **Settings → Messages** and emailed to admins with a confirmed address (if email is set
  up). Spam is kept out without Google or any outside service: a hidden box only programs fill,
  a signed ticket in each form (no sending within seconds, or days later), five messages an hour
  and ten a day from one address, and link-heavy messages held apart and not emailed. Past 100
  messages a day, new ones are still kept but held; at most ten emails an hour. Works without
  JavaScript. Behind a proxy Bottleship doesn't know (a Cloudflare Tunnel, say), every visitor
  looks like one address, so the per-address limits apply to everyone together.

- **The official plugin library** (Settings → Plugins → **Check the library**): plugins checked
  and signed by Bottleship's makers, fetched only when you press the button and refused unless
  the signature and file check out. Goals now comes from the library instead of being built in
  (an installed Goals stays). Guide: [docs/PLUGINS.md](docs/PLUGINS.md).

- **Integrations** (Settings → Integrations): how Bottleship reads each app is now a small data
  file, not built-in code. Jellyfin, **Plex**, Pi-hole, Sonarr, Radarr, **Lidarr**, **Prowlarr**
  and **Bazarr** come built in, each with an on/off switch. A plugin can bring its own integration
  (it replaces the built-in one until the plugin is removed). Widgets can now show numbers in
  boxes, bars, and calendar days. Guide: [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md).

- **App connections** (Settings → App connections): set each app up once, its address (now
  `https://` too) and its key, with a **Check it** button. A saved key only ever goes to the
  address it was saved for. Apps with **their own certificate** (Proxmox, TrueNAS, UniFi…):
  Bottleship shows the fingerprint, you confirm it, and only that certificate is trusted.
  Widget tiles now read through connections (existing tiles moved over by themselves).
  **Capabilities:** the "This plugin wants to…" page lists what a plugin may do, in plain
  words, and nothing outside that list is allowed. **Events** (a member joined, an app went
  down, a backup finished…) are delivered to what may hear them. Guide:
  [docs/CONNECTIONS.md](docs/CONNECTIONS.md).

- **Edge security** (Connect to Caddy): Bottleship still refuses visits that don't come
  through your Caddy, and now **tells you**: a notice on the Settings overview and a list on
  Connect to Caddy (a visit straight to its port, your Caddy's key used from outside, a proxy
  in front of Caddy). **Make a new key** for Caddy without locking anyone out. **Daily
  self-tests** check Caddy replaces made-up details, each app behind the sign-in stays shut
  without one, and Caddy still runs Bottleship's settings. Apps now get a **signed**
  `X-Bottleship-User-Signature`, checkable with the public key at
  `/.well-known/bottleship-user-key`. **Pi-hole 6** can send home devices straight to Caddy
  with one button. nginx and Traefik are now "advanced, not supported". Guide:
  [docs/CADDY.md](docs/CADDY.md).

- **Collections** (Settings → Collections): small tables you fill in, like each month's
  donations, shown on pages with a line like `{{block donations}}`, on subdomains with
  placeholders like `{{bs:donations.raised}}`, and to a site's own scripts at
  `/data/donations.json`. They update as soon as you save a row. Choose who can see each one and
  who besides admins can change its rows; every row keeps its last 20 versions. Guide:
  [docs/COLLECTIONS.md](docs/COLLECTIONS.md).
- **Goals**, the first plugin that comes with Bottleship: a progress bar for donations or any
  other goal. Switch it on in Settings → Plugins.
- **Plugins** (Settings → Plugins): add themes, page templates and a look of their own from a
  `.zip` file. Bottleship first shows **"This plugin wants to…"**, built from the plugin's files,
  then installs it when you say so. Switch plugins off and on, or remove them. Plugins are data
  only: nothing in one runs as a program. Theme packages are now added here (each becomes a plugin
  with one theme). If a plugin's look hides the buttons: `/plugins-off` in your browser, or
  `bottleship plugin off all` on the server. Guide: [docs/PLUGINS.md](docs/PLUGINS.md).
- **Five more built-in themes** on Settings → Look: **Harbour** (harbour blue and sea teal,
  round corners, the rounded Nunito typeface; light or dark), **Gothic** (always dark: black and
  deep violet, rose-red links and old gold, the book typeface Literata), **Punk** (hot pink,
  black and safety yellow, square corners; light or dark), **Pirate** (parchment and ink, Literata,
  lantern light on dark screens) and **Cyberpunk** (always dark: neon cyan, yellow and magenta on
  near-black). Every one passes the same readability check as themes you add.
- **Safer sign-in:** five wrong tries now stop an address for a full 15 minutes after the last
  one (slow guessing used to be stopped for only about a minute). New
  `bottleship unblock <username>` for one account. A new password must differ from the one you
  have. Your account page shows your rank (Co-Admin, Power User…).
- **Container health check:** Docker now shows whether Bottleship is healthy
  (`bottleship healthcheck`).
- **Dashboards:** the editor never says a change was saved when it wasn't, keeps a new size when
  you press "Save tile", and undoes a resize that was interrupted.
- **Homepage:** deleting the page, dashboard, subdomain or app someone's Home showed puts their
  Home back to the default (a new page could otherwise take its place).
- **Uploading a subdomain's files** checks there is room on the disk first, and says how much is
  needed and free, so an upload can't fill the disk and stop every other save. A zip whose files
  share bytes (made by hand, never by a zip tool: a tiny upload that unpacks huge) is refused as
  damaged.
- **App gate:** signed-out visitors could reach a real page of a protected PHP or Java app with an
  address dressed up as an icon (`/index.php/favicon.png`). Now refused.

- **"Websites" are now called "Subdomains"** everywhere you read them (the sidebar, Settings,
  Home, maintenance, the activity log and the guides): a subdomain is a separate site with its
  own address, like blog.example.com. **Pages** keep their name. The addresses (`/sites`,
  `/admin/sites`) are unchanged.

- **Make the look yours, without CSS:** Settings → **Look** (was Theme) picks a theme, an
  **accent colour** (checked as you type, so words stay readable), one of three **fonts** that
  come with Bottleship (Atkinson Hyperlegible, Literata, Nunito), **corners** (square, small,
  round) and a **background picture** for the sign-in screen and public pages. **Preview** it
  first; nobody else sees it until you **use** it. Add more themes as **theme packages** (a `.zip`
  with a `theme.json`), checked for readable colours. **High contrast** left the theme list:
  everyone can now turn on **high contrast, larger text or less motion** for themselves on their
  account page. See [How Bottleship looks](docs/THEMES.md).

- **A real homepage:** Bottleship's own address is now **Home**, and **Settings → Homepage**
  says what it shows each kind of person: the sign-in screen (visitors, the default),
  **Bottleship Home** (your name, tagline, a welcome message and tiles for everything the
  person may open), **your own Home** (an HTML page or zip you designed, full screen, with
  undo), a page, a dashboard, or an app or website it opens straight away. Signed-in people
  always have Bottleship Home at `/home`. See [Your homepage](docs/HOMEPAGE.md).
- **Fixed:** signing in (and every other form) was refused in Chromium and Firefox when
  Bottleship was opened at a plain `http://` home address rather than `localhost`.

- **A new layout, like Organizr:** after signing in you land on **Home**, everyone gets one
  **sidebar** of icons (Home, Dashboards, then your pages, websites, apps and links, and
  **Settings** at the bottom for admins). Fold it down to icons, or on a phone slide it in from
  the side. Each person can switch **light, dark or follow my device** from the top bar. All
  admin work is now under **Settings**, grouped with short names and a menu beside every page
  (`/settings` leads there too). New **Branding** page: the name, a **tagline**, a square
  **icon** and an optional wide logo (the name and logo moved here from General). Until you
  choose, Bottleship shows its own logo. New **Sidebar** page: rename items, hide, reorder,
  add links, and give each item an icon: a built-in one, one you upload, or any of thousands of
  app icons from selfh.st (CC BY 4.0), downloaded when you pick one and kept in Bottleship (a
  switch in General turns downloads off). Everything also works with no JavaScript. Browser tab
  titles now read `Page – Name`.
  Links in the sidebar are for admins only until you choose who else sees them. A renamed
  page shows its new name in the sidebar at once, and a deleted one leaves nothing behind. The
  light/dark choice for visitors is a small cookie (listed in the privacy notes), and the button
  is hidden for themes that have one set of colours.

- **A new look:** admins get a **sidebar** with the admin pages in four groups
  (People, Content, Connections, System), and the menu now shows which page you
  are on. Rounded buttons, cards with soft depth and a gentle glow, and fresh
  Standard colours in light and dark. Paper, Midnight and High contrast keep
  their own colours. The admin home lists its pages in the same four groups.
- **Running your site:** an **announcement banner** (with an end date, for
  everyone, signed-in people or groups), a **"back soon" page** for a website,
  an app or the whole site (admins still get in), **private visitor counts**
  (no cookies, nothing personal kept) and a **note when a new Bottleship is out**
  (can be switched off). Apps that are down get Bottleship's "back soon" page
  from Caddy. See [Running your site](docs/RUNNING.md).
- **Invites for a whole club, and a members area:** an invite can now let in
  several people (1 to 50), as a link, a **QR code**, or a short **code to
  type**, and can be emailed when mail is set up. The Invites page shows how
  many have used each invite and who joined. See
  [A members area](docs/MEMBERS.md).
- **Email (optional):** connect a mail service on the new Mail page (presets for
  Fastmail, Gmail, iCloud, Outlook.com, Proton Bridge, Zoho, Stalwart and
  others), and send a test email. Only an admin signed in with two-factor can
  change it. See [Email in Bottleship](docs/MAIL.md).
- **Email addresses on accounts (optional):** set by the person or an admin,
  and confirmed by a link before Bottleship uses them.
- **Sign in with Jellyfin (optional):** connect Jellyfin on the new Jellyfin
  page; people sign in with their Jellyfin password (Jellyfin checks it), and
  get a User account the first time. **Import users from Jellyfin** adds
  everyone at once. No passwords are ever copied. See
  [Signing in with Jellyfin](docs/JELLYFIN.md).
- **Site polish:** a site description and logo (also the browser tab icon) on
  the Settings page, link preview cards for the sign-in page and public pages,
  a description for each page, `robots.txt` and `sitemap.xml` that name only
  pages open to everyone (and the same basics for hosted websites that have
  none), friendly "page not found" pages (Bottleship can show one of your pages),
  **Redirects** for old addresses, a **Privacy** page template, and on the
  account page **Download my data** and **Delete my account**. See
  [Privacy in Bottleship](docs/PRIVACY.md).
- **Forgot your password?:** a reset link by email, or "tell an admin" for
  people with no email address (shown to the Admin and Co-Admins, and emailed
  to them if mail is set up).

- **One container**, for x86. ARM (such as a Raspberry Pi) images come in a later release. See
  [Installing Bottleship](docs/INSTALL.md).
- **First-run setup:** you make the admin account. There is no default
  password.
- **Accounts:** ranks (Admin, Co-Admin, Super User, Power User, User), groups,
  and two-factor with recovery codes.
- **Invite links:** the normal way to add people. They choose their own
  username and password, and join as a User.
- **New passwords:** an admin can give another person a new password, which
  Bottleship makes. `bottleship reset-password` on the server is the way in when nobody can
  sign in as an admin.
- **Guessing limits:** five wrong tries from one address stop it for 15
  minutes. Admins can lift a block.
- **Activity log:** sign-ins, failed sign-ins, and admin changes, kept for a
  number of days you choose.
- **Websites:** upload a zip, keep 5 versions, choose who may see each one.
- **Dashboards** with app tiles and widgets (Jellyfin, Pi-hole and others),
  **pages** from templates, and **themes**.
- **Caddy:** Bottleship writes its part of your Caddy settings. Apps can be put
  behind Bottleship's sign-in (a login gate).
- **Home network or online:** Bottleship starts answering only devices at home.
- **Backups:** locked with a passphrase, daily if you want, and restored on a
  fresh Bottleship in the browser or with `bottleship restore`. See
  [Backing up Bottleship](docs/BACKUPS.md).

### Known limits

- **The security has not been independently reviewed yet.**
- People sharing one address (a household seen from the internet, a phone
  carrier) are stopped together after five wrong tries. Behind a Cloudflare tunnel this
  covers every visitor, because each one is recorded with the address of the machine running
  Caddy, and the "new place" alert can't tell visitors apart. A fix is planned for 0.0.2.
- No update notice during the alpha: the update check asks the project's private server, so
  it finds nothing. You'll be told about new versions; see "Updating" in the
  install guide.
- "Home network only" has been tried from a real phone network (5G), both on a direct route
  and behind a Cloudflare tunnel (see the lockout limit above). Other networks and other proxies
  have not been tried.
- Ghostship on rootless Podman: tried on one machine (dev-box), not yet on a Pi.
- **No ARM image yet:** 0.0.1 is published for x86 only, so a Raspberry Pi can't use it. The
  Pi 4 checks were last run on an earlier build, and the ARM build is put off until 0.0.2. Not tried on a Pi 4 with 2 GB or a
  Pi 5, and the Pi guide hasn't been followed from a blank card.
- Touch dragging on a real phone and a real screen reader have not been
  tried.
