# Moving from Homepage, Homarr or Organizr

If your apps are already listed in another dashboard, Bottleship can read that list so you
don't type every app again. Go to **Settings → Dashboards → Import from Homepage, Homarr or
Organizr**, choose the file, and press **Read the file**.

Uptime checks from Uptime Kuma come in on the Status page instead: see
[Moving from Uptime Kuma](UPTIME.md#moving-from-uptime-kuma).

You then see a table of every app the file lists, with its group, link and icon. Each app
that can be added has its box in the **Add** column ticked; untick the ones you don't want, or
use **Tick all** and **Untick all** (no JavaScript needed). Pick a dashboard to add them to
(or a new one), and press **Add ticked apps** (above and below the table; pressing Enter in
the list does the same). Each group becomes a heading on the dashboard, with its apps under it
as app tiles.

**Icons.** Bottleship looks for each app's icon in the icon library it already uses (selfh.st),
using the icon name in the file with its `.png` or `.svg` ending taken off, or else the app's
name. Each one found is shown in the **Icon** column, with a box ticked beside it: untick it to
leave that app without an icon. Apps with no match, and icons of other kinds in the file (such as
`mdi-…` ones), show their name from the file and get no icon; give them one afterwards in the
app's settings, by search, by upload or from a web address. This needs **downloading app icons**
switched on in General; if it is off the table says so and no icon is looked for. Nothing is
fetched from addresses in the file: only icons from the library, by name, which are then kept in
Bottleship.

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
blocking, indexers, Tracearr and system health become Bottleship's own app news, one for each app,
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
keeps no copy. App connections come
without their keys. Type each in under **Settings → App connections**; until then their items stay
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
  default) becomes a tile only admins see; Super Users, Power Users and users keep their
  rank; a guest tab is seen by whoever may see the dashboard. The table's **Who sees it**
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
  `mdi-…` or `si-…` icon, or a full address, is not brought over: the table shows what the file
  said, and you can add the icon to that app afterwards.
- Organizr's full backup can't be read: it holds every password and key, so use the file above
  instead.
