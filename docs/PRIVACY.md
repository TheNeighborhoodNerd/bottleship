# Privacy in Bottleship

What Bottleship keeps about people, the cookies it sets, and how a person gets their
data or deletes their account. The **Privacy** page template (Settings →
Pages → New page → Privacy) fills in a page that says the same in plain words;
check it fits how you run your site, and add who people can ask.

## What is kept about a person

- Their account: name, rank, groups, when it was made.
- A scrambled form of their password (Argon2), never the password. Accounts
  made from Jellyfin, Plex or another sign-in service have none until the
  person sets one.
- An email address, only if they or an admin gave one (and whether it is
  confirmed).
- Two-factor: a secret sealed with Bottleship's key file, and recovery codes stored
  only as hashes. Nothing here is ever shown or downloaded again.
- Which ways they can sign in (Jellyfin, Plex, a sign-in service): the
  service's own lasting id for them, not their password there.
- The browsers signed in (times only).
- The activity log: sign-ins, failed sign-ins and admin changes, with the
  address each came from, kept for the number of days set on the Settings page.

Bottleship counts visits for the site's own admins, without cookies and without keeping
anyone's address. It never sends visitor data to anyone, has no adverts, and the project never
receives any of it. (Agreed on 2026-12-03, #460: admins knowing how their own site is
used is fine; collecting visitors' data to sell or share is not.)

**Requests that try to get around Caddy (step 28).** For the admins' warnings,
Bottleship keeps the address of refused requests of that kind (not of ordinary
visitors), when they were first and last seen and how many there were: the 50
most recent. Its daily self-tests only contact your own domain, its subdomains and
apps, and your own Caddy and Pi-hole.

**Contact forms (step 33).** A message sent with a page's contact form keeps
what the sender typed (their name and email only if they gave them), the page
and the time. Their internet address is **not** stored with it; for the limits
(five messages an hour and ten a day from one address), only the address (for
IPv6, its /64 and /48 blocks) and the time are kept, and deleted after a day. At most 2,000 messages are kept; admins can
delete any of them on Settings, Messages. If email is set up, each message is
emailed to the admins with a confirmed address.

**Reports (#468).** When someone uses **Report to Admin**, Bottleship keeps what they typed (a
kind, a title and a description), the page they were on and Bottleship's version, all shown on
the form before sending, plus the admins' replies. Only the admins and the person who sent it can
read it. A report is a conversation: the member's answers are kept with it, and the admins can
add **team notes**, an owner and an urgent mark that the member never sees (not on the page, not
in alerts). Someone else's report number gives the same "not found" as one that doesn't exist.
It is kept until an admin deletes it, and deleting the account deletes its reports.
**Email (#518).** With email set up, each new report and each answer is emailed to the admins' confirmed addresses, in full: the title, what was typed, who sent it, and a link. A member can tick **Email me when a report of mine is answered or finished** (off until they choose); then the answer's words go to their confirmed address. An admin can switch either off in Settings → Reports. Private notes are never emailed. An email that can't be sent is tried again and dropped after a day.
**Forgejo (#518).** An admin can send a report to a Forgejo repository as an issue, after reading exactly what will be posted. The report's words go into the issue inside a code block; the sender's name is left out unless an admin ticks it; nothing private (team notes, assignee) is sent. Sending by themselves is only allowed for a private repository. The access token is kept sealed with the key file and never shown again. Forgejo's own comments are not copied back to the member.
**Pictures on reports (#518).** A member can add up to three pictures (PNG, JPEG or WebP, 5 MB each) to their own report. Each is decoded and drawn again as a new PNG before it is saved, so hidden details such as where a photo was taken are gone. Only the sender and admins can open them; they are never sent to Forgejo or by email, and they are deleted with the report.
**Report to Dev** sends nothing from Bottleship: it opens the project's public tracker, with only
Bottleship's version filled in.

**Alerts (step 38).** To spot an admin signing in from somewhere new, Bottleship keeps
each admin's sign-in addresses (for IPv6, the /64) and when each was last used, for 90 days
(the newest one stays, so "has signed in before" survives a long absence). Alerts carry an
address or username and a time, sent only where you chose. Checking when your domain runs out asks
rdap.org about it, and is off unless you switch it on.

**Counting visits (step 22).** Bottleship counts views of each page and how
many different visitors there were, privately, for the admin's Visitors page.
It uses no cookies and keeps nothing about a person: a visitor who isn't signed
in is a SHA-256 scramble of their address, browser name and a random number
(the "salt") that is kept only in memory and replaced every midnight; a
signed-in visitor is a scramble of the same number and their account number.
The scrambles are never written down. Only daily totals per page are stored, and
deleted after 13 months. Robots are not counted. See
[Running your site](RUNNING.md).

**Unique visitors (0.0.4).** Each day Bottleship also keeps one estimate of how many different
visitors came to the whole site. Each counted visit becomes a code: a keyed scramble (HMAC-SHA256)
of the visitor's address (for IPv6, the /64) and browser name, or of a member's account number,
under a random key that is kept only in memory and replaced every midnight. The code goes into a
small HyperLogLog counter (at most 12 KB, usually within 2%) and is then dropped: no list of codes
or addresses is kept, and the key is never written down. At midnight only the day's number is
saved, and deleted after 13 months. Below 5 the page says "fewer than 5". Days can't be added up,
because nobody is followed from one day to the next. A day when Bottleship restarted or the switch
changed is marked partial. It follows the Visit counts switch and members' Yes or No thanks below,
like every other visit count.

**Where visitors come from (#460).** For each place (Bottleship's own pages, each subdomain it
hosts, each app behind its sign-in), Bottleship also counts each visitor once a day by how they
first arrived that day: the referring site's **name only** (never the page or what was searched
for), the `utm_source` and `utm_campaign` in the address, the browser family, system and
phone / tablet / desktop (worked out from the browser's name, which is then dropped), the first
page, and the country. The country comes from DB-IP's free list, which ships inside Bottleship
and is looked up in memory: nothing is asked online, and only the two-letter code is counted.
Visitors on the home network count as "Home network". These are daily totals only, kept for
13 months like the rest: nothing ties them to a person, and no address, browser name or full
referring address is ever written down.

**The network map (step 44).** If an admin connects a router (OpenWrt), a UniFi controller or a
Ghostship that allows it, Bottleship keeps the devices on the home network: each one's hardware
address, the addresses and name its sources report, what it connects through, and when it was
first and last seen, plus any name, place, "known", tags or notes an admin gives it, and the links an
admin draws between devices. From UniFi it also keeps
how each is doing now: the Wi-Fi network's name or switch port, how long it has been connected, its
speed down and up at that moment and UniFi's experience score, and for routers, switches and access
points their model, firmware, uptime, client count and whether the internet is up. Only the newest
report from each source is kept, overwritten every few minutes, so there's no history of who was
home when, and no traffic graphs over time. Only admins see it. Devices nobody
named, placed, marked known, noted, tagged or linked go after 30 days unseen; **Forget this device** deletes one at once,
and removing a source removes what it reported. A phone's name (often the owner's name) can be
among them. See [The network map](NETWORK.md).

**Device names and makers (step 52).** With `sweep` allowed, Ghostship asks for the names of the
devices it found: the home DNS server's reverse name (only a DNS server at a home address is
asked, so the questions don't leave home) and one multicast DNS question on the local network.
The names are kept like a router's, as that machine's newest report. Who made a device comes from
Pi-hole, or from the IEEE's public list of hardware address makers, which is inside Bottleship:
looking a maker up sends nothing anywhere. A phone's private (made-up) hardware address gets no
maker.

**Intrusion alerts (step 50).** If a machine runs Suricata and its Ghostship allows `suricata`,
Ghostship reads Suricata's alerts, its notes about broken packets and its health numbers, nothing
else: never its records of connections, name lookups (DNS), web addresses or encrypted sites'
names, which the guide also turns off in Suricata itself. Of each alert, Bottleship keeps the
time, the rule's number, name, category and severity, the protocol, the two addresses and ports,
and the network port it was seen on; never packets or their contents. Only admins see them, on
Settings → Security. Alerts are kept 30 days, then only counts per rule and device. A mute's
reason, typed by an admin, is kept with the mute and in the activity log. Rule names never go in
the activity log, in alerts or to API tokens and webhooks: a summary of time away only says
how many alerts there were (decided by the step 50 review, 2026-11-20, because the activity log is
kept longer than 30 days and alerts leave Bottleship). Alerts sent to your alert services say only
how serious it was and on which machine, never the rule, a device or an address; plugins and
program tokens never get them. See [Intrusion alerts with Suricata](SURICATA.md).

**The container map (step 51).** With `containers` allowed, a machine's Ghostship also sends its
containers' compose projects, networks and addresses, the folders and volumes each one uses (their
paths on the machine, which can include a person's user name, but never what is in them), its
images and networks, and a few settings from quadlet files. Containers' environments, commands and
other labels, and quadlet settings such as `Environment` and `Secret`, are never read. Only the
newest report is kept, it is deleted when the machine stops allowing `containers` or is removed,
and only admins signed in with their second step see it. See
[Ghostship](GHOSTSHIP.md#the-container-map).

**Newer images (#71).** On a machine that allows `update`, Ghostship asks each image's registry
(Docker Hub, GitHub's and the like) once a day about the tags in use, as `docker pull` would: the
registry sees that machine's address and the image names, nothing else. Nothing is sent to
Bottleship's makers.

**Host watch (step 51c).** Only if the machine's own settings allow `hostwatch`, Bottleship keeps
what that machine is known to have: its listening ports, container names, image names and file
fingerprints (not file contents), each forgotten after 30 days unseen, and who marked a warning
expected. Failed SSH logins arrive as a count and up to five addresses, never user names; only the
current warning is kept, though an alert sent about it (with those addresses) stays in the alert
history like any other. Turning `hostwatch` off forgets all of it.

**Server health tiles (step 45e).** A server health tile shows a Ghostship machine's latest
readings and warnings, read from what Bottleship already keeps; nothing new is collected or
sent anywhere. It starts **admins only**. Containers in trouble show only on admins-only tiles,
and the watchdog's findings never show on a tile. A Co-Admin can't change who sees a tile of
the Admin's machine (but changing someone's groups or rank changes what they see, as anywhere). See [Ghostship](GHOSTSHIP.md#a-host-health-tile-on-a-dashboard).

**Tiles for more apps (step 45i).** These tiles keep only their latest lines, like every tile.
Matomo tiles show visit counts per site, never visitors, but the view token Matomo hands out
could read its visitor log, so the guide says how to turn that off. Home Assistant's tile, if
turned on, shows how many lights are on, which says whether someone is home, so it starts admins
only. Warpgate's tile shows who is connected to which server, never from where.

**Posters on board items (widget faces, part 4).** A Streams or Latest item set to "Cards with
pictures" shows each film's or show's poster. Bottleship asks your own Jellyfin or Plex for them
while it reads that app anyway (every 30 seconds, signed in the same way), at most 12 new ones a
read, and only for apps such an item uses. They are kept in memory for an hour and never written
to disk or into backups; the database keeps only where each poster is on your app. Looking at a
board never makes Bottleship ask an app for anything, so the app's logs don't show who looked.
Visitors only get a poster for an item they may see, and the page never shows its address on your
app. Plex makes its small posters itself from artwork it already has.

**Cameras (Frigate).** A Cameras item starts admins only. Its small pictures of what Frigate detected
pass through Bottleship the same way as posters: in memory for an hour, never on disk or in backups,
and a page never shows a camera's or Frigate's address. There is no live video. For the zones an
admin picks, Bottleship asks Frigate every 30 seconds what it detected. An alert has only what was
seen, the zone and the camera; a face or number plate Frigate recognised is never read for it. The
database keeps the ids of the last hour's detections in those zones, so each is told once.

**Requests (Seerr).** Only while someone ticked the alert for it, Bottleship asks Seerr every five
minutes for the newest requests. The alert has who asked (their name in Seerr, never an email
address) and the title. Only the number of the newest request is kept, besides the alert itself.

**Is the internet there.** Only while someone ticked the alert for it, Bottleship opens a connection
to a public name server (Cloudflare's 1.1.1.1) every minute and closes it again. When that doesn't
answer it tries Quad9's 9.9.9.9 and the IPv6 addresses of both, and while none of them answers it
tries again every 15 seconds. They see your home's internet address, and nothing is sent.

**GeoMetrikks (visitor map).** If you run GeoMetrikks and connect it, a Visitor map item shows
how many requests, visitors and countries it saw, and the countries with their counts. Bottleship
asks GeoMetrikks only for those numbers, with a read-only key, and keeps only the latest, like every
item; it never asks for addresses, cities, browsers or pages. The item starts admins only.
GeoMetrikks itself keeps visitors' addresses (180 days unless you set it shorter); that is your
GeoMetrikks, under your settings, not Bottleship.

**Access log for GeoMetrikks (off unless switched on).** On Settings → Proxy, the Admin can have
their own Caddy write a log of visits to Bottleship, its sites, its subdomains and the apps behind
its sign-in, for their own GeoMetrikks to put on a map. Bottleship only writes the setting: Caddy
writes the log and GeoMetrikks reads it. Each line has the visitor's address, the page without its
query (so no invite code, one-time pass or key in the address), the time and the answer; every
header is left out (cookies, keys, the browser's name, where the visitor came from). Sign-in pages
are logged like any page (address, time and answer, so the log shows when and from where someone
signed in or failed to); left out entirely are the calls between Caddy and Bottleship
(`/.bottleship/…`), heartbeat addresses (their secret is in the path), Git webhooks and `/metrics`. GeoMetrikks keeps the addresses (180 days unless
set shorter). The Privacy page template has a paragraph to keep when this is on.

**Heartbeat pings (Status, 0.0.5).** Each time a job pings one of its heartbeat's addresses,
Bottleship keeps when, what the ping said (ran, started or failed), how long the run took when it
started with a ping, whether it was a GET or a POST, and the address the ping came from. If the
job gives them, also the exit code (an address ending in a number), a run ID of its own (`?rid=`)
and the first 1000 characters of a short text (the body of a POST, such as the end of a log): the
text is kept as plain text, shown escaped, and never written to a log, so a job should not send
anything secret in it. The secret in the heartbeat's address is never kept, only a fingerprint of
it. Only admins see these pings, on Status, Heartbeats. Only the newest
100 pings of each heartbeat are kept, and they go when the heartbeat is removed.

**Badges of checks (Status, 0.0.5).** A check an admin gives a badge has a picture at
`/badge/<random>.svg` that anyone with the address can see without signing in. It holds the words
the admin typed and the one figure chosen, never the check's name or address, and showing it is not
counted as a visit. The page it is on can see nothing of Bottleship. Without a badge, or after
"Make a new address", the old address answers "not found".

**History of widgets' numbers (step 49b).** For widgets whose app reports a count or a total
(how many downloads, a total speed), Bottleship keeps those numbers: one a minute for 7 days,
then one summary a day (average, lowest, highest) for 90 days. Only the numbers are kept, never
the words on the tile, titles or names. At most 200 numbers are kept across all tiles. Only
admins see them, on the tile's **History** page in the dashboard editor; that includes Co-Admins,
who see the numbers of tiles only the Admin sees, as they see those tiles. Removing a widget
removes its numbers; pointing it at another app or address starts its history again; a number the
app stops reporting goes after 7 days. An admin's alert rule on a number (step 49c) sends the
tile's title, the number's name and its value to the alert places that have number alerts
ticked, whoever reads them there.

**Graph items (0.0.5).** A Graph item draws readings of your hosts, which Bottleship already
keeps, and of Pi-hole (how many queries, how many blocked), qBittorrent (download and upload
speed), Jellyfin (how many streams are playing) and UniFi (the internet's download and upload
speed, from the gateway). Of these apps only the numbers are kept, one a minute for 24 hours, and
only while a Graph item shows that app: no names, titles or addresses looked up. The item starts
**admins only**; if an admin opens it to others, they see the apps' numbers but never the hosts'.

**Weather and news tiles (step 45e).** A weather tile sends a place to Open-Meteo
(api.open-meteo.com, or your own Open-Meteo) **every 10 minutes**. Bottleship keeps
that place only rounded to 1 decimal (about 10 km), sealed like an app's key, and
sends only the rounded place. Open-Meteo also sees your server's internet
address, as any site it asks does, and that the request comes from Bottleship:
each request says `User-Agent: Bottleship` (no version, nothing about you),
which helps the people who run these services. Bottleship doesn't look
up typed place names, so no place name goes anywhere. An air quality tile (s65) does
the same with Open-Meteo's air quality service (air-quality-api.open-meteo.com, or your
own) **every 15 minutes**, up to four requests each time (the index, the UV index,
pollutants and pollen, as its board items ask), sending only the same rounded place. A news tile asks the feed's
own address every 15 minutes. That site sees your server's address and that it is
Bottleship asking, and nothing about who reads the tile.

**Stock, game server, release and timetable apps.** Each is a connection you add on
purpose, and nothing is asked until you do. A stock connection asks Yahoo Finance
(query1.finance.yahoo.com) for its symbol **every 10 minutes**; a Minecraft connection
asks mcsrvstat.us (api.mcsrvstat.us) for the server's name **every 2 minutes**; a
release connection asks GitHub (api.github.com) for the repository's newest release
**every hour**; a timetable connection asks search.ch for the stop's departures
**every minute**. Each service sees the symbol, server, repository or stop you typed,
your server's internet address, and that Bottleship is asking
(`User-Agent: Bottleship`); none sees anything about who reads the tile. The Yahoo
address isn't an official interface and may stop working.

**What is changing (container updates).** When an admin opens that screen, Bottleship asks GitHub
(api.github.com) for the releases of each waiting image whose project page is on GitHub, at most
20 projects, and keeps each answer for 6 hours. Nothing is asked in the background. GitHub sees
which projects were asked about, your server's internet address and that Bottleship is asking
(`User-Agent: Bottleship/<version>`). Separately, on a host that allows updates, Ghostship asks
each newer image's own registry for its labels. A registry may keep the image's config file on
another storage host and send Ghostship there; that host then sees the machine's internet address
too (no login or token goes to it).

**Archive Team Warrior.** A Warrior connection listens to your own Warrior's web page for 2.5 seconds every 30 seconds. It never leaves your network: only the address you gave is asked.

## The cookies Bottleship sets

Online, names start with `__Host-` or `__Secure-` so browsers only accept them
over https from Bottleship's own address. At home (plain http) the plain name is used.
All are `HttpOnly` and `SameSite=Lax`.

| Cookie | Set when | What it is for | Kept for |
|---|---|---|---|
| `bottleship_session` (`__Host-bottleship_session`) | signing in | keeps you signed in | up to 60 days (14 days unused) |
| `bottleship_site_pass` (`__Host-bottleship_site_pass`) | opening a private subdomain | lets you in to that subdomain | up to 60 days |
| `__Host-bottleship_app_pass` | opening an app behind Bottleship's sign-in | lets you in to that app | up to 60 days |
| `bottleship_bind` (`__Secure-bottleship_bind`) | first visit to a private subdomain or app | ties a one-time sign-in link to the browser that asked, so a link sent to someone else is useless; only sent to `/.bottleship/pass` | 15 minutes |
| `bottleship_plex` (`__Host-bottleship_plex`) | signing in or linking with Plex or another sign-in service | ties the waiting sign-in to the browser that started it | 15 minutes |
| `bs_mode` (`__Host-bs_mode`) | picking light or dark with the button in the top bar (while signed in, the choice is also kept on the account) | remembers the choice; holds only `light` or `dark`, nothing else | 1 year |
| `bottleship_plain_look` | only when someone opens `/theme-off` | remembers "show me the plain look", the way back when a custom theme hides the controls | 1 year |

**Cookie audit (step 21, 2026-11-16).** Every cookie above except the last two is
needed to sign in or for security. `bottleship_plain_look` and `bs_mode` are
neither: they are display preferences. They are set only when the person
asks (opens the plain-look address, or presses the light/dark button), and
hold no personal data. They were left as they are, and are reported in the
step 21 plan.

The first five are set without the person doing anything but signing in, and
are strictly for signing in and security, so Bottleship shows no cookie banner. The
last two are only set when the person asks for them.

## Asking whether there is a new release

About a minute after starting, and then once a day, Bottleship asks GitHub for the newest
release's number. GitHub sees your server's internet address, that it is Bottleship asking
and which version. Nothing about people or your setup is sent. It is on to start with. Turn it off, or name another address, in
**Settings**.

## Getting more themes

Only when an admin opens Settings → Appearance (any of its tabs), or presses a button under
**Get more themes**, Bottleship asks `bottleship.tech` for its list of themes, their pictures and
the theme they pick.
That site sees your server's internet address, that it is Bottleship asking (not which version)
and which files were asked for. Nothing about people or your setup is sent, and visitors' browsers
never go there.

## Getting your data, deleting your account

On the account page, everyone can:

- **Download my data:** one JSON file with their name, rank, groups, account
  date, email and whether it is confirmed, ways to sign in (service names
  only), whether two-factor is on, the times their browsers signed in, the
  activity log entries about them, the reports they sent and the answers to them (not the team's notes, who it was handed to, or anyone else's reports; pictures by size only), and the date of the invite they joined with.
  It never has password hashes, two-factor secrets, recovery codes, or sign-in
  tokens. It does not have their ids at Jellyfin, Plex or a sign-in service, or
  admin alerts. An activity entry made by an admin about them has the admin's
  name but not the admin's address, and a failed sign-in on their account keeps
  its time but not the address it came from (it may not have been them).
  Only entries from after the account was made are included.
- **Delete my account:** at once, and it can't be undone. Their logins end in
  every browser, and the account goes the same way as when an admin deletes it.
  The activity log keeps the name it had, and an invite they joined with
  keeps the name they joined with in the invite list until that invite is
  cleaned up (30 days after it ends). If the address is confirmed and mail
  is set up, Bottleship emails a note that it was deleted. Signing in with Jellyfin,
  Plex or another sign-in service again later may make a new, empty account.

Both need proof first: the Bottleship password, or, with none, a sign-in in the last
10 minutes. The first Admin's account can't be deleted.

## The privacy notice and what you can set (round 2)

The page at `/privacy` is written from what is switched on; nobody edits its sentences. For admins:

**Visit counts.** Settings, General, Visit counts is one switch for page counts, breakdowns, counted links, funnels and the Map. It starts **off** on a new install, so a new site counts nothing until you decide to. An install that already counted keeps counting after the upgrade. While it is off, counted links (`/go/...`) still send people on, they just count nothing, so printed links never break. Turning it on shows it on the notice, and members are asked to read it again.

**Yes and No thanks.** Visitors without an account are counted as before (no address or code is kept), so they get no pop-up. A signed-in member's views are counted only after they answer **Yes**, on the privacy page or on their account page under Your choices. The two buttons look the same and neither is chosen first. Until a member answers, nothing about them is counted. They can change their answer at any time. Each answer keeps the member, the notice they saw, the date and the choice.

**Places on the Map.** Off until an admin turns it on; turning it on or off and setting where home is need the two-step sign-in. While on, Bottleship keeps the city, state and country that these seem to come from: streams, sign-ins, failed sign-ins, visits to your sites and apps (when visit counting is on), tries blocked for guessing, and security alerts from your hosts. The city comes from DB-IP's free list inside Bottleship; nothing is looked up online, and the address is not kept for the Map (it waits in memory for a few seconds until it is placed). Kept for 30 days at most; sign-ins and failed sign-ins no longer than a sign-in's address is. Nothing from the home network is placed. A sign-in that worked is kept with the account; a failed one with no name. For streams, Bottleship asks the connected Jellyfin and Plex servers every 15 seconds what is playing and also keeps the user name there, what was played and the device; viewers on your home network are kept that way too, with no place. Only admins see it, the privacy notice says so, and turning it off deletes what was kept from Bottleship; backups made earlier still hold it. See [Where streams come from](JELLYFIN.md#where-streams-come-from).

**Members' devices and places.** Every sign-in to an account (a password, a passkey, Plex, Jellyfin or another sign-in service) keeps the address, device and way in for 30 days, then only the country for 365 days. Failed sign-ins keep nothing here (the activity log has them; the Map, while it keeps places, has their city). Each person sees their own on **Your devices and places**; admins see anyone's from the user list menu, and the countries on the Map (Visitors → See the map → Sign-ins). On the privacy page you can make either time shorter (never longer than 30 and 365 days); shortening asks nobody again.

**Other apps.** An app that is connected, or found running on a paired machine by its exact image name, adds what it keeps about people (what, why, for how long, whether members have an account there). A member sees the apps they have an account in; an admin sees all of them. You cannot delete those sentences. If members really do not use an app, press **Members don't use this** and say why: a line with your reason is added under the app's sentences, and the activity log records it. If something runs that Bottleship has no sheet for, the notice says "This server runs other apps that may keep their own records. Ask the admin." Sheets exist for Jellyfin, Plex, Emby, Tautulli, Jellystat, Seerr, Sonarr, Radarr, Lidarr and Prowlarr, each sentence with its source in docs/plans/reference/2026-12-app-data-sheets.md. They describe the app as it comes: a plugin, an extra log or a setting you changed in the app can keep more, so add that in your own words.

This can't catch an app on a machine Bottleship never sees, or an admin who lies on purpose. It makes honesty the default, and makes lying take effort and leave a record.
