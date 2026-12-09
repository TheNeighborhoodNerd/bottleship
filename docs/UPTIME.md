# Uptime and the status page

**Settings → Uptime** lists every address Bottleship checks: each app tile, each app connection,
and each subdomain once Bottleship is online. Every minute it asks each for its front page:

- **Up**: any answer below 500 within ten seconds. **Down**: no answer, a time-out, or an error
  5xx, twice in a row (so one lost packet isn't a false alarm).
- Going down and coming back are alerts you can choose on **Settings → Alerts**.
- For each address: since when it is up or down, the last 24 hours and 30 days as a percentage, the
  average answer time, and the last 90 days as a strip. Tile lights on dashboards come from the
  same checks. An address can be left out ("Don't check this address").
- Each check is kept a week; a daily summary 90 days.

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
  Glances `/api/4/status` and Netdata `/api/v1/info`. Proxmox, Matomo and OctoPrint use the
  front page. Type `/` to ask the front page instead.
- **HealthLog**: set the page to `/api/health` and the word to `ok`. HealthLog says `degraded`
  (with an error 503) when something is wrong, and that now shows as down.

Nothing is sent with a health page: never a connection's key. Changes are in the activity log.

## TCP and DNS checks

For things with no web page, add a check by hand under **TCP and DNS checks**:

- **TCP**: a machine and a port, such as `nas` and `22` for SSH, `1883` for MQTT or `5432` for a
  database. Up when the port accepts a connection. Nothing is sent, and the connection is closed
  straight away.
- **DNS**: a resolver (Pi-hole, AdGuard Home, your router; port 53 unless you give another) and a
  name it should know, such as `nas.home`. Up when it answers with at least one IPv4 address for
  that name. "No such name", a server failure or no answer counts as down.

Each check is listed with the rest (as `tcp://nas:22` or `dns://192.168.104.2:53/nas.home`), with the
same two-misses rule, history, status page and alerts. The same address rules as widgets apply:
never a link-local address (where cloud machines keep their secrets), and never Bottleship's own
port or Caddy's admin port on this machine. Removing a check removes its history too.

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

First turn on **Prometheus metrics** in **Settings → Optional features**; it is off until you do. While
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

At **/status**, off until you switch it on (Settings → Uptime → Status page): for everyone, or only
for people who are signed in. It shows an optional message, and the apps you ticked "Show on the
status page", by the names you give them: never their addresses or answer times. Each has an up or
down light (in words too), its last 30 days, and a 90-day strip.
