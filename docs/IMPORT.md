# Moving from another app

Everything comes over on one page: **Settings → Server → Import**. Choose the app under **Import
from**, and the page shows what that app needs. A page that is still empty
(Status checks, Stacks, Dashboards and so on) has a link to the import that fills it, which
goes away once there is something on it.

| What | From |
|---|---|
| Apps, tabs and whole boards | Organizr, Homepage, Homarr |
| [Apps behind Caddy](#your-caddyfile) | Your Caddyfile |
| [Apps behind Traefik](#traefik) | A running Traefik 2 or 3 |
| [Users](#people) | Jellyfin, Plex |
| [Status checks](UPTIME.md#moving-from-uptime-kuma) | Uptime Kuma |
| [Stacks](#stacks-from-portainer) | Portainer |
| [Container alerts](#container-alerts-from-dozzle) | Dozzle |
| [Device names](#device-names-from-scanopy) | Scanopy |
| [Network map](#network-map-from-homelable) | Homelable |
| [Hosts' alert limits, network monitors, alert addresses](#setup-from-beszel) | Beszel |

In every case you first see what was found, and nothing is saved until you say so. The file
you upload is never kept.

## Found on your hosts

Bottleship looks at the containers on your paired hosts. Where the app you chose runs on one, it is
listed under **Found on your hosts**. This works for **Uptime Kuma, Homarr, Homepage, Portainer,
Dozzle, Homelable, Beszel** and **Caddy**.
Press **Import** beside one, and Bottleship fetches the app's own file from its host and shows
what is in it. You don't have to find the file or copy it to your computer.

- **Allow it on the host first.** Such a file can hold the app's passwords, so only someone on
  the host can: add `app_files` to `GHOSTSHIP_ALLOW` in Ghostship's settings there, and restart
  Ghostship. Take it out again when you are done, if you like.
- **The app isn't stopped or changed.** Ghostship copies that one file, Bottleship reads it, and
  both copies are deleted straight after. For Uptime Kuma, Homarr, Homelable and Beszel it also takes the newest
  changes, which they keep in a second file while they run.
- **Only these apps, and only that file.** Bottleship names the app, never a path: Ghostship has
  its own list of where each app keeps its file. A container labelled `ghostship.deny=app_files`
  refuses.
- It takes an admin who signed in with two-factor, and each one is written in Activity and in
  Ghostship's own log on the host. A Co-Admin can't read files from the owner's hosts.
- Files of up to 512 MB; a long Uptime Kuma history takes a while to copy.

**Not from a host:** Organizr has no fixed place for its file, and Scanopy keeps its list in
a database server, so those two are uploaded. So is an app that isn't in a container, one whose
image has another name, Uptime Kuma on MariaDB, and Portainer's stacks made from Git.

## Choose from a host

Beside each file box is **Choose from a host**, for a file that is on one of your hosts and not
in a container Bottleship knows. It lists the files that import knows by name, in one folder you
give Ghostship on that host. You pick one, confirm it's you, and see what is in it as with an
upload.

| For | It knows |
|---|---|
| Uptime Kuma | `kuma.db` |
| Homepage | `services.yaml` in a folder named `homepage`, or in the folder you gave or its `config` |
| Homarr 1.0 or later | `appdata/db/db.sqlite` |
| Caddy | `Caddyfile` |
| Portainer | `compose.yaml`, `compose.yml`, `docker-compose.yaml` and `docker-compose.yml` |
| Dozzle | `notifications.yml` in a folder named `dozzle`, or in the folder you gave or its `data` |
| Homelable | `homelab.db` |
| Beszel | `data.db` in a folder named `beszel_data` or `beszel` |

A file with another name isn't found, so upload it. That goes for what you save yourself too:
Organizr's page, Scanopy's list, Portainer's backup, the board of a Homarr before 1.0.

**It is off until you allow it on the host**, in the command or file that starts Ghostship there:

1. Add `import_files` to the words in `GHOSTSHIP_ALLOW`.
2. Give Ghostship the folder, read only:
   `--mount type=bind,src=/opt,dst=/import/opt,readonly,bind-recursive=disabled`. On Podman,
   and on Docker before version 25, write `bind-nonrecursive` in place of
   `bind-recursive=disabled`; in a quadlet:
   `Mount=type=bind,src=/opt,dst=/import/opt,ro=true,bind-nonrecursive=true`. Where that is
   enough, give it only the app's own folder, such as `src=/opt/caddy`.
3. Start Ghostship again.

- **It opens more than the one file you pick.** While it is allowed, every file in the table can be
  read from that folder, and compose files often have passwords in them.
- **It ends by itself** 24 hours after Ghostship started. Stopping and starting Ghostship on the host
  begins the 24 hours anew. An update made with **Update Ghostship** doesn't, and neither does a
  start after a crash or a power cut. Take the word and the folder out again when you are done.
- **Only those files, and only to read.** Bottleship gets a list, and asks for a file by a number
  Ghostship made up, never by a path. Ghostship doesn't follow links, doesn't look on other disks
  mounted inside the folder, and leaves out hidden files and folders and files with a second name
  (hard links). It refuses a folder it could write to.
- **It looks four folders deep**, for ten seconds at most, and says when the list may not be
  complete. At most 30 files and 120 lists an hour.
- Ghostship can't read a file its own account may not read. Upload that one.
- It takes an admin who signed in with two-factor. Each file is written in Activity, and each search
  and file in Ghostship's own log on the host. A Co-Admin can't read files from the owner's hosts.
- Copies are deleted straight after, on both sides. For databases it also takes the newest changes,
  which apps keep in a second file while they run.

## Your Caddyfile

Bottleship reads your Caddyfile and lists every site in it that leads to an app: its name, its
address, where Caddy sends it, and what asks for a sign-in now (Organizr, Authelia, authentik, a
password in Caddy, Bottleship, or nothing). Use the one Bottleship can already read, the one of a
Caddy container on a paired host, upload a file, or paste it.

Choose each time where the apps go: **the menu** (picked to start with) or a dashboard. Choose who
may open each one, untick what you don't want, and press **Add ticked apps**. Your Caddyfile
stays as it is. What Bottleship couldn't read is listed with its line: files brought in with
`import` aren't followed, for one.

**Leaving Organizr.** The next page lists the apps that Organizr's sign-in guards. Tick the ones
to switch and press **Show the changes**: in the Caddyfile, Organizr's lines make way for
`import bottleship_gate`, and nothing else changes. You see the old and the new file side by
side before you save it, Caddy checks the new one first, and the old one is kept
([Editing your Caddyfile](CADDY.md#editing-your-caddyfile)). This needs the Caddyfile that
Bottleship may change; for another file, the page shows the line to put in yourself.

## Traefik

Bottleship asks a running Traefik what it serves and lists every web address in it, whether it was set
up with container labels or with settings files. The list works like the one for a Caddyfile: untick
what you don't want, choose where the apps go and who may open them, and press **Add ticked apps**.

- **Traefik's dashboard must be on**, because Bottleship asks the same place the dashboard does
  (`/api/rawdata`). Give its address as this server reaches it, such as `http://traefik:8080`. If it asks
  for a user name and password, open **The dashboard asks for a password**. They are used once and not kept.
- **The import only reads.** Nothing in Traefik changes. To put Bottleship's sign-in in front of the apps, see
  [Using the Traefik you already have](TRAEFIK.md). The password hashes and other settings in Traefik's answer
  are never shown or kept.
- **What isn't in the list** is named under it with the reason: patterns (`HostRegexp`), an address where
  only a part such as `/api` leads to that app, redirects, apps that aren't running, and TCP or UDP.
- **Turn the open dashboard off again** if you only turned it on for this. With `--api.insecure=true` anyone who
  reaches port 8080 can read Traefik's settings.

## Apps and tabs

If your apps are already listed in another app, Bottleship can read that list so you
don't type every app again. On the Import page, choose the file and press **Read the file**.

You then see a table of every app the file lists, with its group, link and icon. Each app
that can be added has its box in the **Add** column ticked; untick the ones you don't want, or
use **Select all** above the table (without JavaScript: **Tick all** and **Untick all**). Choose where they go under **Add
them to**, and press **Add ticked apps** (above and below the table; pressing Enter in the
list does the same):

- **The menu** (where Organizr's tabs start: Organizr's tabs are a menu, not a dashboard).
  Each app becomes a link in the menu, in the file's order, and keeps who may see it. The
  menu has no headings, so groups only set the order. Arrange or rename the links afterwards
  under **Settings → Pages → Menu**. The menu holds at most 50 links.
- **A dashboard** (where Homepage's and Homarr's apps start), new or one you have. Each group
  becomes a heading on the dashboard, with its apps under it as app tiles.

**Icons.** Adding an app by hand looks the same way: the library by the app's name, then the
app's own favicon, and the app's page offers another try if neither worked. Bottleship also looks
for every app without an icon a minute after it starts and once a day. An app you chose the
standard icon for, or whose icon you left unticked in an import, keeps its letter. A menu entry or
dashboard item with no icon of its own shows the one the same app (the same address) has in the
other place. Nothing is downloaded while **Download app icons** is off.

In an import, Bottleship looks for each app's icon in the icon library it already uses (selfh.st),
using the icon name in the file with its `.png` or `.svg` ending taken off, or else the app's
name. For an app the library has no icon for, an `mdi-…` name in the file (Homepage's simple
symbols, with or without a colour such as `mdi-home-#ff8800`) gives the same symbol on a coloured
square; those are built into Bottleship, so nothing is downloaded. Otherwise it asks the app itself for
its own icon (its favicon): it reads the app's home page for the icon the page names, or else tries `/favicon.ico`.
Only that app's own address is asked, never another site, so apps on your home network work too.
A PNG, WebP, JPEG, or an `.ico` file that holds PNG pictures is kept. An SVG is drawn once as a PNG
and only that PNG is kept, because an SVG can carry scripts; one that only wraps another picture,
or is very heavy to draw, is not taken. A GIF or an old bitmap `.ico` isn't either. Each icon found
is shown in the **Icon** column (a favicon says "the app's own icon"), with a box ticked beside it: untick it to leave that app without an icon. Apps
with no match, and icons of other kinds in the file (such as `si-…` ones), show their name from
the file and get no icon; give them one afterwards in the app's settings, by search, by upload,
from a web address, or with **Icon of an app or site** (type the app's address, and Bottleship finds
its icon again, which is also the way to try again for an app that was off during the import).
All of this except the built-in symbols needs **downloading app icons** switched on in General; if
it is off the table says so and nothing else is looked for. What is found is kept in
Bottleship, so no address is needed again.

**Nothing is saved until you press that button**, and the file itself is never kept. The list
waits for 30 minutes; after that, upload the file again. Pressing it with something ticked uses
the list up.

The next page says what happened: how many apps were added and where, which weren't and why
(you left them out, say, or the table's own reason), and any heading that couldn't be made (a
group whose name is only blank characters; its apps are added without one). Everything is saved
together: if anything goes wrong while saving, nothing is added.

## Addresses and slow name lookups

Bottleship never connects to some addresses: its own back rooms and link-local addresses, such
as a cloud machine's `169.254.169.254`. While reading a file it looks every app's name up, many
at once, and shows an app that leads to such a place as skipped. It spends at most 5 seconds on
one name and 30 seconds on all of them, so a slow or broken name server can't make an import
fail. (With very many names that don't answer, expect to wait about half a minute.) An app whose
name wasn't looked up in time can still be added: the table says it wasn't checked yet, and the
last page lists it under **Added without a check**. Bottleship checks every address again each
time it connects to it.
Homarr's database import does the same and says how many addresses weren't checked in time.

Two kinds of address are skipped instead, by every import. One is a name on a port Bottleship
protects (Caddy's admin port, usually 2019, or Bottleship's own port) that wasn't looked up in
time: upload the file again once your name server answers. The other is an address written as a
shortened or unusual number, such as `127.1`, `0xc0a80105` or a number ending in a dot: write it
in the usual way in the file, such as `192.168.1.5`.

## Which file to upload

| From | The file | Groups |
|---|---|---|
| Homepage | `services.yaml`, in Homepage's config folder. | Homepage's groups. |
| Homarr 1.0 or later, its boards | Homarr's database, `db.sqlite`, in the `db` folder of its data (`appdata/db/db.sqlite`). Stop Homarr first, so the file is whole. See **Whole Homarr boards** below. | The boards as they are. |
| Homarr 1.0 or later, its apps only | The list of apps from Homarr's API. In Homarr, go to **Manage → Tools → API**, make an API token (choose **Read-only**; that's enough), then open the API documentation there, run **List all apps** (`GET /api/apps`) and save the answer as a `.json` file. | None: Homarr 1.0 keeps apps apart from boards and can't export a board, so the apps come in without headings. |
| Homarr before 1.0 | The board's file, such as `default.json` in Homarr's `configs` folder (the same file Homarr 1.0's own "import from before 1.0" takes). | Homarr's categories. |
| Organizr | While signed in to Organizr as an admin, open `https://your-organizr/api/v2/tabs` and save the page as a `.json` file. | Organizr's categories. Organizr's own pages, such as its Settings, and tabs you switched off are left out. |

Files of up to 256 KB are read, and at most 300 apps; a Homarr database of up to 64 MB.

## Whole Homarr boards

From Homarr's `db.sqlite` (1.0 and later), each board becomes a Bottleship board. You see what each
one becomes, and what is left out and why, before anything is saved. It needs an admin who signed in
with two-factor, because it adds app connections.

**Brought over:** where everything is, on every screen size (side rails become the outermost
columns of the first tab); tabs (up to five) and containers with their titles, inside one another
up to four deep, and whether they fold; the board's titles, colours, opacity and corners; apps with their description and the
address their status is checked at; clocks, calendars, notebooks (as Markdown), frames, feeds,
weather, air quality, countdowns, timers and bookmarks; search engines (but not Google or YouTube). Streams, downloads, requests, DNS
blocking, indexers and system health become Bottleship's own app news, one for each app,
with fewer choices than Homarr's.

**Also brought over:** the background picture, when it was uploaded to Homarr itself (PNG, JPEG or WebP
up to 8 MB), and app icons by name from the icon library Bottleship already uses, while downloading
them is switched on in General. Nothing is fetched from addresses in the file.

**Not brought over:** the logo and the browser tab's icon; Homarr's custom CSS, which is written
for Homarr's pages; a sixth tab, or a container nested deeper than four (what is in them goes
below the first tab's other items); items Bottleship
doesn't have yet, which the page names.

**Accounts, keys and passwords are not read.** Homarr's file holds them, so treat it like a password:
Bottleship reads only its tables of boards, apps, integrations and search engines, in memory, and
keeps no copy. Apps come
without their keys. Type each in under **Settings → Apps**; until then their items stay
empty. The weather's and the air quality's place is kept rounded to about 10 km.

Only admins see an imported board until you open it to others. Frames are off on it until you switch
them on in the board's settings. Importing the same file again makes another board, but uses the
apps, connections and search engines that are already there.

## Things to know

- **Keys and passwords aren't brought over.** A Homarr board keeps its apps' API keys and
  passwords in the same file; Bottleship reads only each app's name, link, icon and group
  (and, for Organizr, who may see each tab). A key or password can still sit inside a link
  itself, such as `http://name:password@nas.lan` or `https://app.lan/?apikey=…`: such an app
  is skipped, because everyone who sees its tile could read the link, and the table shows the
  link with the password or key replaced by "…". Add it by hand if the link is meant to be
  shared.
- **Who may see each Organizr tab is kept.** A tab for Co-Admins and above (Organizr's
  default) becomes a link or tile only admins see; Super Users, Power Users and users keep
  their rank; a guest tab is seen by whoever may see the dashboard or, in the menu, by anyone
  signed in (visitors see no menu). The table's **Who sees it**
  column shows this before anything is added.
- **Apps with no group come first**, above the first heading, so none lands under another
  group's heading.
- **The public address is used first.** Homarr before 1.0 has an "external" address and
  Organizr a "local" one besides the main one; the one people open from outside wins.
- **Some apps are skipped**, and the table says why: no web address (an Organizr tab with only
  a path such as `/radarr/`, say), a password or key in the link (see above), an address Bottleship
  doesn't accept for a tile or never connects to (see above), or a Homepage variable
  (`{{HOMEPAGE_VAR_…}}`).
- **Icons are matched by name only.** An icon the library doesn't have under that name, an
  `si-…` icon, or a full address, is not brought over: the table shows what the file
  said, and you can add the icon to that app afterwards.
- Organizr's full backup can't be read: it holds every password and key, so use the file above
  instead.

## People

Organizr's users usually sign in with Jellyfin or Plex. Connect Jellyfin or Plex under
**Settings → Sign-in options** and press its **Import users** button. Once connected, the same button is also on
the Import page and on **Settings → Users**. Everyone there gets an account. No passwords
are copied. See [Jellyfin](JELLYFIN.md) and [Plex](PLEX.md).

## Stacks from Portainer

Upload Portainer's backup (in Portainer: **Settings → General → Back up Portainer**, without a
password) or one stack's compose file. The backup holds every stack made in Portainer itself, with
its variables. Stacks from Git, and ones made outside Portainer, aren't in it.

Give each stack a name and a host and open it in the stack editor. Where the host runs Docker it
stays a compose stack; where it runs Podman it is converted to quadlets. The editor's own review
and checks follow, so nothing is written or started by the import itself. Stop the stack in
Portainer before you start it here: two copies can't use the same ports.

It needs an admin signed in with two-factor and a host that lets Bottleship read and write stacks
(see [Ghostship](GHOSTSHIP.md)). Of the backup only the compose files and their variables are read;
Portainer's users, registries, keys and database are passed over.

## Container alerts from Dozzle

Upload `notifications.yml` from Dozzle's data folder. Dozzle writes its conditions in a small
language; Bottleship has choices. The shapes Dozzle's own examples use come over: a container's
name, image or label; a log line's level, text or stream; processor and memory limits; and what
happens to a container. Anything else is listed as left out, so you can make it by hand. Waits are
rounded up to the next one Bottleship offers. An alert paused in Dozzle starts paused.

Where Dozzle sent its alerts isn't brought over: choose that under **Settings → Alerts**.

## Device names from Scanopy

While signed in to Scanopy, open its address followed by `/api/v1/hosts?limit=0`, save the page and
upload it. Each named host is matched to a device on Network by its hardware address, or by its IP
address if Scanopy never saw one. A name you gave a device in Bottleship always stays.

## Network map from Homelable

Under **Settings → Import**, choose **Network map from Homelable**, or let the host's Ghostship
bring the database (above; the Homelable *backend* container). Two files work:

- **The database**, `homelab.db` in Homelable's data folder. Devices are matched to Network by
  hardware address (by IP address where Homelable has none), and your first network canvas gives
  their places on **My diagram**, shrunk to fit. Fetching it from a
  host needs that host's Ghostship at this version or newer.
- **The YAML export**. It holds no hardware addresses and no places, so devices are matched by IP
  address only, and a type or line label shows only for a device already on **My diagram**.

You see what would change before anything is saved. Names, types, places, labels and notes you
set in Bottleship stay. A link label comes over where Homelable's link is a line Bottleship already
draws. A link that is no such line becomes one of your own links on the **Hardware Map**, when both
ends are devices on Network. A device's notes come over where it has none here, cut at 1,000
characters; only admins see them. **Not brought in:** other canvases and racks, and links to things
that aren't on Network. The page counts what is left out.

## Setup from Beszel

Choose **Beszel** under **Import from**. If Beszel's hub runs on a host with Ghostship, press
**Import** there: that brings its newest settings too, and Beszel keeps running. It needs that host's
Ghostship at this version or newer, and the database in its usual place (`/beszel_data/data.db`).
Otherwise choose `data.db` from your computer. While Beszel runs, most of its data is in a second file
beside it, so stop Beszel before you copy `data.db`, or take it from one of Beszel's own backups.

You see everything before it is saved, and leave out what you don't want:

- **Alert limits**, for each host: processor, memory, disk, temperature, load and network traffic.
  Beszel has one limit; Bottleship has a warning and a critical one. Beszel's becomes the warning, and
  the critical one is suggested. Hosts are matched by name, and you can choose another. Where two
  accounts in Beszel had a limit for the same thing, the lower one counts.
- **Hosts that aren't in Bottleship yet.** Beszel's agent can't talk to Bottleship, so each host needs
  Ghostship. Its limits are kept, and used when you add a host with the same name (or pair one that
  gives it as its host name).
- **Network monitors** become status checks. Bottleship checks once a minute at most. One it already
  checks isn't added again.
- **Where alerts are sent**: ntfy, Gotify, Discord, Slack and email. Each gets the alerts a new place
  starts with; change them under **Settings → Alerts**. Tokens are kept locked and never shown.

**Not brought over:** past readings, accounts and passwords, quiet hours (set those under **Settings →
Alerts**), services Bottleship can't send
to, and alerts with no limit here (the page names them). A host going offline is alerted anyway.

It needs an admin signed in with two-factor, and everything is saved together or not at all.

## What isn't brought over

Passwords, API keys, and the other app's own settings, theme and homepage items. Set those up
again in Bottleship.
