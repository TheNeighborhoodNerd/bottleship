# Intrusion alerts: how Ghostship reads Suricata

Step 50 (`f143`). Suricata watches network traffic in its own container and writes what it finds
to a log file (`eve.json`). Ghostship reads that file and sends the alerts to Bottleship. How to
run Suricata itself is in [SURICATA.md](SURICATA.md).

## Turning it on

Only on the machine, never from Bottleship:

```yaml
    volumes:
      - /srv/suricata/log:/suricata:ro
    environment:
      GHOSTSHIP_ALLOW: "stats,temperatures,disks,suricata"
      GHOSTSHIP_SURICATA_EVE: "/suricata/eve.json"
```

- Both are needed. `suricata` without `GHOSTSHIP_SURICATA_EVE` stops Ghostship with a message,
  like `sweep` without `GHOSTSHIP_SUBNET`.
- Once the path and the mount are there, the machine's own code can turn `suricata` on and off from
  Bottleship, like `sweep`. A passkey can't, and nothing from Bottleship changes the path.
- **The log folder must be a read-only mount of its own**, with `eve.json` directly in it (like
  `/suricata/eve.json` with `-v /srv/suricata/log:/suricata:ro`). When it starts, Ghostship asks
  the system whether that folder is mounted read-only, and checks it is a mount of its own (not a
  folder inside one, which Suricata could swap for a link). Anything else (not read-only, not
  there yet, a folder further in) and it reads nothing, and says why in `docker logs ghostship`.
  Fix the mount and start Ghostship again.
- Ghostship gains no rights for this: no capture, no root, no open port.

## What Ghostship reads

- It starts at the end of the file (no old alerts again), and follows the file when it is
  rotated (a new file) or emptied. After a rotation it reads the old file to its end first, so
  nothing is lost even when that takes more than one look.
- It reads at most 8 MB a look. If it falls more than 64 MB behind (a flood of alerts, or
  Ghostship stopped for a long time), it jumps to the end and reports how much it skipped
  (`skipped_bytes` in the health), so the Security page can say alerts were missed.
- A known limit: if the file is emptied and then written past the point Ghostship had read, all
  within one look (10 seconds), Ghostship doesn't notice it was emptied and misses those first
  lines. The guide rotates by renaming the file, which is always noticed.
- The file is opened by name inside its folder, never through a link, and must be a plain file
  (not a pipe or a device).
- Only `alert`, `anomaly` and `stats` lines. Any other kind (DNS, web, TLS, connections) is
  dropped before it is read.
- From an alert it keeps only: time, rule id and name, category, severity, protocol, source and
  destination addresses and ports, and the interface. Never payloads, packets, or web, TLS or DNS
  details. For an anomaly, its name (like `decoder.ipv4.trunc_pkt`) stands in for the rule name
  and its type for the category.
- Every line is treated as hostile:
  - over 16 KB: skipped and counted;
  - nested more than 16 deep, broken, or the wrong types: refused and counted;
  - text is cut to 256 characters, with control and invisible characters taken out. It is still
    untrusted: Bottleship escapes it wherever it is shown, so a rule name with HTML shows as text.

## What it sends

- **Repeats are grouped.** The same rule from the same source address within an hour of the first
  is counted, not sent again. When that hour is up, the count goes in the next report and
  Bottleship adds it to the first alert's row.
- **At most 100 alerts a minute.** Past that, only a count ("N more").
- **Suricata's health**, about once a minute: packets seen, packets dropped by the kernel and in
  capture (interface drops and errors), rules loaded and how long since they were loaded (from
  `stats.detect.engines`, when Suricata gives them), and its uptime. If no `stats` line comes for
  5 minutes, it reports **Suricata stopped**, and again when it is back.
- **While Bottleship is away**, alerts go in the summary of time away instead, one line per rule
  with how many times (at most 20 rules; the rest are one "Other rules" count), plus "Suricata
  stopped" if it did. When the summary is full, the least serious line makes room, never a more
  serious one. A severity 1 alert counts as critical, so the summary's alert goes out.
- **No rule names in alerts or the activity log.** Bottleship writes the summary's words as "7
  Suricata alerts, see Settings → Security": those words go in the activity log and, as an
  alert's subject, to alerts, webhooks and API tokens that hear machine warnings. The rules
  themselves are only on the Security page.

Ghostship looks at the file every 10 seconds and sends at most one report each time.

## In Bottleship: Settings → Security

Step 50b (`f144`). Admins only (Admin and Co-Admins; members get "not allowed"). It works without
JavaScript and on a phone, and every list is a real table.

- **Suricata on each machine:** running or stopped ("no report for over 10 minutes" when its
  last report is older than that), packets dropped (a warning above 1 %), rules
  loaded and how old they are (a warning past 7 days), and when it last reported. Alerts over the
  100-a-minute limit and lines Ghostship refused are counted there too.
- **What Suricata flagged**, in three views:
  - **Newest first:** the newest 200 alerts of the last 30 days, with the rule, its severity, where
    it came from and went to (with each device's name from the network map, see
    [NETWORK.md](NETWORK.md)), the machine, and how many times.
  - **By rule** and **by device** (the address it came from): how many times and when last,
    counting alerts older than 30 days too. Each row has a **Mute** link. Anomalies (broken or
    odd traffic) all have rule number 0, so they are told apart by their name here, when
    counting repeats, in the counts and in mutes.
- **Mute** a rule, or a device, for a day, a week or for good. A reason is needed, and goes in the
  activity log. A device the network map knows is muted by its hardware address, so all its
  addresses are; any other address is muted on its own. A muted device or address is muted at
  **either end** of an alert: as where it came from or where it went. Muted alerts are still
  listed, just never sent. A mute that has ended is removed within the hour. When a Co-Admin
  mutes, unmutes or changes the floor, the Admin's alert says only what kind of change ("Kit
  changed the Security page (muted a device for a week). See the activity log."); the rule,
  device, address and reason are only in the activity log.
- **Alert floor:** which security alerts are sent through Settings → Alerts: high severity only (the
  default, Suricata's severity 1), high and medium, high to low, or everything. Everything is still
  listed whatever the floor.

Rule names, categories and protocols come from Suricata's log and are untrusted: the page shows
them only as text (a rule called `<script>…` shows those characters), and they never leave
Bottleship in an alert. Times on the page are Bottleship's own (when an alert arrived and was last
seen), never Suricata's, so a wrong clock on a machine can't put an alert at the top for good.

### Which alerts are sent

After each report from Ghostship, for each new alert:

1. **A repeat within the hour is counted, not sent.** The same rule from the same source address
   on the same machine, within an hour of the first (by Bottleship's clock, less a minute's
   slack, and never a "first" from the future after a clock stepped back), adds to the first
   one's count (Ghostship groups repeats too, but forgets when it restarts). A report's counts
   of earlier repeats are added before its new alerts, so a new hour's first alert stays its own.
2. Below the floor, or muted: listed only.
3. **At most 10 intrusion alerts an hour** in all; the 10th says more are only listed. Each
   service's own limit (30 an hour) applies as well.

The alert says only how serious and on which machine: "Suricata flagged a high-severity alert on
Media server. See Settings, Security." **No rule name and no address** goes to an alert service:
they are untrusted text, and the service is outside your home. **Suricata stopped** (no stats for 5 minutes) and **Suricata
is running again** are sent too, once each time it changes, whatever the floor. Alerts learned
from a summary of time away aren't sent again one by one: that summary has its own alert.

The three event kinds (`intrusion_alert`, `suricata_stopped`, `suricata_back`) go only to alert
services. No code plugin can hear them, a program token can't be given them, and the API never
sends them, even to a token that somehow has the grant.

### What is kept

Migration 68 (50a) and 69 (50b), only for a machine that allows `suricata`:

- `security_alerts`: one row per alert, with `times` and `last_at` for its repeats. Rows from a
  summary of time away have `while_away = 1` and no addresses. Kept 30 days, then folded into
  `security_alert_counts` by an hourly tidy, for every machine (also one that stopped
  reporting). **At most 100,000 per machine:** past that the oldest are folded into counts at
  once, one alert says so the first time, and the page names the machine.
- `security_alert_counts`: after 30 days, only how many times per machine, rule (anomalies by
  name) and source address, with when first and last and the rule's newest name. Counts add up;
  they are never replaced. Kept a year. Past 20,000 for a machine, the oldest lose their address
  (added to the rule's count with none), so the page's views stay quick.
- `suricata_health`: one row per machine, from the latest report, with counts of alerts over the
  limit (`more`), lines refused (`refused`) and bytes skipped for falling behind
  (`skipped_bytes`).
- Suricata's time for an alert is kept within a month before and an hour after Bottleship's
  clock.
- `security_mutes`: the mutes in effect, with their reason.
- `security_settings`: the floor, and this hour's count of intrusion alerts sent.

No plugin, API event or token can read them.

## With an older Bottleship

Nothing breaks. Ghostship sends Suricata's alerts only to a Bottleship that says it knows them:

- Ghostship's first message lists the feature `security`.
- A Bottleship that knows it answers, once a connection, with `security_wanted`. One that doesn't
  (older, or a Ghostship that is older) never sends or gets anything new.
- Until that answer comes, Ghostship sends no alert reports and keeps Suricata's lines out of a
  summary of time away. They wait, within the usual limits (past those they are counted), and go
  once a Bottleship that knows them connects. So an older Bottleship simply gets no Suricata
  alerts, and the connection stays up.
