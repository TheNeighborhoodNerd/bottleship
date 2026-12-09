# Running Sonarr, Radarr and the other *arr apps

## What Bottleship does with them

Bottleship shows a tile for Sonarr, Radarr, Lidarr, Prowlarr, Whisparr, Bookshelf, Sportarr,
Kapowarr, Listenarr, the download clients (qBittorrent, NZBGet, Transmission) and Seerr. Each
one's key is in [the key table](INTEGRATIONS.md#the-key-each-app-needs-step-45). Put each app
behind Bottleship's gate, so nobody reaches it without signing in.

## The preferred setup: hotio's images

Run these apps from hotio's images (`ghcr.io/hotio/sonarr`, `ghcr.io/hotio/radarr`,
`ghcr.io/hotio/prowlarr`, `ghcr.io/hotio/qbittorrent`, `ghcr.io/hotio/sabnzbd` and the rest).
They have **WireGuard built in**, so you don't need a separate Gluetun or NordVPN container
that the apps borrow the network of. Why this is better: one container per app, with its own
health and restart, and no app that quietly loses its VPN when a separate VPN container
restarts.

## Turning it on

Checked against hotio's qBittorrent page on 2026-11-20. Add to the app's container:

```yaml
services:
  qbittorrent:
    image: ghcr.io/hotio/qbittorrent
    hostname: qbittorrent.internal
    cap_add:
      - NET_ADMIN
    environment:
      - VPN_ENABLED=true
      - VPN_CONF=wg0
      - VPN_PROVIDER=generic
      - VPN_LAN_NETWORK=192.168.1.0/24
      - VPN_HEALTHCHECK_ENABLED=true
    volumes:
      - /your/config:/config
```

- Put your provider's WireGuard file at `/config/wireguard/wg0.conf` (the name `VPN_CONF`
  gives). hotio's page lists only `NET_ADMIN` as extra permission; if your host also wants the
  WireGuard setting `net.ipv4.conf.all.src_valid_mark=1`, add it under `sysctls`.
- `VPN_PROVIDER`: `generic` (any provider's WireGuard file), `proton` or `pia`. The last two can
  also open a forwarded port with `VPN_AUTO_PORT_FORWARD=true` (PIA also needs `VPN_PIA_USER`
  and `VPN_PIA_PASS`).
- `VPN_LAN_NETWORK`: your home network, such as `192.168.1.0/24`. Never a Docker network.
- `VPN_HEALTHCHECK_ENABLED=true`: if the tunnel dies, the app stops instead of leaking.
- `VPN_EXPOSE_PORTS_ON_LAN`: only if you need more ports than the app's web page reachable.
- Leave `VPN_LAN_LEAK_ENABLED` at `false`: `true` lets all traffic for your home network leave
  the tunnel.

## Which apps need it

The download clients first (qBittorrent, SABnzbd), Prowlarr next (it talks to indexers). Sonarr,
Radarr and the others only if you also want their traffic hidden.

## NordVPN

NordVPN isn't one of hotio's named providers. Use `generic` with a WireGuard (NordLynx)
configuration file from NordVPN. NordVPN doesn't hand that file out from its normal apps; if you
can't get one from them, use Proton or PIA, which hotio supports by name.

## So Bottleship can still read them

With the VPN on, an app answers only its own Docker network and `VPN_LAN_NETWORK`. Bottleship on
the same Docker network just works. Bottleship on another machine needs that machine's network
in `VPN_LAN_NETWORK`. If a tile says it can't reach the app right after you turn the VPN on,
this is why.

## Checking for leaks

hotio suggests two checks: ipleak.net with a `.torrent` file (shows the address torrent
traffic comes from), and portchecker.io (shows whether a forwarded port is open).
