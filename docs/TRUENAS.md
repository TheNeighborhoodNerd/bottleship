# Ghostship on TrueNAS SCALE

Ghostship runs on TrueNAS SCALE as a custom app. It shows the machine's processor, memory, load,
temperatures, each dataset's space, ZFS pools and their health (state, degraded or faulted),
containers and drive health, and alerts like it does everywhere else (see [Ghostship](GHOSTSHIP.md)).

> **Not tested on TrueNAS yet.** This guide was written from TrueNAS's documented layout and
> checked against how Ghostship runs on ordinary Docker, but nobody has run it on a TrueNAS
> machine. If a step is wrong on yours, please say so in an issue.

## Which TrueNAS

- **TrueNAS SCALE 24.10 (Electric Eel) and later** run apps with Docker, so everything below works.
- **Before 24.10** apps ran in Kubernetes, which has no Docker socket. Ghostship still runs there
  and gives readings, pools and drive health, but it can't list containers.
- TrueNAS CORE (FreeBSD) is not supported: Ghostship is a Linux program.

## 1. In Bottleship

Settings → Host settings → add the machine and keep the pairing code. Use the address Bottleship has on
your network (like `http://192.168.1.10:8585`).

## 2. A place for its keys

In **Datasets**, make a dataset for it, for example `tank/ghostship`. In its permissions, make the
owner user id `65532` and group id `65532` (the account Ghostship runs as).

## 3. The app

**Apps → Discover Apps → Custom App → Install via YAML**, name it `ghostship`, and paste this
(change the address, the dataset path and the group id):

```yaml
services:
  ghostship:
    image: ghcr.io/theneighborhoodnerd/ghostship:latest
    container_name: ghostship
    restart: unless-stopped
    read_only: true
    user: "65532:65532"
    # The group that owns /var/run/docker.sock: `stat -c %g /var/run/docker.sock` in the shell.
    group_add:
      - "999"
    cap_drop:
      - ALL
    security_opt:
      - no-new-privileges:true
    environment:
      GHOSTSHIP_BOTTLESHIP: "http://192.168.1.10:8585"
      GHOSTSHIP_PAIR_CODE: "XXXX-XXXX-XXXX-XXXX"
      GHOSTSHIP_ALLOW: "stats,temperatures,disks,containers"
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock
      - /mnt/tank/ghostship:/data
      # One line for each pool or dataset whose space you want to see, read-only.
      - type: bind
        source: /mnt/tank
        target: /disks/tank
        read_only: true
        bind:
          recursive: disabled
    healthcheck:
      test: ["CMD", "/usr/local/bin/ghostship", "healthcheck"]
      interval: 60s
```

Put your own code in place of `XXXX-XXXX-XXXX-XXXX`. Ghostship pairs itself on its first start,
within the code's 10 minutes, and ignores the line after that. If it didn't pair (the app's
logs say why), pair it by hand with a new code, from **System → Shell** (or
**Apps → ghostship → Shell**):

```sh
docker exec ghostship ghostship pair XXXX-XXXX-XXXX-XXXX
```

To let Bottleship change what the machine allows later, run `docker exec -it ghostship ghostship qr`
there once and scan the QR code with your authenticator app.

## 4. What shows up

- **Storage pools:** each ZFS pool's state is read from the kernel, so a degraded or faulted pool
  raises a warning or a critical alert with nothing more to set up.
- **Drive health (optional):** TrueNAS already has `smartctl`. Use the small script in
  [Drive health](GHOSTSHIP.md#drive-health-smart) as a **Cron Job** (System → Advanced → Cron Jobs)
  every hour, writing to a folder in a dataset, mount that folder read-only at `/smart`, and set
  `GHOSTSHIP_DRIVES_FILE: "/smart/drives.json"` and add `drives` to `GHOSTSHIP_ALLOW`. The script
  needs `jq`.
- TrueNAS's own web interface isn't touched. Ghostship only reads.

## If something doesn't show

- **No containers:** the `group_add` number isn't the socket's group, or the socket line is
  missing, or the TrueNAS version is older than 24.10.
- **"Permission denied" in the log:** the dataset's owner isn't `65532`.
