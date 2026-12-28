# Writing an app integration

An integration tells Bottleship how to read one app for a dashboard widget. It is a single JSON
file, `integrations/<key>.json`, and it is **data, not code**: it picks from a fixed menu of
sign-in styles, readers, line shapes and word templates, and Bottleship's own engine does the
work. Anything outside the menu is refused when the file is read.

The ones built into Bottleship are in the repository's `integrations/` folder (Jellyfin, Plex,
Pi-hole, qBittorrent, Transmission, Seerr, Sonarr, Radarr, Lidarr, Prowlarr,
OpenWrt, UniFi Network, Whisparr (v2 and v3), Sportarr, Bookshelf, Kapowarr, Listenarr, Komga, Stash,
Audiobookshelf, Vaultwarden, NZBGet, Immich, Nextcloud (and its calendar), PeerTube, Invoice Ninja, Tuwunel, Grimoire,
Logchef, Warpgate, Proxmox VE, Home Assistant, Forgejo or Gitea, Matomo, Ollama, OctoPrint, World Monitor, Glances, Netdata, Prometheus, Grafana, ReCasaOS, Frigate, FreshRSS, Dockhand, Youtarr, a news feed, the weather and the air quality): copy one to start. AdGuard Home signs in with its username and password
in the **User name** and **Password** boxes.

**Bazarr and AdGuard Home moved to the plugin library** (step 45g), which comes with Bottleship
(#426): get them from Settings → Plugins → See the library. No internet is needed. An install that already used one keeps it: Bottleship installs the
library's plugin for it when it starts after the upgrade (switched off if you had switched the
built-in one off), and the activity log says so. Transmission stays built in: its reads post to
the app, which only Bottleship's own files may do.

### The key each app needs (step 45)

The forms show each app's own boxes. Every app's boxes, and where that was read, are in
[SIGN-IN.md](SIGN-IN.md).

For Sonarr, Radarr and the other *arr apps, and how to run them with a VPN, see [ARR.md](ARR.md).

| App | Key | Notes |
|---|---|---|
| Whisparr | API key (Settings → General) | Pick **Whisparr (v2)** or **Whisparr (v3)** to match yours; the wrong one says the answer isn't what that app sends. |
| Sportarr, Bookshelf | API key (Settings → General) | |
| Kapowarr | API key (Settings → General) | Sent as `?api_key=` in the address, Kapowarr's own way, so it can show up in Kapowarr's or a proxy's access logs. |
| Listenarr | API key (Settings → General Settings → Authentication → API Key (Server)) | Turn on **authentication required**, or anyone who can reach Listenarr can read it without a key. |
| Komga | An API key (your account → API keys; Komga 1.21 or newer), or a user's email address and password | |
| Mastodon | None for most servers. One that shows its numbers only to signed-in people needs an access token (Preferences → Development) | Version and active people. **Mastodon (with admin reads)** also shows reports and sign-ups waiting and needs `admin:read:reports` and `admin:read:accounts`. See [MASTODON.md](MASTODON.md). |
| Matrix (Tuwunel 2) | An admin account's access token (from an admin's client, or `POST /_matrix/client/v3/login`). Log that session out and the key stops working, so use one made for this. | Shows accounts (deactivated ones not counted), rooms and the server's version. **Don't add a Tuwunel as Synapse:** the numbers would read, but making accounts would fail with a warning, because Tuwunel answers differently. |
| Stash | API key (Settings → Security; needs a username and password set first) | |
| Audiobookshelf | An API key (Settings → API Keys; 2.26 or newer) for an **admin** user | "Listening now" needs an admin's key. |
| Vaultwarden | The admin token (`ADMIN_TOKEN`) | Read every 10 minutes: Vaultwarden allows 3 admin sign-ins, then one more each 5 minutes, and your own admin sign-ins from the same address share that. Use one Vaultwarden tile. |
| NZBGet | The name and password of its **restricted user** (Settings → Security: RestrictedUsername, RestrictedPassword); it has no API key | The restricted user can read status but not change settings. |
| Immich | An API key of an **admin** with only **server.statistics** and **server.storage** (account settings → API keys) | |
| Nextcloud | Best: pick **Nextcloud (server info token)** and use the token from Settings → System (serverinfo); no admin password needed. | **Nextcloud** (with an admin's user name and password) is only needed for making accounts (step 45d). Nextcloud lets only the real password make or disable users, not an app password (tried on 35.0.4), so use an admin made just for Bottleship. |
| PeerTube | None: its server statistics are public. | |
| Nextcloud Calendar | The user name and an app password of a Nextcloud user made just for Bottleship (Personal settings → Security → **Create new app password**). Share the calendar with that user, read-only. | The connection's address is the calendar's address *as that user sees it*: sign in to Nextcloud as that user, open Calendar, and use the shared calendar's ⋯ menu → **Copy internal link** (it looks like `https://cloud.example.org/remote.php/dav/calendars/<that user>/personal_shared_by_<you>/`). Shows the next two weeks, read every 5 minutes; Nextcloud works out repeating events itself. An app password can do everything its user can, so never use your own. The tile starts admins-only. |
| Stalwart (mail) | An API key of an account made just for Bottleship, with no password and allowed only from Bottleship's address. Two kinds: **Stalwart (mail)** (can only make mailboxes) and **Stalwart (mail, locks automatically)** (also changes accounts). | Counts mail domains (needs only `sysDomainQuery`). Set **Account domain** to the mail domain. The set-up, what the key can do and the steps after a leak are in [MEMBERS.md](MEMBERS.md#stalwart-mailboxes). Use `https://`, or an address on your own network: the connection page warns about plain `http://` to anything else. |
| Invoice Ninja | An API token (Settings → Account Management → Integrations → API tokens) | Shows what's owed in each currency, over all time. |
| Grimoire (1.x) | None: Grimoire 1.x answers reads without a key. Leave the key empty. | Shows bookmarks in all, unread and read later, and the five newest (a bookmark without a title shows its address). **Keep it private:** Grimoire's own setup listens only on the machine itself. For Bottleship to reach it, it has to listen on a private network, and then nothing protects it: anyone who can reach it can read and change your bookmarks. Keep it on a private network that only Bottleship and your devices share, put it behind Bottleship's gate, and never open it to the internet. |
| Logchef | A service token (Administration → Service Tokens: make a service account, then a token). Least access: only the **alerts:read** scope (the "Read-only" preset also works, with more than it needs). | Add the service account to the teams whose sources your alerts watch (**Manage teams**, role Member), or it sees no alerts. Shows how many alerts are firing now and lists them (paused alerts aren't counted), and how many alerts are set up. If both are 0, the service account is probably in no team. The alerts:read scope also lets the token read each alert's query and the webhook addresses it notifies; Bottleship never shows them, but treat the token as a secret that can see them. |
| Pi-hole (6) | An app password (Settings → Web interface / API) | The tile shows what was blocked. The same connection puts devices on the network map (Settings → Network settings): Pi-hole's device table, and its DHCP leases if it hands out addresses. With DHCP off there are no leases and no error. If Pi-hole refuses the leases, the tile and device table still show. See [NETWORK.md](NETWORK.md), "Pi-hole". |
| HealthLog | None, and none is stored. | No data tile: HealthLog's only REST key is a full-access sign-in to medical records, so Bottleship never keeps one. Add HealthLog as a plain app tile, then on Settings, Uptime set its page to `/api/health` and its word to `ok`, so a HealthLog saying "degraded" counts as down. |
| Warpgate | An API token (sign in as a user, Profile → API tokens, expiry a year, renewed then) of a user whose only admin role allows **View sessions**: make that admin role, then a user `bottleship-tile` with it and no access roles. | Address is Warpgate's web port (`https://warpgate:8888`); pin its own certificate ([CONNECTIONS.md](CONNECTIONS.md)). Shows who is connected to which server (never from where), failed sign-ins, blocked addresses and locked accounts. **It can also read** every user's name and description, roles, targets and their addresses, Warpgate's settings and its own SSH public keys. It can't read recordings, anyone's passwords, keys or one-time codes, or LDAP and secret settings. Treat it as a secret that can see the user list. An expired token shows as "refused". |
| Proxmox VE | `bottleship@pve!tile=<secret>` (an API token, **Privilege Separation on**). Datacenter → Permissions → Roles: add `BottleshipTile` with only `VM.Audit` and `Datastore.Audit`. Users: `bottleship@pve` (no password needed). API Tokens: `tile`. Permissions: give the token **and** the user `BottleshipTile` on **`/vms`** and on **`/storage`**, never on `/`. | Or by command: `pveum user add bottleship@pve`, `pveum role add BottleshipTile --privs VM.Audit,Datastore.Audit`, `pveum user token add bottleship@pve tile --privsep 1`, `pveum acl modify /vms --tokens 'bottleship@pve!tile' --roles BottleshipTile` and `--users bottleship@pve`, and the same for `/storage`. Address `https://pve:8006`; pin its certificate. Shows each node's name and state, guests running and in all (templates not counted) and storage use. **It can still read** each VM's and container's settings, backup and ISO names, and network interface names. A role on `/` would also show users and their emails, which is why it isn't used. Node memory and disk aren't shown: the Ghostship server health tile covers the machine. |
| Home Assistant | **None, and none is stored.** Add it as a plain app tile with an uptime check (health page `/manifest.json`). | Home Assistant's only API key is a token with all of its user's rights (it can unlock doors), so Bottleship never keeps one. **Optional numbers** (updates waiting, lights on, lights not answering): in `configuration.yaml` set `prometheus:` with `requires_auth: false` and `filter: include_domains: [update, light]`, then leave the key empty. **Read this first:** that export is readable by anything that can reach Home Assistant's own port (usually `:8123`, often on the host's network), including your lights' names and how many are on, which says whether someone is home. Bind port 8123 to localhost or a private Docker network so only Caddy can reach it, and give the connection the address of the Caddy site (not `ha:8123`), or the rule below protects nothing. Lights on counts lights that report a brightness; lights that are only on or off aren't counted (Home Assistant's export has no on/off number for them). See the Caddy rule under this table. |
| Forgejo or Gitea | The **metrics token**: in `app.ini`, `[metrics]` `ENABLED = true` and `TOKEN = <long random>` (or `FORGEJO__metrics__TOKEN` / `GITEA__metrics__TOKEN` in Docker). | The token opens only the counts: repositories, open issues, accounts, organisations (no version is shown). Keep `ENABLED_ISSUE_BY_REPOSITORY` and `ENABLED_ISSUE_BY_LABEL` off (the default), or `/metrics` also lists repository and label names. |
| Matomo | A token of a user `bottleship` with **view** access to the sites to show: Personal → Security → Create new token, with **"Only allow secure requests"** ticked. | Bottleship posts the token, never puts it in an address. Shows visits and page views today, and up to five sites. **View access also reads the visitor log** (each visit's address, pages and device). To close that, turn on "Disable visits log & visitor profile" for each site shown (Websites → Manage, or for all sites in General settings); the tile doesn't need it. And anonymise visitors' addresses (Privacy → Anonymize data). |
| Ollama | None. | Ollama has no sign-in at all: anyone who can reach its port can use and delete models, so keep it on a private network. Bottleship only reads: models installed and what is loaded now. |
| OctoPrint | An application key (Settings → Application Keys) of a user in a group with **only Status**: Settings → Access Control → Groups. | The default "Read-only Access" group can also download files and see the webcam; a Status-only group can't. Shows Printing, Ready or Offline, and while printing a bar, the time left and the file name (never who started it). |
| World Monitor | None. | Shows how fresh its data feeds are. A fresh install without its seed scripts run shows most feeds missing. |
| Glances (4 and 5) | None, or the user name `glances` and its password when Glances has one (4: `--password`; 5: `password` under `[outputs]` in `glances.conf`). | In Docker, Glances sees the host's disks only with the host's file systems mounted in. For machines Bottleship runs on, Ghostship is the way; this is for machines that already run Glances. Glances 5 answers only its own machine unless started with `-B 0.0.0.0` (or `bind_address` in `glances.conf`). |
| Frigate (tried on 0.16.2) | The name and password of a Frigate user; one with the **viewer** role is enough. Address: `https://server:8971`. | Port 8971 has a certificate Frigate made itself: open **More options** and tick **This app uses its own certificate (https)** when adding it. Frigate makes a new one each time its container is made again (an update, say), and Bottleship then asks you to confirm it again; give Frigate a certificate of your own to avoid that. Port 5000 has no sign-in; use it only where nobody else can reach it, with both boxes left empty. Shows which cameras are online and what they saw last. To be told when something is in a zone, edit the connection and tick zones under **Alerts for zones**. |
| ReCasaOS (0.5.285 or later; tried on 0.5.339) | A **Read only** token from the AI access card (see below). Address: ReCasaOS's web page, such as `http://server`. | Shows processor, memory, network speed and the free space of each volume. |
| Netdata | None. | The agent's port (`19999`) must be reachable from Bottleship. **Keep it private:** Netdata's read API needs no key and shows the whole machine, so only Bottleship and you should reach that port. Shows its own alerts, processor, memory and root disk. |
| Speedtest Tracker | An API token (profile → API tokens, ability **results:read** only). | Shows the latest download, upload and ping, the last 24 hours and 7 days (average, best, worst) and a graph of the download. The address is the app's own. |
| Paperless-ngx | An API token of a user who can only view documents (Profile → API token), or that user's name and password. | Shows how many documents there are and how many wait in the inbox. |
| Traefik | None, or a name and password if its API sits behind basic auth. | Shows routers, services and the routers with errors or warnings. Traefik's API (`api@internal`) must be reachable from Bottleship and not from the internet. |
| WUD (What's up, Docker) | WUD 9 and newer: a personal API token with read access, or a user's name and password. Older ones may need nothing. | Counts the containers WUD watches. |
| Dockhand (tried on 1.0.62) | **None.** Leave the key empty. Address: Dockhand's web page, such as `http://dockhand:3000`. | Shows containers running and not running, stacks, containers with an update waiting, and any Dockhand environment (Docker host) that is not answering. Read from Dockhand's metrics page, which is off until you set `EXPORT_METRICS=true`; it is open to anyone who can reach Dockhand when its sign-in is off, and otherwise needs `EXPORT_METRICS_PUBLIC=true` too (see below). |
| Youtarr (tried on 1.97.2) | A **status key**: in Youtarr, Settings → API keys, make a key with the role **status_read** (Youtarr shows it once). Address: Youtarr's web page, such as `http://youtarr:3011`. | Shows channels followed, videos on disk, the space they use, whether downloads are paused by Youtarr's storage limit, downloads in progress, the last run (how many downloaded and failed) and the three newest downloads. A status key can only read Youtarr's status summary: tried against a real Youtarr, it was refused on its settings, its channel list and the download route. The summary has titles of recent downloads, so the tile starts admins-only. |
| Prometheus (tried on 3) | None, or a name and password if it asks for one. Address: its web page, such as `http://prometheus:9090`. | Shows how many targets are up and down and how many alerts are firing. The **Graphs** tab under Status draws anything it keeps. |
| Grafana (tried on 13.0.2) | The token of a **service account** (Administration → Users and access → Service accounts); the role **Viewer** is enough. A Grafana user's name and password work too. | Shows how many dashboards there are and how many alerts are firing. The **Graphs** tab under Status draws its panels, whatever they read from, and asks the Prometheus behind it. |
| FreshRSS (1.31) | Your FreshRSS user name and the **API password** from your profile (not the one you sign in with); Bottleship asks FreshRSS for its own key every time it looks. | Shows unread articles, how many feeds have something new, how many feeds there are, and the five newest unread articles. Only reads: nothing is marked read. In FreshRSS turn on **Allow API access** (Settings → Authentication) and set the API password first. |
| Archive Team Warrior | None. Address: the Warrior's web page, such as `http://warrior:8001`. | Shows its status, project, items in progress, finished and failed, download speed and broadcast message. Plain `http://` only. |
| Wazuh | The name and password of a Wazuh API user (read-only). | Shows how many agents are connected, disconnected or never connected. |
| Stock price (Yahoo Finance) | A stock symbol, such as `AAPL`. Address: `https://query1.finance.yahoo.com`. | Shows the latest price and the day before. An unofficial interface that may change; one connection per symbol. |
| Minecraft server (mcsrvstat.us) | The server's name, such as `play.example.org`. Address: `https://api.mcsrvstat.us`. | Shows online or offline, players and version (Java servers). |
| Latest release (GitHub) | `owner/repo`, such as `homarr-labs/homarr`. Address: `https://api.github.com`. | Shows the newest release's version and when it came out. GitHub allows 60 reads an hour without a key; each read is hourly. |
| Gluetun (VPN) | The API key of a role in its control server's settings, or a basic role's name and password. None if its routes are public. | Shows whether the VPN is connected and the public address and place it exits from. Gluetun's control port must stay on your own network. |
| Coolify | An API token with **read** access only (Keys & Tokens). | Counts servers and applications. |
| SABnzbd | The API key (Config → General), not the NZB Key: that one may only add downloads and is refused. | Shows its state, speed, what is left and how many are queued. |

**ReCasaOS's token.** The summary this tile reads belongs to the optional AI access module (`sudo casaos module install mcp`, or add it in ReCasaOS). Make a token there with the level **Read only**, never a higher one: Bottleship only needs the summary, and a Read only token changes nothing. It can still read more than the summary through ReCasaOS's assistant connection, so treat it as private. Tried against ReCasaOS 0.5.339 in a virtual machine (2026-12-22).

**Dockhand's metrics page.** Dockhand's API tokens carry all the rights of the user they belong to, and in its free edition every user is an admin, so a token could start, stop and deploy containers: Bottleship never keeps one. Its metrics page (`/metrics`) shows the numbers the tile needs and nothing that changes anything. Set `EXPORT_METRICS=true` on Dockhand. With Dockhand's own sign-in off, the page is open already; with it on, also set `EXPORT_METRICS_PUBLIC=true`, which makes the page readable by anyone who can reach Dockhand's port, so keep that port on a private network that only Bottleship and you can reach, never open to the internet. The page lists each environment's name and how many containers, images, volumes, networks and stacks it has, but no container names. Tried by hand against Dockhand 1.0.62 (2026-12-21) on a small Podman with a stack, containers in every state and an environment that does not answer.

**FreshRSS's key.** There is none to copy: FreshRSS gives its key only to someone who signs in with the API password, so Bottleship signs in each time it looks and uses the key it is handed for that look. The sealed key is `username:API password`. A wrong password is refused, with nothing read; a key FreshRSS stops accepting (the API password was changed) is refused too, and the next look signs in again. Tried against FreshRSS 1.31.0 (2026-12-21) by hand: the sign-in, the unread counts, the feed list, the newest unread articles, a wrong password (refused) and the uptime check.

**Home Assistant's export, allowed only to Bottleship** (Caddy, on Home Assistant's site; replace the address with the one Caddy sees Bottleship come from, which should be fixed, or a dedicated subnet):

```
@prometheus {
    path /api/prometheus*
    not remote_ip 192.168.1.20
}
respond @prometheus 404
```

This covers only the way through Caddy. Nabu Casa remote access and a port forwarded straight to Home Assistant bypass it, so with either of those the export is readable from outside.

qBittorrent's tile now starts with the download and upload speeds.

### News feed and weather (step 45e)

- **News feed (RSS or Atom):** make an app connection of this kind whose address is the feed
  itself, like `https://blog.example.org/feed.xml`. No key. The tile shows the 5 newest titles
  with their times and reads the feed every 15 minutes. Titles are plain text. Links aren't
  shown yet, because a tile line can't hold a link today. A feed address with `?` in it can't
  be used yet: connection addresses don't take a query. Items without a date are left out.
- **Weather (Open-Meteo):** the address is `https://api.open-meteo.com` (or your own
  Open-Meteo). There's no key. In the key box, type the place as **latitude,longitude**, like
  `52.52,13.41`, and add `,F` for °F (`40.71,-74.01,F`). Bottleship keeps only the place rounded
  to 1 decimal (about 10 km), and that is all it sends, every 10 minutes. To find your numbers,
  search for your town on a map site. Bottleship doesn't look up place names yet. The tile shows
  the temperature now, the sky in words, what it feels like, today's high and low, and the
  chance of rain.
- **Air quality (Open-Meteo, s65):** the address is `https://air-quality-api.open-meteo.com` (or
  your own Open-Meteo). No key: type the place as for the weather (`,F` changes nothing here).
  Only the place rounded to 1 decimal is sent, every 15 minutes. Whoever the address names gets
  that place, so type Open-Meteo's own or one you run. The tile shows the air quality index (the
  European one for a place in Europe, the US one elsewhere) and what it means; a board's **Air
  quality** item can also show the UV index, PM2.5, PM10, ozone, nitrogen dioxide and pollen
  (pollen only where and when Open-Meteo has it, mostly in Europe), and choose the index.

A board's **Streams** item shows what Jellyfin and Plex are playing. Its **Look** setting draws it as a
list or as a table with a column for the user, the player, how far along, and whether it's playing
or paused. (Tracearr was supported until 2026-12-17; it was removed because it is about media
streams. Saved connections to it were deleted.)

Tiles for Whisparr, Stash, Audiobookshelf, Vaultwarden, Invoice Ninja, Grimoire, Logchef, Warpgate, Proxmox VE, Home Assistant, Matomo, Ollama, OctoPrint, Glances, Netdata, Prometheus, Grafana, ReCasaOS, Frigate, Speedtest Tracker, Paperless-ngx, Traefik, WUD, Dockhand, Youtarr, FreshRSS, Gluetun and Coolify start **admins only**, because they show what
people watch, listen to, owe or read, who connects where, what runs where, when someone is home, or what your alerts watch for (Forgejo or Gitea and World Monitor show only totals); change "Who can see this tile" on the tile to show it to more people.

**Host health** isn't an integration either: it is its own tile kind, showing a Ghostship
machine from what Bottleship already keeps. See [Ghostship](GHOSTSHIP.md#a-host-health-tile-on-a-dashboard).

**Uptime checks** belong to uptime monitoring, not to integrations: every minute Bottleship asks
each app's address for its front page, and any answer below 500 counts as up. An integration can
name the app's own **health page** (`health`, below): a new uptime check on a connection of that
kind then asks that page instead, and only a success (200 to 299) counts as up. Grimoire's is
`/health` (it must say `ok`) and Logchef's `/api/v1/health`. An admin can change the page, or set
one for any other app, on Settings, Uptime ([the uptime guide](UPTIME.md#an-apps-own-health-page)).
HealthLog has no integration: set its page to `/api/health` with the word `ok` there.

Decided by Claude, 2026-11-20, because the page an app offers is a fact about the app (so it is
data in the integration, checked as strictly as an action's path), while the page a check asks is
an uptime choice an admin can change (so it is kept with the uptime check, and the admin's choice
wins; issue #60).

## Built in, switched off, or replaced

- **Settings → Apps → Built in** lists every integration, its version and where it comes from.
  Built-in ones can be switched off; their widgets then say so, and they aren't offered for new
  widgets or connections.
- **A plugin** may carry `integrations/<key>.json`. The "This plugin wants to…" page lists the
  app it reads and every path it will ask for. Installed, it **replaces** the built-in one with
  the same key; removing or switching off the plugin brings the built-in one back.

## Make your own (a custom API)

**Settings → Apps → Built in → Make your own** writes an integration file for you from a form, for
any app that answers with JSON: a name, how the key is sent (none, bearer, a user name and password, a
header or a parameter you name), the path to ask (`/api/stats`), where a list is in the answer
(optional, `data.items`), and up to six values to show, each a label, a dotted path in the answer
(`data.users`, `items.0.name`) and how to write it (text, numbers, a size, a time). The form can
only make what any uploaded file can: the address and key still come from an app connection,
it can't post, set fixed headers or name a host, and the finished file is read back through the
same review a plugin's file gets, every time it is used. Its key starts with `custom-`; up to 30
can be kept, and one that a connection uses can't be removed. After making one, add an app
connection of that kind, then a board item that shows it. Homarr's Custom API items are not
carried over (its display code isn't); the import leaves a note.

## The file

```json
{
  "format": 1,
  "key": "sonarr",
  "name": "Sonarr",
  "version": "1.0.0",
  "needs_key": true,
  "sign_in": { "style": "header", "name": "X-Api-Key" },
  "reads": [
    {
      "path": "/api/v3/calendar?start={time:-3600}&end={time:+1209600}&includeSeries=true",
      "rows": "",
      "lines": [
        {
          "require": ["{airDateUtc|moment}", "{series.title|string}"],
          "main": ["series"],
          "detail": ["episode_code", "episode_title"],
          "moment": "airDateUtc"
        }
      ],
      "sort_by_moment": true
    }
  ],
  "words": {
    "series": "{series.title|string}",
    "episode_code": "S{seasonNumber|02}E{episodeNumber|02}",
    "episode_title": "{title|not:TBA}"
  },
  "actions": []
}
```

| Field | What it is |
|---|---|
| `format` | Always `1` for now. |
| `key` | Lower-case letters, digits and `-`, up to 32. An app connection of this kind uses it. |
| `name`, `version` | Shown to admins. |
| `needs_key` | The app answers nothing without a key: Bottleship says "enter the key" instead of asking. |
| `ask` | What the forms ask for: `boxes` (the app's own names for none, one or two; two are saved as one key with a `:` between; built-in files may say `join`, `=`, instead), `hint` (250 characters: where to find it), `optional` (the app asks for nothing unless set to: the boxes stay folded), `plain` (not a secret: a place, a symbol). Built-in files may add `other`: a second way, `boxes`, `hint` and `sign_in`, used when the saved key holds a colon. Left out: one **Key or password** box. `name_and_password`, from early 0.0.7 builds, is still read as two boxes. |
| `sign_in` | How Bottleship proves itself (below). |
| `reads` | Up to 8 requests, each making lines. |
| `words` | Every sentence shown, by key. Templates (below). Translations replace whole sentences. |
| `actions` | Things the app can be asked to do (format only for now; see the end). |
| `every` | Seconds between reads (30 to 86,400) for an app that limits how often it may be asked; otherwise every 30 seconds. |
| `private` | **Built-in files only.** The app shows what people watch, listen to or owe: a new tile left on "whoever sees the dashboard" is made admins-only. |
| `headers` | **Built-in files only.** Up to 4 headers with fixed words, sent with every request (`OCS-APIRequest: true`). |
| `health` | The app's own health page for uptime checks: `{"path": "/health", "expect": "ok"}`. `path` follows an action's path rules (starts with `/`, no `..`, no `%`, no placeholders, no host). `expect` is optional: a word the answer must have on its own (letters, digits, `- _ . :`, up to 64). Asked with a plain `GET` and never with the key. `or_path` (built-in integrations only) is asked when `path` answers 404. |

The **address and the key come from the app connection** (Settings → Apps), never
from the file. A file can't name a host: every path is on the connection's own address.

## Being found (`find`)

Settings → Apps lists apps **found on your hosts**: Bottleship
reads the container list each connected Ghostship already sends, and matches
each running container's image against the `find` of every built-in
integration that is switched on.

```json
"find": { "images": ["linuxserver/sonarr", "ghcr.io/hotio/sonarr"], "port": 8989,
          "key_hint": "In Sonarr: Settings, General" }
```

- `images`: exact image names, written as a name (lower case, no tag, no
  `docker.io/`). At most 10, 200 letters each. `linuxserver/sonarr` is Sonarr;
  `someone/sonarr-exporter` is not. Only built-in files are matched, and no
  image may be in two built-in files.
- `port`: the port the app answers on *inside* its container. A container
  whose image isn't known but which publishes that port is shown as **Might
  be**, for you to decide. Apps that share a port share one row, and apps
  Bottleship can't connect to are never guessed. Leave `port` out when it is
  one many apps use (80, 3000, 9000).
- `key_hint`: a few words on where to find the key, for a file without `ask`.

Finding never sends a key, signs in, scans the network or reads an app's
files. **Add** opens the form filled in (kind, address from the machine's
name and the published port, name); adding is the same form, "Confirm it's
you" and two-factor as by hand. **Hide** keeps an app from being offered again
(per machine and address). Apps whose host and port you already added aren't
offered. A Co-Admin doesn't see apps on the Admin's own machines.

## Signing in (`sign_in.style`)

| Style | Fields | What is sent |
|---|---|---|
| `none` | | Nothing. |
| `header` | `name`, optional `value` | The key in that header; `value` may wrap it, like `"MediaBrowser Token=\"{key}\""`. |
| `query` | `name` | The key as `?name=key` on every read. |
| `bearer` | | `Authorization: Bearer <key>`. |
| `basic` | | `Authorization: Basic`, the key being `user:password`. |
| `login` | `path`, `body`, `token`, `header`, optional `value`, `valid`, `sign_out`, `basic` | POSTs `body` (JSON, `{key}` replaced, escaped) to `path`; checks `valid` is `true` in the answer; sends the answer's `token` in `header` on every read (`value` wraps it, holding `{token}` once: EverShop's `Bearer {token}`); `DELETE`s `sign_out` afterwards. A token that isn't plain header text is refused. Skipped when no key is saved (some apps are open). With `basic` (**built-in files only**, Wazuh): no body at all; the key, `user:password`, goes as Basic auth on the sign-in POST. |
| `form` | `path`, optional `username_field`, `password_field` (default `username`, `password`), `sign_out` | POSTs a form with the key as `username:password`; keeps the cookies the answer sets (at most 4, 4 KB) and sends them back on every read; no cookie means the key was refused. `sign_out` (a POST) may only be the sign-in path's folder plus `logout`. Cookies and the password never show on a tile. |
| `form` with `token_field` | `path`, `token_field` | POSTs the whole key as that one form field (Vaultwarden's admin page: `token`); the rest as `form`. A redirect that sets a cookie counts as signed in. |
| `form` with `text_token` | `path`, `text_token`: `{"line", "header", "value"}` | **Built-in files only.** POSTs the form as `form`, but the answer is text lines (`Auth=abc`): the value of the line `line` goes in `header`, `value` holding `{token}` once (`GoogleLogin auth={token}`); no cookies. A 200 with no such line, or a value with a space, is refused. FreshRSS's `ClientLogin`. |
| `post_field` | `name` | **Built-in files only.** Every read is sent as a `POST` with the key as one form field `name=key` in the body, so the key never lands in the app's access log. Not with a read's own `post` or `session_header`. A redirect is never followed, so the key is posted once, to the connection's own address. Matomo (`token_auth`). |
| `place` | | **Built-in files only.** The key is a place, `latitude,longitude` (`,F` for Fahrenheit), kept rounded to 1 decimal; sent as `?latitude=…&longitude=…` (and `&temperature_unit=fahrenheit`). The weather and the air quality. |
| `path` | | **Built-in files only.** The key is one short plain value (a stock symbol, a game server's name, `owner/repo`) and goes into every read's `path` where `{key}` stands, once. Letters, digits and `. _ - / :` only, at most 100, no `..`, no `//`, no slash at either end; anything else is refused when it is saved and again when it is read. The stock price, the game server and the latest GitHub release. |
| `oauth_password` | `client`, `token`, optional `revoke`, `client_id`, `client_secret`, `access_token` | **Built-in files only.** GETs the app's own OAuth client from `client`, POSTs it with the key's `username:password` to `token`, sends the access token as Bearer, and POSTs `revoke` afterwards (PeerTube). |

## Reads

| Field | What it is |
|---|---|
| `path` | Path and query on the connection's address. `{time:-3600}` is now minus an hour, as `2026-11-18T07:00:00Z`. `{seconds:-3600}` is the same moment in seconds since 1970 (`1795388400`). `{day:0}` is today as `2026-11-18` (UTC). Empty (`""`): the connection's address itself (a news feed). |
| `reader` | `json` (default), `xml`, `rss` (RSS 2.0 or Atom), `calendar` (iCalendar) or `metrics` (Prometheus's text format, an app's `/metrics`). Built-in files only: `warrior` (Archive Team Warrior's websocket, listened to for 2.5 seconds and made into one answer: `status`, `project`, `running`, `completed`, `failed`, `canceled`, `receiving`, `sending`, `broadcast`). |
| `summary` | Instead of a line per row, one row `{"count": …}` (how many rows, all of them). |
| `sums` | With `summary`: totals over every row, each under its name: `{"down": "dlspeed"}` → `{down|speed}`. Only numbers are added. If there are rows but none has the number, the total is missing (not 0): its words don't fill in and graphs show a gap. With no rows it is 0. An app that leaves a number out when it is 0 (many apps written in Go do) reads as missing too. At most 8. |
| `expect` | Templates the answer must fill, or the widget says the answer isn't what this app sends (`{version|starts:2.}`). A read may have only these, no lines. |
| `only` | With `rows`: templates each row must fill, or the row is left out before lines are made or counted (Logchef: `{is_active\|true}` and `{last_state\|is:firing}`). At most 8. |
| `rows` | Where the list of rows is (`""`: the answer is the list; `items.list`: a list inside). Leave it out when the answer is one row. |
| `or_path`, `or_rows` | Built-in integrations only. `or_path` is asked when `path` answers 404 (the same read on another API version: Glances 4 and 5); `or_rows` says where the rows are in its answer, when that differs. Not with `post`. |
| `match` | With `rows`: only the rows whose fields say this, every pair: `{"labels.code": "5*"}`. A value is matched exactly, or as a start when it ends in `*`. At most 8. Summaries and sums count only these rows. |
| `lines` | How lines are made from each row (below). |
| `sort_by_moment` | Soonest first. |
| `newest_first` | Newest moment first (a news feed). Not with `sort_by_moment`. |
| `limit` | At most this many lines. |
| `post` | JSON sent with `POST` instead of a `GET` (Transmission's RPC). A read that posts could change things in the app, so a plugin with one needs its own permission, **post_to_app** (#59): the install page lists every request exactly as it is sent, and the integration isn't used without that grant. What is posted is fixed in the file. |
| `session_header` | With `post` (and **post_to_app** in a plugin). A header the app hands out on a `409` and wants back (`X-Transmission-Session-Id`): the read is sent once more with it, never again. |

What each reader gives templates to read:

- **xml:** each element is an object, attributes are `@name`, text is `#text` (or the element
  itself when it has nothing else), and an element seen twice is a list.
- **rss:** rows of `title`, `link`, `published` (a moment) and `summary`.
- **calendar:** rows of `summary`, `start`, `end` (moments) and `location`, one per event.
- **metrics:** an object of metric names, each a list of rows `{"labels": {…}, "value": n}`.
  `rows: "caddy_http_requests_total"` makes a row per series (`{labels.code}`, `{value|count}`),
  and `summary` with `sums: {"requests": "value"}` adds them up. Samples that aren't finite
  (`NaN`, `+Inf`) are left out; `HELP` and `TYPE` lines are skipped. An answer with a line that
  isn't a sample (a sign-in page) isn't read at all.

## Views

A file may also have `views`: reads for a board's app widgets, apart from the tile's own. The names
are `downloads`, `missing`, `queue` and `latest`, each with one or two reads written exactly like those
in `reads` (no `devices`, not `optional`, and always with `lines`). A view is asked only while an item
on a board shows it. Every view's path is listed when a plugin is installed, and one that posts needs
`post_to_app` like any other.

## Lines

| Field | What it is |
|---|---|
| `require` | Templates that must all fill in, or the row makes no line. |
| `main` | Word keys: the first that fills in is the line's main text. |
| `detail` | Word keys whose text is joined with ` · `; ones that don't fill in are left out. |
| `moment` | A field holding a date and time, or `{"soonest": [["field", "words"], …], "not_before": -3600}` for the soonest of several still to come (its words are `{@soonest}`). |
| `needed` | For a one-row answer: if this line can't be made, the widget says the answer couldn't be read. |
| `look` | `plain` (default), `number` (a big number over its label), `day` (calendar entries under day headings), `bar`, or `past` (something that happened, like a news item: its time is shown, and it stays once that time has passed). |
| `bar` | For `look: "bar"`: `{"value": "{used|count}", "max": "{size|count}"}`. |

## Word templates

Text with `{path|modifier|…}` placeholders. A path walks the row: `series.title`, `items.0.name`.
If any placeholder is missing (absent, `null` or empty text), the whole template doesn't fill in,
which is how optional parts drop out.

**Since** is the first release that knows the modifier. An older Bottleship refuses a file that
uses a newer one, and the refusal names it (from 0.0.5; before that it quoted the whole template).
These docs follow the code of the branch they are on: on a release, read the docs of its tag.

| Modifier | What it does | Since |
|---|---|---|
| `02` | A whole number, at least two digits. | 0.0.1 |
| `count` | A number of 0 or more, rounded. | 0.0.1 |
| `grouped` | Thousands commas: `7,311`. | 0.0.1 |
| `tenths` | `13.9` (0 to 100). | 0.0.1 |
| `round` | A number rounded to a whole one, below zero too: `-3`. | 0.0.1 |
| `decimal` | A number rounded to one decimal, below zero too: `-3.4`, `5.0`. | 0.0.4 |
| `word:<prefix>` | The file's own word `<prefix>_<value>`: with `word:wmo` and a value of 3, the word `wmo_3` ("Overcast"). Capitals count as small letters and `_` as `-`: `stalledDL` finds `state_stalleddl`. Missing if the file has no such word. | 0.0.1 |
| `percent_of:<path>` | This number as a whole percent of another. | 0.0.1 |
| `not:<words>` | Missing if it is exactly these words. | 0.0.1 |
| `is:<words>` | Shows nothing, but missing unless it is exactly these words. | 0.0.1 |
| `starts:<words>` | Shows nothing, but missing unless it starts with these words. | 0.0.1 |
| `not_starts:<words>` | Shows nothing, but missing when it starts with these words. | 0.0.1 |
| `band:<prefix>` | The number rounded to a whole one, then the file's word `<prefix>_<n>` with the largest `n` at or below it (`band:uv` with 6.2 → the word `uv_6`). At most 16 bands; a file whose band has no words is refused. | 0.0.1 |
| `size` | Bytes as `1.2 GB` (1024-based, like the apps' own screens); `size:kb`, `size:mb` when the app counts in those. | 0.0.1 |
| `speed` | Bytes a second as `12.4 MB/s`; `speed:kb`, `speed:mb` likewise. | 0.0.1 |
| `duration` | Seconds as `3 h 20 min`; `duration:ms` for milliseconds. | 0.0.1 |
| `encode` | The value percent-encoded (everything but letters, digits and `-_~`), for a picture's path. | 0.0.1 |
| `artwork` | Missing unless the value is a plain path inside the app (`/library/metadata/5/thumb/17`): never an address elsewhere. | 0.0.1 |
| `money:<CODE>` | Money in that currency: `$1,240.50`. | 0.0.1 |
| `money_in:<path>` | Money in the three-letter currency at that path in the row. | 0.0.1 |
| `or:<words>` | These words when missing. | 0.0.1 |
| `true` | Shows nothing, but missing unless the value is `true` (`{paused|true}Paused`). | 0.0.1 |
| `present` | Shows nothing, but missing unless the value is there at all. | 0.0.1 |
| `string` | Text, even empty. | 0.0.1 |
| `maybe` | Nothing when missing, instead of failing. | 0.0.1 |
| `moment` | Missing unless it is a date and time. | 0.0.1 |

## Limits and safety

64 KB a file, 8 reads, 8 lines a read, 160 words, answers up to 1 MB and 10 seconds. Unknown
fields, unknown modifiers, a host in a path, `..` and line breaks are refused. Nothing in a file
runs; text from apps is escaped when shown.

## Actions

`actions` change the app: an `id`, a word key for the button (`words`), `method` (`POST`, `PUT` or
`DELETE`), a `path`, and an optional word key with what it does (`confirm`).

Only the actions of Bottleship's own files run. Those also have `on` (the board item that offers it:
`downloads` or `dnshole`), and may have `body` (sent exactly as written; `"form": true` for a form),
`or_path` (tried once, only when `path` answers 404) and `expect` (templates the answer must fill for it
to have worked). A plugin's file with any of those is refused; its plain `actions` are kept but never run.

## Making accounts (`accounts`)

For Boarding Pass (see [MEMBERS.md](MEMBERS.md)). `create` and `remove` are requests:

| Field | What it does |
|---|---|
| `create.method`, `create.path`, `create.body`, `create.id` | `POST` JSON with `{username}`, `{password}`, `{email}`; `id` is where the new account's id is in the answer. |
| `remove.method`, `remove.path` | `DELETE` or `POST` to a path with `{id}`. |
| `needs_email` | The app signs in by email: the member's page shows the email. |
| `confirmed_email_only` | Made only for members with a confirmed email. |
| `reserved` | More names never made in this app. |

**Built-in files only:** `{domain}` (the connection's account domain) and `{username}` in the path;
`create.body_form` (form fields instead of JSON); a checked `PUT` (`create.absent`: the same path is
asked with `GET` first and must answer 404 with that field and words; the `PUT` must answer 201);
`create.unique` (the app's list is asked first and a name it has in any case is refused);
`create.id: "{username}"`; `remove.style: "lock"` (`POST`/`PUT`/`PATCH` that switches the account
off, with `{password}` a new random password nobody keeps); and `accounts.sign_in`, a sign-in for
accounts when the reads need none.

Stalwart 1.x (step 45, `integrations/stalwart.json` and `stalwart-lock.json`) needs more, built-in
only (an uploaded file using any of these is refused):

| Field | What it does |
|---|---|
| `create.jmap`, `remove.jmap` | The call is a JMAP request. The app answers 200 for every method-level result, so the answer's own errors are read: a `forbidden` is refused, any other error is unreadable (only its short type word is ever logged), exactly one response named as asked (`x:Account/set`, call id `c1`) is accepted, a create reads the new id only from `created.new.id` (the id in a "name already exists" answer belongs to someone else's account and is never used) and a lock counts only if `updated` names exactly the stored id. A create needs `POST`, a plain path with no placeholders, a JSON body holding `"create": {"new":` once and the call id `c1`, and no `id`. A `jmap` remove must be `style: "lock"`. |
| `create.domain_id` | `{body, at}`: before the create, `body` (JSON with only `{domain}`) is posted to the same path; `at` must hold exactly one id, which fills `{domain_id}` (allowed only in this create body, once). None: the problem "the mail server doesn't know that account domain"; two or more: unreadable. |
| `{id}` in a lock body | With `jmap`: the remove path has no `{id}`, and the body holds it exactly once (filled as escaped JSON text). No `{password}` there. |
| `remove.style: "by_hand"` | Nothing is sent. The member's account note stays as the admin's to-do ("Accounts to lock by hand") until an admin presses Done. Needs no `method`, `path` or `body`. |
| `accounts.login` | What the member's Apps page shows as their sign-in, with `{username}` and `{domain}` only (at most 100 bytes): `robin@example.org`. |

Account calls are made once. On 401 or 403 nothing is asked again (a wrong key tried often can get
Bottleship's address banned for a while by Stalwart). A 403 usually means the key's allowed IPs.

## Pictures (built-in files only)

A line may have `"picture"`: a template for the path of its picture on the app, such as
`/Items/{Id|encode}/Images/Primary?fillHeight=144`. Every placeholder must end in `encode`, the
path must be a plain one on the app (no `..`, `//` or address of its own), and the file's sign-in
must be `none`, `header`, `bearer` or a `login` that gives a cookie. Only the files built into Bottleship may have pictures; a
downloaded file with one is refused. Bottleship fetches a line's picture while it reads the app,
for items showing "Cards with pictures", and keeps it in memory only (see PRIVACY.md).

## A small graph, and where a line is from

A line may have `"graph"`: the place of a list of numbers in the answer, such as `hourly.us_aqi`. The
newest 48 are drawn as a small line under it (Air quality uses it for the last 24 hours). What isn't
a number is left out.

Two settings change how that graph is shown, for numbers that aren't the last day's or stay small.
Both need `graph`, and without them it is drawn as above.

- `"graph_name"`: a key from `words` naming the graph (its tooltip and screen-reader text), in
  place of "The last 24 hours". The word is fixed text of 1 to 60 characters, with no `{…}`.
- `"graph_least_top"`: the lowest the top of the scale may be, a whole number from 1 to
  1000000000000 (50 without it). With 1, the graph always reaches its own highest number.

```json
{"main": ["bird"], "graph": "hourly_counts", "graph_name": "by_hour", "graph_least_top": 1}
```

with `"by_hour": "Today, by hour"` in `words`. Bottleship older than 0.0.7 refuses a file that uses
either.

A line may have `"from"`: a template for where it is from in the answer's own words, such as a news
feed's title. The News item shows it when the connection is only named after its address; a name
you gave the connection stays.

## Names only admins see (`admins_only`)

A line may list word keys in `"admins_only"`: who is watching or connected, and on what. Admins
see the line as it is; anyone else is sent the line without those words, in the small text and as
table columns (`"admins_only": ["user", "device"]`). Each key must be one the line uses. If a
`main` word is admins-only, a word for everyone must come after it (Warpgate:
`"main": ["who", "session"]`). Jellyfin, Plex and Warpgate use it (#396).

## Checking the key (`key_check`)

A file can say what its key must be like: `"key_check": {"path": "/api/v1/auth/connection",
"expect": ["{scope|is:read}"]}`. Bottleship asks that path with the key before every read; if the
answer doesn't fill every `expect`, nothing else is read and the item says the key can do too much
(make one that can only read). Only with a `header` or `bearer` sign-in. GeoMetrikks uses it so a
key that can ban addresses is never used.
