# Alerts

Bottleship can tell you when something needs you. **Settings → Alerts**: add a place to
send alerts, tick which alerts go there, and press **Send a test**.

At the top of that page, **Everything that can alert you** lists every rule in one place: each
host's limits, container rules, number rules, camera zones, Status checks and heartbeats, certificates and the
domain's registration. Each row says whether it is on and links to where it is changed; nothing
is changed in the list itself.

The bell at the top of every page holds all of your own alerts, one short line each. **New**
shows the unread ones, **All** every one, newest first, with **Older** and **Newest** to go back
and forth. Mark each one read or delete it right there, or use **Mark all read** and **Delete
read ones**. An alert about an app, a host or a report opens it (for an app, its page under
**Status**); the others just stay in the list. Alerts with the same title share a line that names every
app or host, and deleting that line asks first. Alerts from before 0.0.6 don't open their app or
host, and neither do some of 0.0.6's own about a host: a restart, updates waiting, a disk filling
up or wrong codes.

Admins also have **Activity → Alerts** (the bell's **See all alerts**): the same alerts on one
line, in the order they came, newest or oldest first, with their whole messages. Alerts within
15 minutes of each other are one card (at most two hours of them), named after what went wrong
first. That is by time only: it doesn't say that one caused the other. A problem that has ended
says how long it lasted; that needs alerts from 0.0.6 on, except for jobs that ping a heartbeat
and Suricata. A host's problem that was told more than once has no length: it isn't known which
alert it began with. Old links to `/alerts` open it for an admin, and Home
with the bell showing All for anyone else.

## Where alerts can go

Paste an address the way you'd give it to Apprise:

| Service | Address |
|---|---|
| ntfy | `ntfys://ntfy.sh/your-topic`, or with a token `ntfys://tk_…@ntfy.example.com/topic` (`ntfy://` for plain http at home) |
| Gotify | `gotifys://gotify.example.com/APP-TOKEN` (`gotify://` at home) |
| Discord | the channel's webhook address, `https://discord.com/api/webhooks/…`, or `discord://id/token` |
| Matrix | `matrixs://ACCESS-TOKEN@matrix.example.org/!roomid:example.org` (`matrix://` for plain http at home). See below. |
| Email | `mailto:you@example.com` (needs email set up, Settings → Email) |
| Slack | the incoming webhook's address, `https://hooks.slack.com/services/A/B/C`, or `slack://A/B/C` |
| Any webhook | `jsons://example.com/path`, with a bearer token `jsons://TOKEN@example.com/path` (`json://` for plain http, only to a home address). Bottleship posts `{"title", "message", "source": "bottleship"}`. |

Bottleship sends them itself; nothing else is installed. Tokens are kept locked and never shown
again. Each place shows when it was last sent to, and any problem.

### Alerts in a Matrix room

Make a bot account on your Matrix server (Synapse or Tuwunel), join it to the room, and take
its access token. In Element the room's id is under **Room settings → Advanced** (it starts with
`!`); an alias such as `#room:example.org` is not accepted because it can be moved to another
room later. Then paste `matrixs://TOKEN@your.server/!roomid:example.org`.

- **Send a test** works before you rely on it. The alert arrives as plain text. It mentions no
  one, whatever its words say (`@room` included).
- **Encrypted rooms are refused**, with that reason on the page. Bottleship can't encrypt messages
  yet, so they would arrive unprotected. It looks again before every send, because a room can be
  encrypted later.
- If the bot isn't in the room, or the token is wrong, or the server says to slow down, the page
  says so in those words. A send that is tried again keeps one transaction number, so the room
  never shows the same alert twice.
- Plain `matrix://` is only accepted for a server on your home network. Never put the token in a
  message; it is kept locked like the others and never shown again.
- Ghostship's own watching of Bottleship (when Bottleship itself is down) can't use a Matrix
  room; give it one of the other places as well.

## Your alerts on a dashboard

A dashboard's **Alerts** item shows what is wrong now. In its settings, **Show: My alerts, as in the
bell** makes it each person's own alerts instead, the newest 20. **Refresh** looks at once (it also looks
every 30 seconds), and **Select** picks several to delete, after asking. It is the bell's own list, so
what is deleted here is gone there too, and nobody sees or deletes anyone else's. **Play a sound for new
alerts while this dashboard is open** is off until it is switched on, and holds for everyone who has that
dashboard open.

## Quiet hours

**Settings → Alerts → Quiet hours**: one time, on the days you tick, in which nothing is sent to the
places above. It is off until you switch it on. Times are in the site's time zone, and an end before the
start is on the next day (23:00 until 07:00).

- Checks, limits and rules keep running. The bell and **Activity → Alerts** get every alert, and those
  that weren't sent are marked **Held back by quiet hours**.
- **Send urgent alerts anyway** lets two through: a host going offline, and a drive that says it is
  failing. If it is well again before quiet hours end, that is sent too. Bottleship itself stopping is always sent, by the host that watches it.
- **When quiet hours end, one message** goes to each place that would have been sent something: how many
  alerts were held back, what is still wrong (apps, hosts, the scheduled backup), and the others, like a
  sign-in from somewhere new, by name. It names only the kinds that place takes. Nothing held back: no
  message. If no place accepts it, it is tried again every 15 minutes, for up to two days.
- An app that kept changing just before quiet hours, whose latest state was promised for when the hour is
  over, gets that afterwards too.
- **Send a test** always sends. Programs and code plugins hear events as before.
- Only the Admin can change them. A Co-Admin sees how they are set.

To stop checking something while you work on it, use a maintenance time instead
([UPTIME.md](UPTIME.md#maintenance-times)).

## What is alerted

| Alert | When |
|---|---|
| A certificate is about to run out | Checked daily for Bottleship's domain and every subdomain (when online), and for every `https` app uptime watches whose certificate the system trusts (an app behind its own public certificate): 14 and 3 days before. A machine with its own certificate (Proxmox, a NAS) can't be told and isn't warned about. Caddy normally renews certificates itself, so this means something is wrong. |
| A domain is about to run out | Daily, **only if you switch it on**: it asks the public registry (RDAP, through rdap.org), which tells rdap.org your domain name. 30 and 7 days before. |
| An admin signs in from somewhere new | An address (for IPv6, its /64) not seen for that admin in 90 days. |
| A Co-Admin changes something the Admin made | For now: a Co-Admin revoked one of the Admin's program tokens. Co-Admins may do this (they run the site too); the Admin is told who did it. On by default wherever "signs in from somewhere new" goes. |
| Many wrong passwords | An address is stopped by the guessing limit, or one account gets 20 wrong passwords in an hour. |
| A backup failed | A scheduled backup failed. |
| No recent backup | Scheduled backups are on, but there has been no good one for over two days. |
| A number needs attention, and is back to normal | Your own alert rules on widgets' numbers (see [HISTORY.md](HISTORY.md)): one alert when a number has been above or below its value for the rule's minutes, one when it has been back for the rule's minutes. Ticked for a new place; places added before need it ticked by hand. At most 10 of these an hour in all, so they never crowd out the others: the rest wait for the next hour. |
| An app stops answering, answers again, or still isn't answering | Status checks (Settings, Status checks; the Status page). **Every change is told**, like Uptime Kuma: down, up, down again, each time. A check that is down at its very first look is told too (one that is up at its first look is not). While an app stays down you can have it told again: on a check's timing (Settings, Status checks) set "Tell again while it stays down" to a number of missed checks, 0 (the usual) never tells again. The repeat is the event `app_still_down`, "an app is still not answering". It goes wherever "not answering" goes, and has no tick box of its own. On a check's page (Status, then the check) you can choose which places hear it: every place that takes app alerts (the usual), or only the ones you tick. That choice is forgotten if the check goes away for 30 days or its address changes. At most 6 of these an hour for each check, so one app that keeps flapping can't use up a place's alerts: the sixth says it keeps changing, and that check is quiet until the hour is over. |
| A job didn't check in | A heartbeat (Settings, Uptime) wasn't pinged in time (by its wait, or by its cron schedule in its time zone, plus its extra time); one alert, then "checked in again" when it is. |
| A job started and didn't finish | A heartbeat that is given a longest run time had a run start (its `/start` address) and not finish within it; one alert, then "checked in again" when it finishes. Places that already hear "didn't check in" get it too. |
| An app is open without its sign-in | Another router in Traefik serves an address that Bottleship guards, or the sign-in was taken off Bottleship's own. It names the address and the router. Bottleship looks once a minute, and tells you once for each router. Only while Traefik is Bottleship's proxy. Ticked for a new place; places added before need it ticked by hand. |
| A camera saw something | Frigate detected something in a zone you picked (edit Frigate in Settings, Apps). It says what, which zone and which camera, never a recognised name or number plate, and has no picture. At most one every 5 minutes for a zone and 10 an hour in all. Ticked for a new place; places added before need it ticked by hand. |
| Suricata flagged something | Suricata, through a machine's Ghostship, flagged traffic at or above the alert floor on Settings → Security (high severity only, unless you choose more), and the rule or device isn't muted. The same rule from the same source is counted, not sent again, within the hour. At most 10 of these an hour in all. The alert says only how serious and on which machine, never the rule or an address: the page has those. Ticked for a new place. See [SECURITY_ALERTS.md](SECURITY_ALERTS.md). |
| Suricata stopped, and is running again | Suricata sent no stats for 5 minutes on a machine, and when it does again. "Stopped" is ticked for a new place. |
| Someone's access ends | `member_expired`: an invite gave an account a number of days and its time ran out, so it was locked (see [MEMBERS.md](MEMBERS.md)). Sent once for each account. Not ticked for a new place; it goes to alert services, code plugins and program tokens that ask for it, like "someone joins". |
| A host has security updates waiting | A host's waiting system updates include security ones. At most once a week for each host. Needs a host whose Ghostship reports its updates. Ticked for a new place. |
| A host restarted | A host's first reading after a start says it has just started, whether you restarted it or not: when it started, and how long it had been running. Ticked for a new place. |
| A disk will be full soon | At the pace it has been filling over the last two weeks, a host's disk is full in less than two more. It needs a week of readings first. One big copy, or a folder that is emptied every week, isn't taken for a pace. Told once, and again after two weeks if it is still so. Ticked for a new place. |
| New versions of your apps are waiting | A host's Ghostship found newer images for containers there. It looks once a day by itself, on hosts that allow `update`; ticking this asks no registry anything more. Each newer version is told once, at most one message a day for each host. (With a Ghostship older than 0.0.6, or where only Podman's own check answers, a container is told again only after it was updated.) |
| The internet at home was down | Told once it is back, with from when to when. Outages under two minutes aren't told. To notice one, Bottleship opens a connection to a public name server (1.1.1.1, and 9.9.9.9 when that doesn't answer) every minute and closes it again, every 15 seconds while neither answers; nothing is sent over it, and it is only done while a place has this ticked. |
| A device you choose goes offline | Tick **Tell me when it goes offline** on the device's page (Network, then the device). Told once when it hasn't been seen for ten minutes, and again only after it was back. **It needs a router or Wi-Fi controller that says who is there**: UniFi and Omada, or MikroTik, OPNsense and pfSense, whose lists can keep a device for up to about half an hour. If only your hosts or an OpenWrt router see it, the alert can come an hour late or not at all, because their lists keep a device long after it has gone; Pi-hole and lists of handed-out addresses don't say it at all. The device's page says so under the tick. Phones sleep and leave often: choose things that are always on. |
| Someone asked for a film or show | A new request in a connected Seerr, asked for every five minutes and only while a place has this ticked. It says who asked, by their name in Seerr (never an email address), and the title. |
| A summary once a week | On Sunday, after nine in the morning in your time zone: apps that were down, whether the backups ran, new devices and the fullest disk. |
| An app is answering slowly | Every check of the last ten minutes took at least three times as long as usual, and at least a second longer. Usual is the middle answer time of the last week. Told once, until it has answered normally again. It goes to the places its check chose, like the other app alerts. Looked for only while a place has it ticked. |
| A new version of Bottleship is out | Once for each release, from the daily version check. Not while that check is off. Ticked for a new place. |
| A network cable or port slowed down | A switch port has run slower than it did for ten minutes. It needs a switch that Ghostship reads over SNMP, and is looked for only while a place has it ticked. A computer that lets its cable run slowly while it sleeps can set it off. |
| Apps, members, requests around Caddy | The same events plugins and programs hear. |

Number rules' alerts tell the tile's name and the number to every place that has them ticked,
even when the tile is for admins only: tick them only for places the right people read. Code
plugins never hear them; a program token hears them only if you allow it.

Suricata's alerts name devices at home and what they did on the network, so they go **only** to
alert services: no code plugin hears them, and no program token can be given them. The same goes
for what a camera saw.

**New sign-in to your account** is not in this list and has no tick: when someone's account is
signed in to from an address that isn't among their kept sign-ins (30 days, or fewer if you set
that; see [PRIVACY.md](PRIVACY.md)), that person is told, and nobody else. After a longer break only
another country counts as new. It is in their bell, and by email when email is set up and their
address is confirmed. There is no switch for it. The very first sign-in isn't told, and neither is the same place
again; another new place is told every time, also within six hours. (For an admin, the bell shows "An admin
signed in from somewhere new" instead, which also goes to the places above, and is judged by 90
days.)

The same alert isn't sent again for six hours (a week for certificates and domains), so a
long attack doesn't flood your phone. Two are told sooner than that: a job that checks in again,
and Suricata running again, each time a problem with it was told since the last time. Machine warnings, number rules, app alerts (an app
going down, coming back or being slow), a chosen device offline, a slower link and requests are told
once each time they happen instead, because they already
wait before telling; app alerts are limited per check (see above). Each place gets at most 20
of these an hour, then one note that more are held back. Room is kept on top of that: 5 for a host
going offline or a drive that says it is failing, and 10 for sign-in and Co-Admin alerts.

## Container alerts (rules you write)

**Containers → Alerts** (admins only) holds rules about containers, as in Dozzle. Each one is
checked on the machine by Ghostship, so only matches cross the network. Three kinds:

- **Log lines**: a line contains some words, or matches a regular expression; optionally only
  errors, or only stderr. A stack trace counts as one entry with its line.
- **Processor or memory**: above a percent for most (80 %) of a window of 15 s to 5 min,
  sampled every 5 seconds. Processor can pass 100 % (each core is 100).
- **Stops**: stopped, out of memory, restarted, unhealthy, or updated. Exit codes are named by
  signal (137 is SIGKILL).

A rule watches containers by name, image, label, stack or host, or every container. A wait
(0 s to 6 h) holds the alert back until the trouble has lasted that long. Each rule sends at most
10 alerts an hour; the page says when a rule's hour is used up. Log words that look like secrets
are hidden.

Container alerts go to every place with **Container alert** ticked. "Try it on the last 2 hours"
shows what a log rule would have caught (up to 10 containers, the newest 500 lines of each).

Ghostship never reads the logs of a container labelled `ghostship.deny=logs`, nor of
Bottleship's, Ghostship's or Caddy's own containers unless they are labelled
`ghostship.allow=logs`.

