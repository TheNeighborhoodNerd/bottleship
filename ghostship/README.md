# Ghostship: Bottleship's companion on each machine

Ghostship is a small, optional program that runs in its own container on each machine you want
Bottleship to look after. Bottleship lives on one machine and serves your website, sign-in and
dashboards. Ghostship is how Bottleship sees and cares for **every** machine in your homelab:
their health, their containers and services, the devices on your network, and signs of trouble.

The name: Bottleship is the ship in a bottle. Ghostship is the crew you can't see, one on every
machine, keeping watch and reporting back.

**Bottleship works without it.** Without Ghostship you still have the website, accounts, the
sign-in gate, dashboards and status checks. What you don't get is anything that has to be read
on the machine itself: readings, containers, logs, drive health, the network sweep and the
watchdog. Running Ghostship on the machine that runs Bottleship is recommended, at least.

How to install, pair and use it, step by step: [docs/GHOSTSHIP.md](../docs/GHOSTSHIP.md).

## Why it exists

A homelab is usually more than one machine, and the useful questions are about those machines:
is a disk filling up, is something running hot, did a container stop, is an update waiting,
did someone try to log in over SSH, what is that new device on the network. Answering them used
to mean running several tools next to each other, each with its own setup and screens: Beszel or
Glances for readings, Scrutiny for drive health, Dozzle for logs, Watchtower or What's Up Docker
for updates, Portainer to restart things, network scanners, and something to tell you when the
whole lot is down.

Ghostship does those jobs from one small agent per machine, and shows the results inside
Bottleship, behind the same sign-in, on the same pages and dashboards. It has **no screens of its
own**: everything you see is in Bottleship.

## How it stays safe

Ghostship can reach deep into a machine, so its safety rules come first:

- **It opens no port.** Ghostship connects out to Bottleship; nothing can connect in to it.
- **Pairing uses a one-time code** made in Bottleship and typed on the machine. It works once,
  for 10 minutes, with a few wrong tries allowed. Its secret part is never sent over the network.
- **Everything between them is encrypted and checked** with the Noise protocol, the same one
  WireGuard uses. Both sides prove who they are on every connection, and anything replayed,
  reordered or changed is refused.
- **Every power is off until the machine allows it.** What a machine allows is set on that
  machine (`GHOSTSHIP_ALLOW`). Bottleship can change the list only after you type the
  6-digit code from the authenticator app you scanned when pairing; Ghostship checks that code
  itself. The riskiest powers (the network sweep, host watch, intrusion alerts, service checks,
  controlling system services) can only be turned on at the machine, never from Bottleship.
- **A reinstalled Bottleship, or a copy of it, can't reach your machines.** A new Bottleship has a
  new key, so every machine shows as not connected until you pair it again at the machine itself.
- **A Bottleship that someone has taken over can do what each machine allows, and no more.** It
  can't add to a machine's list without your code (a passkey is weaker here: see
  [Ghostship's guide](../docs/GHOSTSHIP.md)). So allow each machine only what you would trust
  Bottleship's admins with on it.
- **Plugins, code plugins and program tokens can never reach Ghostship.** Only Bottleship's own
  admin pages talk to it.
- **The container itself is locked down:** read-only, no extra privileges. For disk space
  it gets the system disk read-only with Docker, and three small files on it with Podman.
- **Be aware:** giving Ghostship the container socket (for the container list and container care),
  or with Podman systemd's bus, means it can, in effect, do anything on that machine. That's why the
  rules above matter. If you only want readings, leave
  [these lines](../docs/GHOSTSHIP.md#only-readings) out.

## What it does today

Each of these is a power the machine has to allow first.

**Machine health**
- Processor, memory, load, uptime, every disk's space, and temperatures.
- Graphics cards: temperature, memory and use.
- Drive health (SMART): early signs a disk is failing, so Scrutiny isn't needed.
- History: every reading kept 7 days, daily summaries 90 days, drawn as graphs.
- Warnings when a disk fills or something runs hot, with limits you can change.
- A **server health** tile for any dashboard.

**Apps and containers**
- Every container on the machine, with Docker or Podman: pods, quadlets (Podman run by systemd)
  and compose projects, drawn as a container map.
- Start, stop, restart and update a container from Bottleship.
- Update checks: which apps have a newer image.
- Reading a container's logs, live, coloured by level (admins only; nothing is stored).
- System services: apps that run straight on the machine (Caddy, Jellyfin or Plex on bare metal),
  their state, and start, stop and restart if allowed.

**Keeping watch**
- **The watchdog:** warns when an app can be reached around Bottleship's sign-in gate.
- **Host watch:** new listening ports, risky container settings, changed compose and quadlet
  files, and failed SSH logins.
- **Intrusion alerts** from Suricata, if you run it, read-only.
- **While Bottleship is away** (restarting, updating, or down), warnings are kept and sent as one
  summary when it's back.
- **When Bottleship itself is down:** one chosen machine watches Bottleship and sends "Bottleship
  isn't answering" (and "answering again") straight to ntfy, Gotify or Discord, since Bottleship
  can't send that alert itself.

**Your network**
- Finds the devices on your network (the machine's neighbour table, a sweep of up to four
  subnets, IPv4 and IPv6) and names them by multicast DNS. This feeds Bottleship's network map.
- Names its own containers on the map.
- A short, fixed service check: which common ports answer on devices already found.
- **Wake-on-LAN:** wake a sleeping device from Bottleship.

## What's planned

- **Unraid and TrueNAS SCALE:** Ghostship installed and working there, with a guide for each
  (roadmap f116).
- **Take over when a whole machine is down:** another machine shows the "down" page when a whole
  machine stops. Private ways first (a shared home address with keepalived, or your own outside
  server over WireGuard); Cloudflare Tunnel as the easy, less private option. That page never
  comes from the program that holds the container socket (f122).
- **Raspberry Pi:** Ghostship already runs on 64-bit ARM; official support on real boards comes
  with Bottleship's own Pi support (step 51).
- **Uptime help:** Bottleship's status checks (made like Uptime Kuma's) run from Bottleship
  today; checks from a second machine, to tell "the app is down" from "Bottleship can't reach
  it", fit Ghostship's job and are an idea for later.

The full list, with what each part means and where it stands, is in the roadmap:
[docs/ROADMAP.md](../docs/ROADMAP.md), section "Ghostship, the Bottleship agent".

## How it's built

- **Rust**, like Bottleship, in this folder: `ghostship/src` (the agent) and `ghostship/proto`
  (the messages and the secure channel, shared with Bottleship so both sides agree).
- **One binary in one small container**, built for x86 and 64-bit ARM from
  [ghostship/Dockerfile](Dockerfile).
- **Its own data** (its keys, what the machine allows, the watcher's copy of alert addresses) is
  in its `/data` volume, readable by Ghostship only.
- **The channel:** Noise `NNpsk0` while pairing (the pre-shared key comes from the code's secret
  part), then Noise `KK` on every connection after, carried over WebSocket.
- **Adding a machine** is: name it in Bottleship, then start the file Bottleship shows. The
  pairing code is in it (`GHOSTSHIP_PAIR_CODE`), and Ghostship pairs itself on its first start.
- Commands on the machine: `ghostship qr` (show the authenticator QR code, so Bottleship may
  ask for its codes), `ghostship pair <code>` (by hand), `ghostship unlock` (open changes for 15
  minutes without the phone), `ghostship allow reset`, and others in the guide.

## Licence

AGPL-3.0-only, like the rest of Bottleship. See [LICENSE](../LICENSE).
