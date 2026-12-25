# Intrusion alerts with Suricata

Ghostship's network map (see [NETWORK.md](NETWORK.md)) knows which devices are at home and how much each uses, but it
doesn't look inside what they send, so it can't tell you when something is attacking you. **Suricata** can.
It watches a network port, matches what passes against a list of known attacks (the "rules"), and
writes one line for each alert. Ghostship reads those lines and Bottleship shows them on
**Settings → Security** (admins only) and sends the serious ones as alerts.

This is optional. Without it, Bottleship works as before. **First turn it on in Settings → General** (intrusion alerts are off until you do). While it is off, Bottleship keeps no new alerts and doesn't ask Ghostship for them; alerts already kept stay, and are still folded into counts as they age. A computer already connected starts sending alerts after it next reconnects.


## Why it runs in its own container

Suricata is from the non-profit OISF (GPL-2.0). It runs in a container of its own, **not inside
Ghostship**, on purpose:

- **Reading traffic from strangers is the riskiest code there is.** Ghostship holds the container
  socket, which is as good as root on the machine. Suricata holds nothing like that: a bug in it
  gets an attacker a container with no socket, no keys and no way to Bottleship.
- **Watching traffic needs rights Ghostship deliberately doesn't have** (capturing packets).
- **It's heavy:** it looks at every packet, all the time.

So the two only meet through one folder: Suricata writes its alerts there, and Ghostship reads
them through a **read-only** mount. Ghostship treats every line as hostile.

| | Suricata | Ghostship |
|---|---|---|
| Has | The host's network, `NET_ADMIN`, `NET_RAW`, `SYS_NICE` | What it has today, nothing new |
| Never has | The container socket, any keys, a way to reach Bottleship | Packet capture, root, an open port |
| Talks to | Only the rule download site, for updates | Bottleship, as today |

## Where it can see traffic

Suricata only sees traffic that passes the network port it watches:

| Where it runs | What it sees |
|---|---|
| On the server | That server's own traffic, including everything arriving from the internet at Caddy: the part that faces attackers |
| On a managed switch's mirror (SPAN) port | The whole home network |
| On the router | Usually impossible with an internet provider's router |

For most homes, **on the server** is the place to start. For the whole network, plug a second
network port of the machine into the switch's mirror port and watch that port instead.

## Honest limits

- **Encrypted traffic stays closed.** Suricata sees name lookups (DNS), the start of encrypted
  connections, port scans, known-bad addresses and odd protocols, but not what is inside HTTPS.
- **It only warns; it never blocks.** Nothing is stopped. Blocking may come later, through Caddy
  or a firewall.
- **It needs some power.** See [How big a machine](#how-big-a-machine).
- **False alarms happen.** The free rules are noisy, so by default Bottleship only sends alerts
  for the highest severity and lists the rest on the Security page.

**Not supported:** running Suricata inline, to block traffic (IPS mode); running it on the router;
rootless Podman (a rootless container can't capture the host's network).

## 1. Make its folders and its user

Suricata gets a user of its own on the host. Its alert file belongs to that user, and that user's
group may read it: Ghostship joins the group, so it can read the alerts but never change them.
As root:

```sh
useradd --system --user-group --no-create-home --shell /usr/sbin/nologin suricata
mkdir -p /srv/suricata/lib /srv/suricata/log
chown suricata:suricata /srv/suricata/lib /srv/suricata/log
chmod 750 /srv/suricata/log
id suricata        # note the two numbers, uid and gid: you need them below
```

- `/srv/suricata/lib` holds the rules (`/var/lib/suricata` in the container).
- `/srv/suricata/log` holds the alerts (`/var/log/suricata` in the container). Only Suricata
  writes here; its group (Ghostship) reads; nobody else gets in.

## 2. Turn its logging down (privacy first)

Out of the box, Suricata writes a line for **every name lookup, every web address, every
encrypted site's name and every connection** on the network. That is a diary of everything
everyone at home does online, sitting on disk where it can leak. Bottleship needs none of it, so
this file turns it off and keeps only:

- `alert`: a rule matched;
- `anomaly`: broken or odd packets;
- `stats`: Suricata's health (packets seen and dropped), every 30 seconds.

Ghostship reads only those three kinds anyway, and drops any other line unread, even if you turn
the others back on.

Save this as `/srv/suricata/bottleship.yaml`:

```yaml
%YAML 1.1
---
# Bottleship's changes to Suricata's own settings. They replace Suricata's
# "outputs", "stats" and "rule-files" sections completely.

# Health numbers every 30 seconds (Bottleship says "Suricata stopped"
# when none arrive for 5 minutes).
stats:
  enabled: yes
  interval: 30

outputs:
  - eve-log:
      enabled: yes
      filetype: regular
      filename: eve.json
      # Suricata writes it; its group (Ghostship) only reads it.
      filemode: 640
      community-id: false
      types:
        - alert:
            # No web addresses, names or packet contents in alerts.
            metadata: no
            tagged-packets: no
        - anomaly:
            enabled: yes
        - stats:
            totals: yes
            threads: no
            deltas: no

rule-files:
  - suricata.rules                   # Emerging Threats Open, from suricata-update
  - /var/lib/suricata/local.rules    # your own rules (the test rule below)
```

Suricata reads this file after its own settings (`--include`), and a section named here
replaces the one in Suricata's settings as a whole. That is why every other output (the old text
files `fast.log` and `stats.log`, DNS, web and connection records) is gone: only `eve-log` is
listed. Suricata's own start-up messages say `Configuration node 'outputs' redefined`; that is
expected.

Make the (for now empty) file for your own rules:

```sh
touch /srv/suricata/lib/local.rules
chown suricata:suricata /srv/suricata/lib/local.rules
```

## 3. Choose the network port to watch

```sh
ip route get 1.1.1.1
```

The name after `dev` is the port your internet traffic uses, like `enp1s0`, `eno1` or (on a
Raspberry Pi) `eth0`. For a mirror port, use the name of the port plugged into it (`ip -br link`
lists them all).

## 4. Start Suricata

The image is `jasonish/suricata`, kept by Jason Ish, one of Suricata's developers. As with every
image in these guides, it is pinned to an exact version (here **8.0.8**), so it only changes when
you change it.

### With Podman (quadlet)

Save this as `/etc/containers/systemd/suricata.container`. Put in your own uid and gid from step 1
and your port from step 3:

```ini
[Unit]
Description=Suricata, watching the network for Bottleship
Wants=network-online.target
After=network-online.target

[Container]
Image=docker.io/jasonish/suricata:8.0.8
ContainerName=suricata
Network=host
AddCapability=NET_ADMIN NET_RAW SYS_NICE
# Suricata runs as the host's suricata user (uid and gid from "id suricata").
Environment=PUID=998 PGID=998
Volume=/srv/suricata/lib:/var/lib/suricata
Volume=/srv/suricata/log:/var/log/suricata
Volume=/srv/suricata/bottleship.yaml:/etc/suricata-bottleship.yaml:ro
Exec=--include /etc/suricata-bottleship.yaml -i enp1s0

[Service]
Restart=always

[Install]
WantedBy=multi-user.target
```

```sh
systemctl daemon-reload
systemctl start suricata
```

On a machine with SELinux (Fedora and similar), add `z` to each `Volume=` line
(`…:/var/lib/suricata:z`, `…:/etc/suricata-bottleship.yaml:ro,z`), so the containers may use
them.

### With Docker

```sh
docker run -d --name suricata --restart unless-stopped \
  --network host \
  --cap-add NET_ADMIN --cap-add NET_RAW --cap-add SYS_NICE \
  -e PUID="$(id -u suricata)" -e PGID="$(id -g suricata)" \
  -v /srv/suricata/lib:/var/lib/suricata \
  -v /srv/suricata/log:/var/log/suricata \
  -v /srv/suricata/bottleship.yaml:/etc/suricata-bottleship.yaml:ro \
  docker.io/jasonish/suricata:8.0.8 \
  --include /etc/suricata-bottleship.yaml -i enp1s0
```

### What it gets, and what it doesn't

That is all it gets: the host's network and three capabilities (to capture packets, and to drop
root and run as the `suricata` user). **Never** give it the container socket, `--privileged`, or
Ghostship's or Bottleship's folders. With all three capabilities it runs as `suricata`, not root;
without them it falls back to root, so leave none out.

## 5. Download the rules, and keep them fresh

The rules are **Emerging Threats Open**, free, and what `suricata-update` downloads when nothing
else is set up. Get them the first time (Docker: `docker` instead of `podman`):

```sh
podman exec --user suricata suricata suricata-update --reload-command "suricatasc -c reload-rules"
```

`suricata-update` downloads the rules, tests them, writes them to
`/var/lib/suricata/rules/suricata.rules`, and then (only if they changed) runs
`suricatasc -c reload-rules`, which tells the running Suricata to load them without a restart.
(Sending Suricata the signal `USR2` does the same.)

Then let the host do it every day, together with the log rotation in step 6. Save these two files
in `/etc/systemd/system/`:

`suricata-daily.service`:

```ini
[Unit]
Description=Rotate Suricata's logs and update its rules
After=suricata.service
Requires=suricata.service

[Service]
Type=oneshot
ExecStart=/usr/bin/podman exec suricata logrotate /etc/logrotate.d/suricata
ExecStart=/usr/bin/podman exec --user suricata suricata suricata-update --reload-command "suricatasc -c reload-rules"
```

`suricata-daily.timer`:

```ini
[Unit]
Description=Every day: Suricata's logs and rules

[Timer]
OnCalendar=*-*-* 04:00:00
RandomizedDelaySec=30m
Persistent=true

[Install]
WantedBy=timers.target
```

```sh
systemctl daemon-reload
systemctl enable --now suricata-daily.timer
systemctl list-timers suricata-daily.timer      # when it runs next
```

With Docker, write `/usr/bin/docker` instead of `/usr/bin/podman`, and leave out the two
`suricata.service` lines in `[Unit]`.

Only the host updates and reloads the rules. Ghostship never does: at most it asks Suricata's
command socket read-only questions (version, uptime, the port's counters), never to reload,
change rules or stop.

If a day's update fails (the rule site is down, say), the timer shows as failed in
`systemctl --failed` and Suricata keeps the rules it had. The Security page warns when the rules
are more than 7 days old.

## 6. Log rotation

The alert file is started afresh every day and 3 old days are kept. The image already has the
right settings in `/etc/logrotate.d/suricata`, and the timer above runs them:

```
/var/log/suricata/*.log /var/log/suricata/*.json {
    daily
    missingok
    rotate 3
    nocompress
    sharedscripts
    postrotate
        suricatasc -c reopen-log-files
    endscript
}
```

`suricatasc -c reopen-log-files` tells Suricata to close its files and open them again, so it
writes to the new `eve.json` (made again with the `640` from step 2). Sending Suricata the signal
`HUP` does the same. Ghostship follows the rotation by itself, and when it starts it begins at the
end of the file, so old alerts aren't sent again.

## 7. Let Ghostship read the alerts

On the same machine, give Ghostship three more things (see [GHOSTSHIP.md](GHOSTSHIP.md) for the
rest of its start command):

- the allow word **`suricata`**, in `GHOSTSHIP_ALLOW` or turned on with the machine's own code;
- the log folder, mounted **read-only** (`:ro`), and the `suricata` group, so it can read it;
- `GHOSTSHIP_SURICATA_EVE`, the alert file's path inside that mount.

With Docker, add these lines to Ghostship's `docker run`:

```sh
  --group-add "$(id -g suricata)" \
  -v /srv/suricata/log:/suricata:ro \
  -e GHOSTSHIP_ALLOW=stats,temperatures,disks,containers,suricata \
  -e GHOSTSHIP_SURICATA_EVE=/suricata/eve.json \
```

With Podman, the same: `--group-add "$(id -g suricata)"`, the `-v …:ro` line and the two `-e`
lines (in a quadlet: `PodmanArgs=--group-add=`, `Volume=`, `Environment=`).

- **Only the machine can turn this on.** Bottleship can't tick `suricata` or change the path: they
  are only these settings on the machine, like `sweep`.
- **It must be a read-only mount, with `eve.json` directly in its top folder** (as above: the
  folder `/srv/suricata/log` mounted at `/suricata` with `:ro`, and `/suricata/eve.json`). Ghostship
  asks the system whether the mount is read-only and refuses anything else, including a folder
  that isn't there or a file in a folder further inside the mount. It then doesn't read the alerts
  and says why (`docker logs ghostship`).
- **An older Bottleship gets no alerts.** Ghostship sends them only to a Bottleship that says it
  knows them, so turning `suricata` on never breaks the connection; the alerts wait (up to the
  usual limits) until Bottleship is updated.
- Ghostship doesn't need the host's network or any new capability for this.

## 8. Test it

Add a rule that matches a made-up browser name, in `/srv/suricata/lib/local.rules`:

```
alert http any any -> any any (msg:"Bottleship test"; http.user_agent; content:"BottleshipTest"; priority:1; sid:9000001; rev:1;)
```

`priority:1` makes it a high-severity alert, so it is sent as an alert with the default
setting; without it, it would only be listed on the page. Load it:

```sh
podman exec suricata suricatasc -c reload-rules
```

Then, **from another device at home** (the server's traffic to itself doesn't pass the network
port), send a plain `http://` request to the server with that name:

```sh
curl -A BottleshipTest http://192.168.1.10/
```

(Use your server's address. Caddy's answer doesn't matter: Suricata sees the request.) Within a
minute:

- `tail -n 1 /srv/suricata/log/eve.json` shows an `"event_type":"alert"` line with
  `"signature":"Bottleship test"`.
- **Settings → Security** lists the alert "Bottleship test", with the name the network map has
  for the device you sent it from, and Suricata as running, with its packets and rules.
- Your alert services (Settings → Alerts) get one alert, "Suricata flagged something"
  (ticked for places added since step 50; tick it by hand on older ones). Run the `curl` again:
  within the hour, the page counts it, and no second alert is sent.

When you're done, delete the line from `local.rules` and reload again. (Emerging Threats has a
test of its own: `curl http://testmynids.org/uid/index.html`, run on the server itself, since its
traffic to the internet passes the watched port, raises "GPL ATTACK_RESPONSE id check returned
root".)

If nothing shows up: `podman logs suricata` says which port it watches and how many rules it
loaded; `podman exec suricata suricatasc -c ruleset-stats` counts the rules; and
`docker logs ghostship` says whether Ghostship found and could read the file.

## Watching an open door

When Ghostship's watchdog warns that an app **can be opened around the gate** (a container
publishes its port to the whole network, so people can skip Bottleship's sign-in), the warning on
the machine's page also says whether Suricata saw anyone use that door: how many alerts were aimed
at that port in the last 30 days, from which devices (with their names from the network map), and
a link to the Security page showing only alerts to that port.

Suricata only keeps what its rules flag, and Bottleship keeps no record of ordinary connections
(that is the privacy rule above). So with only the downloaded rules, the answer is "flagged
nothing" unless someone attacked the app. To be told of **every new device that connects** to
that port, add one rule for it to `/srv/suricata/lib/local.rules`, with your server's address in
place of `192.168.1.10` and the app's published port in place of `8989`:

```
alert tcp any any -> 192.168.1.10 8989 (msg:"Open door: a connection to port 8989"; flow:to_server; flags:S,12; threshold: type limit, track by_src, count 1, seconds 3600; priority:3; sid:1000101; rev:1;)
```

- `192.168.1.10 8989` and `flow:to_server` match only connections coming **in** to that port on
  this server: not the server's own connections out, nor (if Suricata watches a mirror port) other
  devices' port 8989. If the server has an IPv6 address too, add a second rule with it (and a new
  `sid`).
- `flags:S,12` matches only the first packet of a connection, so one visit is one alert.
- `threshold … track by_src, count 1, seconds 3600` keeps it to one alert an hour per device.
- `priority:3` makes it low severity: it is listed on the Security page and under the warning, but
  not sent as an alert, unless the Security page's **Alert floor** is set to "High, medium
  and low" or lower.
- Give each port its own `sid` (any number from 1000000 to 1999999 that you haven't used) and
  its own line.

Load it with `podman exec suricata suricatasc -c reload-rules` (or `docker exec`). Remove the line
once you've closed the door: the best fix is still to stop publishing the port, so the app is only
reached through Caddy and the gate.

The summary counts every alert aimed at that port that this machine's Suricata saw, from any
rule, so with Emerging Threats rules it can also include alerts about the server's own outgoing
connections to the same port number (common for 80 and 443). Bottleship doesn't know each
machine's own addresses yet to tell them apart; the Security page link shows each alert's source
and destination.

What it can't see: connections from the server to itself, and between containers on the same
machine, never cross the network port Suricata watches (see "Where it can see traffic"). Alerts
older than 30 days are kept only as counts, without a port, so they drop out of the answer.

## How big a machine

- **A mini PC** (any recent Intel or AMD) is fine for a normal home internet connection.
- **A Raspberry Pi 4** struggles near gigabit speeds.
- With Emerging Threats Open (about 53,000 rules), Suricata used about half a gigabyte of memory
  in our test. Leave **1 GB free** for it: while rules reload, the old and new rules are both
  loaded for a moment.

When Suricata can't keep up, it drops packets and misses what was in them. The Security page shows
how many it dropped, and warns above 1 %, so you'll see it when it happens.

## Updating Suricata

Suricata only changes when you change the version. To see what's new:

- the image's versions: <https://hub.docker.com/r/jasonish/suricata/tags> (the plain number
  tags, like `8.0.8`; leave out `-profiling`, `-amd64` and `-arm64`, and `main`, which is
  unreleased code);
- Suricata's releases and security notes: <https://suricata.io/download/>;
- the version running now: `podman exec suricata suricata -V`.

To update, change the version in `Image=` (or in the `docker run`), then
`systemctl daemon-reload && systemctl restart suricata` (Docker: remove the container and run it
again). The rules and logs are kept in `/srv/suricata`.
