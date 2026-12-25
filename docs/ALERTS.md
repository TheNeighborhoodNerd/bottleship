# Alerts

Bottleship can tell you when something needs you. **Settings → Alerts**: add a place to
send alerts, tick which alerts go there, and press **Send a test**.

At the top of that page, **Everything that can alert you** lists every rule in one place: each
host's limits, container rules, number rules, Status checks and heartbeats, certificates and the
domain's registration. Each row says whether it is on and links to where it is changed; nothing
is changed in the list itself.

The bell at the top of every page holds all of your own alerts; there is no separate page of
them. **New** shows the unread ones, **All** every one, newest first, with **Older** and
**Newest** to go back and forth. Mark each one read or delete it right there, or use **Mark all
read** and **Delete read ones**. An alert about something (an app, a host, a container, a check,
a report) opens it; the others just stay in the list. Old links to `/alerts` open Home
with the bell showing All.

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
| Suricata flagged something | Suricata, through a machine's Ghostship, flagged traffic at or above the alert floor on Settings → Security (high severity only, unless you choose more), and the rule or device isn't muted. The same rule from the same source is counted, not sent again, within the hour. At most 10 of these an hour in all. The alert says only how serious and on which machine, never the rule or an address: the page has those. Ticked for a new place. See [SECURITY_ALERTS.md](SECURITY_ALERTS.md). |
| Suricata stopped, and is running again | Suricata sent no stats for 5 minutes on a machine, and when it does again. "Stopped" is ticked for a new place. |
| Someone's access ends | `member_expired`: an invite gave an account a number of days and its time ran out, so it was locked (see [MEMBERS.md](MEMBERS.md)). Sent once for each account. Not ticked for a new place; it goes to alert services, code plugins and program tokens that ask for it, like "someone joins". |
| Apps, members, requests around Caddy | The same events plugins and programs hear. |

Number rules' alerts tell the tile's name and the number to every place that has them ticked,
even when the tile is for admins only: tick them only for places the right people read. Code
plugins never hear them; a program token hears them only if you allow it.

Suricata's alerts name devices at home and what they did on the network, so they go **only** to
alert services: no code plugin hears them, and no program token can be given them.

The same alert isn't sent again for six hours (a week for certificates and domains), so a
long attack doesn't flood your phone. Machine warnings, number rules and app alerts (an app
going down or coming back) are told once each time they happen instead, because they already
wait before telling; app alerts are limited per check (see above). Each place gets at most 20
of these an hour (30 for sign-in and Co-Admin alerts), then one note that more are held back.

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

