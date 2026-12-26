<p align="center">
  <img src="static/brand/logo.svg" alt="Bottleship logo" width="192">
</p>

# Bottleship: the website in a bottle

Bottleship is a self-hosted website host, dashboard, sign-in gate, uptime monitor and server
watch in one program. It does the
work of several separate apps, and adds features you won't find in any of them. It is built to
be easy to start with, and to keep up as your servers grow. It runs as one container, and
[Ghostship](docs/GHOSTSHIP.md), its optional companion, reports on each of your other machines.

**Website: [bottleship.tech](https://bottleship.tech)**

> **Bottleship is in alpha.** We are testing aggressively for security and bugs, and
> the interface is still being heavily reworked.

[Quick start](#quick-start) · [Features](#what-it-does) ·
[Documentation](#documentation) · [Changes](CHANGELOG.md)

| Dashboards | Hosts |
|---|---|
| <a href="docs/images/panel-dashboards.webp"><img src="docs/images/panel-dashboards.webp" alt="A dashboard with app tiles, air quality, missing media, a calendar, downloads and the newest films" width="420"></a> | <a href="docs/images/panel-hosts.webp"><img src="docs/images/panel-hosts.webp" alt="The Hosts page: six hosts with their processor, memory, disk, load and network use" width="420"></a> |
| **Containers** | **Network** |
| <a href="docs/images/panel-containers.webp"><img src="docs/images/panel-containers.webp" alt="The Containers page: the running containers on every host, with their image, ports and address" width="420"></a> | <a href="docs/images/panel-network.webp"><img src="docs/images/panel-network.webp" alt="The Network map: router, switches, access points and the devices behind each, with live traffic on the lines" width="420"></a> |
| **Status** | **Activity** |
| <a href="docs/images/panel-status.webp"><img src="docs/images/panel-status.webp" alt="The Status page: checks marked Up, each with its uptime and a green heartbeat line" width="420"></a> | <a href="docs/images/panel-activity.webp"><img src="docs/images/panel-activity.webp" alt="The Alerts timeline on the Activity page: alerts that came close together, grouped into one card" width="420"></a> |

<p align="center"><em>Screenshots show the look of 0.0.6. They come from test installs: people and home devices are made up, and addresses are replaced. Click one to see it full size.</em></p>

## Why Bottleship

Bottleship is for every homelab, from your first server to a rack of them: powerful when you
need it, simple when you don't.

- **Several apps in one.** A dashboard like Homarr, Homepage or Organizr, uptime checks and a
  status page like Uptime Kuma, invites like Wizarr, machine readings like Beszel, a sign-in
  gate for your other apps, and a host for your own website. One set of accounts, one set of
  settings, one backup. Turn on only the parts you want.
- **Parts that work together.** Because it is one program, the pieces share what they know.
  The sign-in gate uses the same people and groups as your dashboards. An invite can give
  [access that ends](docs/MEMBERS.md#access-that-ends) after a set number of days. Each kind
  of person gets their own [homepage](docs/HOMEPAGE.md).
- **More than a dashboard.** Host pages and whole HTML sites on subdomains of their own, with
  earlier versions kept, [publish from Git](docs/PUBLISHING.md), and keep small tables of your
  own as [collections](docs/COLLECTIONS.md).
- **Watches every machine.** [Ghostship](docs/GHOSTSHIP.md) brings each machine's readings,
  containers and changes to the host, maps the devices on your [network](docs/NETWORK.md), and
  can raise [intrusion alerts](docs/SURICATA.md) from Suricata.
- **Easy to start, built to grow.** Set up in the browser with plain-language guides. When you
  want more: [plugins](docs/PLUGINS.md), an [API](docs/API.md) with limited-power tokens,
  Prometheus metrics, [LDAP](docs/LDAP.md), [OpenID Connect](docs/OTHER-LOGINS.md) and
  [passkeys](docs/PASSKEYS.md).
- **Careful on first start.** It starts in home-network mode, which refuses visits that
  look like they come from outside. This is a safety net, not a firewall: **never forward
  port 8585** to the internet or run it like this on a public server
  ([why](docs/INSTALL.md#never-forward-the-port)).
- **One sign-in for your apps, with passkeys.** Bottleship's login gate is a single sign-in (passwords,
  two-factor and passkeys) in front of the apps you choose. Apps that need OpenID Connect can use a
  guide to [Pocket ID](docs/POCKET-ID.md) alongside it.
- **Private visitor counts, no tracking.** Bottleship counts visits for your own admins, without
  cookies and without keeping anyone's address. It never sends visitor data to anyone, has no
  adverts, and the project never receives any of it ([privacy](docs/PRIVACY.md)).

It is written in Rust and keeps its records in SQLite.

## Names

Bottleship's screens and guides use three names (2026-12-03):

| Name | Means | Example |
|---|---|---|
| **Site** | Everything at one domain: its pages and apps | `example.com` |
| **Page** | Anything a person opens and reads at the site's address | `example.com/help` |
| **Subdomain** | An app, or HTML you upload, on an address of its own | `sonarr.example.com` |

## What it does

### Your front page

- Dashboards with app tiles and live widgets, with built-in
  [integrations](docs/INTEGRATIONS.md) for more than 40 apps and services.
- A [homepage](docs/HOMEPAGE.md) for each kind of person, search with Ctrl or Cmd and K,
  and a [look](docs/THEMES.md) you can make your own, including high contrast.
- [Import](docs/IMPORT.md) your apps, users, status checks, stacks, alerts and device names from other apps.

### People and sign-in

- Accounts, ranks, groups, invite links and two-factor authentication (2FA).
- [Access that ends](docs/MEMBERS.md#access-that-ends): an invite can give an account a
  set number of days.
- Optional sign-in with [Jellyfin](docs/JELLYFIN.md), [Plex](docs/PLEX.md), an
  [OpenID Connect (OIDC) service](docs/OTHER-LOGINS.md) or
  [passkeys](docs/PASSKEYS.md). Passkeys need Bottleship online over HTTPS.
- A [sign-in gate](docs/CADDY.md#putting-apps-behind-bottleships-sign-in): your reverse
  proxy asks Bottleship who may open each app.

<p align="center">
  <img src="docs/images/people.webp" alt="The Users page: a table with a rank, groups, two-factor state and time limit for each account" width="700">
</p>

### Pages and subdomains

- Upload HTML as a zip to a subdomain of its own, with earlier versions kept.
- Pages from templates, and [collections](docs/COLLECTIONS.md): small tables you edit
  in the browser.

### Your network and machines

- Settings written for your own [Caddy](docs/CADDY.md). Going online needs Caddy and
  your own domain, with an optional [Cloudflare tunnel](docs/CLOUDFLARE-TUNNEL.md).
- [Uptime checks and a status page](docs/UPTIME.md), with
  [alerts](docs/ALERTS.md).
- A [network map](docs/NETWORK.md) of the devices at home.
- [Ghostship](docs/GHOSTSHIP.md), an optional companion container for each machine:
  readings, a container map and a watch for host changes. If you allow it, it also
  controls containers and reads their logs. Access to the container socket lets it do
  nearly anything on that machine.

<p align="center">
  <img src="docs/images/status.webp" alt="The Status page: ten apps, each marked Up with its uptime and a green heartbeat line" width="700">
</p>

<p align="center">
  <img src="docs/images/machines.webp" alt="The Hosts page: three connected hosts with their processor, memory, disk, temperature, load and network use" width="800">
</p>

### Looking after it

- Locked [backups](docs/BACKUPS.md) that restore onto a fresh install.
- [Plugins](docs/PLUGINS.md), from the library inside Bottleship or uploaded as files,
  and an [API](docs/API.md) with limited-power tokens.

Some features are off on a new install. Turn them on in **Settings → General → Optional features**:
intrusion alerts, Prometheus metrics, [publishing from Git](docs/PUBLISHING.md) and
contact forms.

## Quick start

> [!WARNING]
> **Never forward port 8585 on your router.** Until you finish "Go online" with Caddy, Bottleship must only be reachable from your home network. Forwarding the port puts the setup page, and your Admin account, on the internet.

You need Podman or Docker on an x86 computer.

**Podman, as a quadlet** (a small file that lets systemd run the container under your own account;
Podman 4.6 or newer). Save this as `~/.config/containers/systemd/bottleship.container`:

```ini
[Unit]
Description=Bottleship

[Container]
Image=ghcr.io/theneighborhoodnerd/bottleship:latest
ContainerName=bottleship
PublishPort=8585:8585
Volume=bottleship-data:/data
ReadOnly=true
DropCapability=ALL
NoNewPrivileges=true
UserNS=keep-id:uid=65532,gid=65532
Sysctl="net.ipv4.ping_group_range=65532 65532"

[Service]
Restart=always

[Install]
WantedBy=default.target
```

Then start it (the last line, needed once, keeps it running when you are signed out):

```sh
podman pull ghcr.io/theneighborhoodnerd/bottleship:latest
systemctl --user daemon-reload
systemctl --user start bottleship
sudo loginctl enable-linger $USER
```

**Docker:**

```sh
docker run -d --name bottleship --restart unless-stopped \
  -p 8585:8585 -v bottleship-data:/data \
  --read-only --cap-drop ALL --security-opt no-new-privileges:true \
  ghcr.io/theneighborhoodnerd/bottleship:latest
```

Then open `http://your-server:8585` and make the admin account **straight away**. Bottleship asks
for a **setup code**, which it prints in its log when it starts: `podman logs bottleship` or
`docker logs bottleship`. Nobody can make the admin account without it.

To update, and keep your data (it stays in the volume):

- Podman: `podman pull ghcr.io/theneighborhoodnerd/bottleship:latest`, then
  `systemctl --user restart bottleship`.
- Docker: `docker pull ghcr.io/theneighborhoodnerd/bottleship:latest`, `docker rm -f bottleship` and
  the command above again.

There is no ARM image yet, so on a Raspberry Pi read the draft [Pi guide](docs/PI.md) and
build from source:

```sh
git clone https://github.com/TheNeighborhoodNerd/bottleship.git
cd bottleship
docker compose up -d
```

## Documentation

| I want to… | Read |
|---|---|
| Test the alpha | [Testing Bottleship](docs/ALPHA.md) |
| Install a released image | [Installing Bottleship](docs/INSTALL.md) |
| Put apps behind one sign-in | [Connecting to Caddy](docs/CADDY.md) |
| Keep the Traefik you already have | [Using Traefik](docs/TRAEFIK.md) |
| Look after other machines | [Ghostship](docs/GHOSTSHIP.md) ([what it is](ghostship/README.md)) |
| Back up and restore | [Backups](docs/BACKUPS.md) |
| Add an app Bottleship doesn't know | [Writing an integration](docs/INTEGRATIONS.md) |
| Use LDAP for apps outside the browser | [lldap beside Bottleship](docs/LDAP.md) |

## Good to know

- Bottleship uses other login services but doesn't act as one for other apps yet.
- Caddy is the supported reverse proxy, and so is [the Traefik 3 you already have](docs/TRAEFIK.md). Settings text
  for nginx is [offered but not supported](docs/CADDY.md#using-nginx-nginx-proxy-manager-or-traefik-2-instead-not-supported).
- [Known limits](CHANGELOG.md#known-limits) of this version.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## Security

To report a security problem, follow [SECURITY.md](SECURITY.md) and do not open a public
issue.

## License

Bottleship is licensed under the GNU Affero General Public License, version 3 only
(AGPL-3.0-only). See [LICENSE](LICENSE). Its boards follow Homarr's closely; the notices for that
are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
