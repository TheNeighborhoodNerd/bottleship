# Alerts

Bottleship can tell you when something needs you. **Settings → Alerts**: add a place to
send alerts, tick which alerts go there, and press **Send a test**.

## Where alerts can go

Paste an address the way you'd give it to Apprise:

| Service | Address |
|---|---|
| ntfy | `ntfys://ntfy.sh/your-topic`, or with a token `ntfys://tk_…@ntfy.example.com/topic` (`ntfy://` for plain http at home) |
| Gotify | `gotifys://gotify.example.com/APP-TOKEN` (`gotify://` at home) |
| Discord | the channel's webhook address, `https://discord.com/api/webhooks/…`, or `discord://id/token` |
| Email | `mailto:you@example.com` (needs email set up, Settings → Email) |

Bottleship sends them itself; nothing else is installed. Tokens are kept locked and never shown
again. Each place shows when it was last sent to, and any problem.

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
| A job didn't check in | A heartbeat (Settings, Uptime) wasn't pinged in time; one alert, then "checked in again" when it is. |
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
