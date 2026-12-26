# Uptime and the status page

**Settings → Status checks** lists every address Bottleship checks: each dashboard app, each app
connection, and each website once Bottleship is online. Every minute it asks each for its front page:

- **Up**: any answer below 500 within ten seconds. **Down**: no answer, a time-out, or an error
  5xx, twice in a row (so one lost packet isn't a false alarm).
- Going down and coming back are alerts you can choose on **Settings → Alerts**.
- For each address: since when it is up or down, the last 24 hours and 30 days as a percentage, the
  average answer time, and the last 90 days as a strip. Tile lights on dashboards come from the
  same checks. An address can be left out ("Don't check this address").
- Each check is kept a week; a daily summary 90 days.

## The Monitor page: your checks, side by side

**Status → Monitor** (an admin page) is the everyday view. Your checks are listed on the left,
and the one you choose opens on the right. On a phone the list comes first, and a chosen check
takes the whole screen with a link back.

- Each row has the check's light and word (Up, Down, Paused, Maintenance), its name, how much of
  the last day it answered, and a small pulse line of its latest checks. Down checks come first
  and paused ones last. Opening a check keeps your search, the Up, Down and Paused filter and the
  tag you picked.
- With nothing chosen the right side shows the counts, the last round, **Check everything now**
  and one pulse line for everything.
- A check's own page has its numbers, a big pulse line, the answer time graph, the 90 days, when
  it went up or down, and who is told (see **Settings → Alerts**).
- The heartbeat is real: every beat is one saved result. A sharp beat answered, a lower one
  answered slowly, a tiny bump missed and is tried again, and a flat line is down. In the list
  the last 48 results play again and again, with a break in the line where they start over; a
  check that is down stands still. With less motion asked for, on the device or on your account
  page, nothing moves. Otherwise they all move, however many there are: a slow device draws
  fewer pictures a second.
- Under the line on a check's own page are the same results as bars: solid answered, stripes
  rising missed, stripes falling down. Hover one, or Tab to them and use the arrow keys, to
  read the time and the answer. Time up, downtime and missed checks are for the last 24 hours;
  time with no results counts as neither up nor down.
- The colours are the theme's own. A theme can set `--beat-up`, `--beat-slow`, `--beat-retry`,
  `--beat-down`, `--beat-glow` and `--beat-grid` on `:root` to have others.

### Adding a check

**Add a check** opens on **Web page**. Choose another kind (Port, DNS, Ping or Heartbeat) from the
links above the form, which work without JavaScript, then fill in the fields for it. After you
save a check, open it and choose **Edit** to set how often it is asked, how many tries before it
is down, the time limit, the codes, upside down and who is told.

- **Web page**: any address, asked exactly (`https://example.com/status?x=1` is asked as typed,
  not its front page). Bottleship never asks a link-local address, its own port or Caddy's admin
  port. Up is any answer below 500, unless you set the page, word, codes or time limit on the
  check's settings. An address another check already holds is not added twice: the form says so.
- **Test** shows what Bottleship gets and saves nothing. At most ten tests a minute for each admin.
  The form is filled in again with the result, so it works without JavaScript.

### Pause, Edit, Clone and Delete

On an open check:

- **Pause** stops asking it and sends no alerts; **Resume** asks it again at the next round.
- **Edit** opens the check's settings (how often, tries, time limit, codes, upside down, tell
  again). On a web page check it also has the address: change it and the check's history, alerts,
  group and tags come with it. An address another check already asks is refused. A check that
  comes from an app or a site says where it comes from, and only its timing and alerts change.
- **Clone** opens the Add a check form with the kind and the name filled in and no address. It
  saves nothing until you add it.
- **Delete** asks first, then removes the check, its history and its alert choices. A check that
  comes from an app, an app connection or a site can be deleted too: that thing stays, and the
  check is listed under **Removed checks**, where **Check again** turns it back on (a connection
  to a public service, below, is not listed: add it again with **Add a check**). Its address is
  changed on the app itself (the check's **Edit** page links there).

One address has one check, however it is spelled (`https://name` and `https://name:443` are the
same). An app with an **Address to check** is checked there only, not also at the address a click
opens.

- **Taking an app off its last dashboard stops its check**, unless something else shows it (the
  menu, a subdomain, a connection, a website, a check of your own, a group, the public status
  page). It is listed under
  **Removed checks**, and its history is kept for 30 days: put the app back and it carries on.
  Apps that were never on a dashboard, such as imported ones, are checked as before.
- **Connections to public services** that widgets read (weather, air quality, share prices,
  Minecraft server status, GitHub releases) are not checked. One that already was stays until you
  delete it.

Tick boxes on the list pause, resume or delete several checks at once; deleting asks first.
Pausing, deleting and changing an address need two-factor and go in the activity log.

### Groups and tags

With at least one group, **Status → Monitor** shows a panel per group and one line per check, the
down ones first. A heading says how many are up ("7 of 8 up · 1 paused"), counting the groups
inside it, and a group is down when any check in it is. Checks in no group come last, under
**No group**.

- **New group** makes one, inside another if you like (up to ten levels, 200 groups). Two groups
  may have one name if they sit in different places.
- **Rename**, **Move** and **Delete** are in each heading. Move changes the order, or puts the
  group inside another. Deleting a group keeps its checks: they, and the groups inside it, move up
  a level.
- To move checks, tick them, choose a group beside **Move to** and press **Move selected**. With a
  mouse you can also drag a check onto a group (a ticked one takes the other ticked ones along),
  or drag a group's heading onto another to put it before that one.
- A page holds about 100 checks (the pager can change that) and never cuts a top-level group in two.

Open a check and choose **Group and tags** to set both there. A check has one group and any tags.
Tags take one of the theme's colours, and always show their name too; click a tag above the list to
show only the checks with it. The Uptime Kuma import keeps Kuma's groups, with their nesting.

### Maintenance times

**Status → Monitor → Maintenance times.** Choose a one-off time (a start and an end) or a weekly
one (days, a start time and a length in minutes), then the checks, or whole groups, it covers.
A group covers the groups inside it too.
Times are in the site's time zone, and a weekly time keeps its clock time when the clocks change.

While one is on, its checks are not asked, send no alerts and are not counted against uptime.
The Monitor page and the public status page say **Maintenance** for them. When it ends the checks
are asked again at the next round, and one that is down then is told as usual.

To keep checking but have nothing sent at night, use [quiet hours](ALERTS.md#quiet-hours).

## An app's own health page

Some apps have a page that says how they really are, not only that they answer. A check can ask
that page instead of the front page. Under each address on Settings, Uptime:

- **Page to ask**: a path on that same address, such as `/health`. It can't name another machine,
  and `..` and `%` aren't allowed. Then only a success (200 to 299) counts as up; a redirect (to
  a sign-in page, say) or an error counts as down.
- **Word the answer must have**: such as `ok`. Then the check is up only when the page answers
  with that word on its own (not inside another word), so an app saying `degraded` is down.
- Leave both empty for the usual check. For an app connection whose integration knows the app's
  health page, empty means that page: Grimoire asks `/health` (it must say `ok`), Logchef
  `/api/v1/health`, Warpgate `/@warpgate/api/info`, Home Assistant `/manifest.json`, Forgejo or
  Gitea `/api/healthz` (503 when its database or cache fails), Ollama `/api/version`, World
  Monitor `/api/health?compact=1` (up while it answers; its own verdict is on the tile),
  Glances `/status` (4: `/api/4/status`) and Netdata `/api/v1/info`. Proxmox, Matomo and OctoPrint use the
  front page. Type `/` to ask the front page instead.
- **HealthLog**: set the page to `/api/health` and the word to `ok`. HealthLog says `degraded`
  (with an error 503) when something is wrong, and that now shows as down.

Nothing is sent with a health page: never a connection's key. Changes are in the activity log.

## TCP, DNS and ping checks

For things with no web page, add a check by hand: **Status → Add a check**, then the kind:

- **TCP**: a machine and a port, such as `nas` and `22` for SSH, `1883` for MQTT or `5432` for a
  database. Up when the port accepts a connection. Nothing is sent, and the connection is closed
  straight away.
- **DNS**: a resolver (Pi-hole, AdGuard Home, your router; port 53 unless you give another) and a
  name it should know, such as `nas.home`. Up when it answers with at least one IPv4 address for
  that name. "No such name", a server failure or no answer counts as down.
- **Ping**: just a machine, such as a switch, a printer or a camera. Up when it answers one ping
  (an ICMP echo) within the time limit. A machine whose firewall drops pings always shows as down:
  use a TCP check of one of its ports instead.

Bottleship pings with the ping socket Linux gives programs that aren't root, so its container needs
no extra rights (no `NET_RAW`, no `privileged`). Linux allows it for the groups in
`net.ipv4.ping_group_range`, which only covers the container itself:

- **Docker** allows every group, so pings work as they are.
- **Podman** allows only root's group. Add this line under `[Container]` in `bottleship.container`
  (the [install guide](INSTALL.md) has it), then `systemctl --user daemon-reload` and
  `systemctl --user restart bottleship`:

  ```ini
  Sysctl="net.ipv4.ping_group_range=65532 65532"
  ```

  65532 is the group Bottleship runs as. With `podman run`, it is
  `--sysctl "net.ipv4.ping_group_range=65532 65532"`.

  Rootless Podman sends the ping out through a helper running as your own account, so **the
  computer itself must allow pings for your account too. Ubuntu 24.04 doesn't**, and then every
  ping check shows down. Check with `sysctl net.ipv4.ping_group_range`: if it doesn't end in a large
  number, run this once. It lets programs on that computer send pings, and stays after a restart:

  ```sh
  echo 'net.ipv4.ping_group_range=0 2147483647' | sudo tee /etc/sysctl.d/90-ping.conf
  sudo sysctl --system
  ```
- With `--network host` (Docker or Podman), the computer's own setting applies instead.

If the add form says this system doesn't let Bottleship send pings, the `Sysctl` line is missing.

Each check is listed with the rest (as `tcp://nas:22`, `dns://192.168.104.2:53/nas.home` or
`ping://printer`), with the
same two-misses rule, history, status page and alerts. The same address rules as widgets apply:
never a link-local address (where cloud machines keep their secrets), and never Bottleship's own
port or Caddy's admin port on this machine. Removing a check removes its history too.

## Moving from Uptime Kuma

If your checks are in Uptime Kuma, Bottleship can bring them over: **Settings → Import**, or the
link on **Settings → Status checks** while there are no checks yet.

- **Kuma runs on a host with Ghostship**: press **Import** under **Found on your hosts**. Nothing to
  stop or copy; the host has to allow `app_files` once
  ([Moving from another app](IMPORT.md#found-on-your-hosts)). Otherwise, with a file:
- **Uptime Kuma 2**: stop Kuma fully (`docker stop uptime-kuma`), then upload `kuma.db` from its
  data folder. Copying it while Kuma runs can leave the checks behind in a `kuma.db-wal` file
  beside it; Bottleship says so if it finds no checks. Kuma on MariaDB (its `db-config.json` says
  so) can't be read this way.
- **Uptime Kuma 1**: in Kuma, **Settings → Backup → Export**, and upload the file it saves.
- Kuma keeps its history in the same file. If it is over 512 MB, in Kuma choose **Settings →
  Monitor History → Clear all statistics**, then **Shrink database**, and copy it again.

You then see what each check becomes, and nothing is saved until you press **Import these
checks** (an admin signed in with two-factor; you are asked to confirm it's you):

- **HTTP and keyword checks** become apps in the app list (**Dashboards → Apps**), checked at their
  machine's front page, or at the address's own page as its health page, with the keyword as the
  word to find. Bottleship looks for one whole word, in any case, in the first 16 KB, and doesn't
  follow redirects, so a keyword of several words is left out. Several checks on one machine become
  several apps sharing that machine's one check. Deleting such a check leaves the app.
- **TCP port checks**, **DNS checks** (A, AAAA, CNAME, MX and TXT records) and **ping checks** become TCP, DNS and ping checks.
- How often, retries, upside-down mode, the status codes, a time limit you chose, and "tell again
  every" come with each check; one paused in Kuma (or in a paused group) comes in paused. Kuma
  checks every so many seconds and Bottleship every so many minutes, so that is rounded, and said.
- **Left out, each with the reason**: push checks (use a heartbeat), Docker containers (Ghostship watches those), checks that
  sign in, send headers or a body, use a proxy or another method than GET, an address with a
  password or a key in it (never kept, nor shown: only its machine is), anything Bottleship already
  checks, and the other kinds of check Kuma has.
- Icons are matched by name from the icon library, as with the Homarr import.

## Heartbeats, for jobs Bottleship can't watch

A backup on another machine, a timed task or a script can't be asked "are you up?". Instead it
tells Bottleship each time it runs. On Settings, Uptime, under **Heartbeats**, give the job a
name, how often it runs at least, and how much extra time it may take. Bottleship shows its own
address once:

```
curl -fsS -m 10 --retry 3 https://your-bottleship/heartbeat/hb_…
```

Put that at the end of the job (after the part that matters, so a failed backup doesn't ping).
If no ping comes in time, you get one "A job didn't check in" alert, and "checked in again" on
the next ping.

- The address is the only thing a job needs, and it can only say "I ran". Bottleship keeps
  just a hash of it, so it can't be shown again: if it's lost, remove the heartbeat and make a
  new one.
- A ping answers `204 No Content`, so the address never shows up on the visits page.
- Your Caddy may log the addresses it passes on; keep its log private, or switch logging off for
  `/heartbeat/*`.

## Prometheus, if you keep it

First turn on **Prometheus metrics** in **Settings → General**; it is off until you do. While
it is off, `/metrics` answers "not found" to everyone.

Bottleship doesn't need Prometheus, but if you run one it can read Bottleship's own numbers at
`/metrics`. Under **Prometheus** on Settings, Uptime, make a scrape token (shown once) and add a
job like this:

```yaml
scrape_configs:
  - job_name: bottleship
    scheme: https
    authorization:
      credentials: bsm_…
    static_configs:
      - targets: ["your-bottleship"]
```

It reports, by the names you gave them (never addresses, accounts or anything members did):

| Metric | What |
|---|---|
| `bottleship_build_info{version}` | Always 1, with the version. |
| `bottleship_monitor_up{monitor}` | 1 up, 0 down; left out before a monitor's first state and while it is skipped. |
| `bottleship_monitor_response_seconds{monitor}` | How long the last answer took. |
| `bottleship_heartbeat_late{heartbeat}` | 1 late, 0 on time. |
| `bottleship_alerts_waiting` | Alerts recorded and not yet sent. |

A scrape token reads these numbers and nothing else: it isn't a program token and opens no
other address. Wrong tokens count against the same limit as the API's, and answers are never
cached on the way.

## The status page

At **/status**, off until you switch it on (Settings → Status checks → Status page): for everyone, or only
for people who are signed in. It shows an optional message, and the apps you ticked "Show on the
status page", by the names you give them: never their addresses or answer times. Each has an up or
down light (in words too), its last 30 days, and a 90-day strip.

Under the checks, the page lists the previous incidents of the last 7 days: each stretch a listed
check was down, newest first, with how long it lasted (or "still down"). Names only, never
addresses. A listed check in a maintenance time says **Maintenance** instead of Up or Down.
