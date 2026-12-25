# Ghostship on Unraid

Ghostship runs on Unraid as an ordinary Docker container. It shows the machine's processor, memory,
load, temperatures, disks (each array disk and the cache pool), ZFS pools, containers and drive
health, and it alerts like it does everywhere else (see [Ghostship](GHOSTSHIP.md)).

> **Not tested on Unraid yet.** This guide was written from Unraid's documented layout and checked
> against how Ghostship runs on ordinary Docker, but nobody has run it on an Unraid server. If a
> step is wrong on yours, please say so in an issue.

## What is different on Unraid

- **The root folder is not a disk.** Unraid runs from memory, so the usual `src=/` disk line shows
  nothing useful. Give Ghostship each array disk and pool instead: `/mnt/disk1`, `/mnt/disk2`,
  `/mnt/cache` and so on. Leave out `/mnt/user`: it is the same files shown a second time.
- **The Docker socket belongs to root** (group `root`, group id 0). Ghostship runs as an ordinary
  user, so it joins that group with `--group-add 0` (check with `stat -c %g /var/run/docker.sock`).
- **Its keys live in the `appdata` share**, which Unraid keeps for containers.
- **Unraid's own array isn't read.** Its `/proc/mdstat` is Unraid's own format, not Linux RAID's,
  so Ghostship doesn't show the array's state (it does show each disk's space and, with the timer
  below, its health). ZFS pools (Unraid 6.12 and later) and btrfs pools are shown.

## 1. In Bottleship

Settings → Host settings → add the machine, and keep the pairing code. Use the address Bottleship has
on your network (like `http://192.168.1.10:8585`).

## 2. On Unraid, in a terminal

```sh
mkdir -p /mnt/user/appdata/ghostship
chown 65532:65532 /mnt/user/appdata/ghostship

docker run -d --name ghostship --restart unless-stopped \
  --read-only --cap-drop ALL --security-opt no-new-privileges:true \
  --user 65532:65532 --group-add 0 \
  -v /var/run/docker.sock:/var/run/docker.sock \
  --mount type=bind,src=/mnt/disk1,dst=/disks/disk1,readonly,bind-recursive=disabled \
  --mount type=bind,src=/mnt/cache,dst=/disks/cache,readonly,bind-recursive=disabled \
  -v /mnt/user/appdata/ghostship:/data \
  -e GHOSTSHIP_BOTTLESHIP=http://192.168.1.10:8585 \
  -e GHOSTSHIP_PAIR_CODE=XXXX-XXXX-XXXX-XXXX \
  -e GHOSTSHIP_ALLOW=stats,temperatures,disks,containers \
  --health-cmd '["/usr/local/bin/ghostship","healthcheck"]' --health-interval 60s \
  ghcr.io/theneighborhoodnerd/ghostship:latest
```

Put your own code in place of `XXXX-XXXX-XXXX-XXXX`. Ghostship pairs itself on its first start,
within the code's 10 minutes, and ignores the line after that, so it can stay in a saved command.
If it didn't pair (`docker logs ghostship` says why), run
`docker exec ghostship ghostship pair <code>` with a new code.

Add one `--mount` line for each array disk (`/mnt/disk2`, `/mnt/disk3`…) and each pool. A drive
that spins down is not woken: only its space is read, which Unraid keeps in memory.

To keep it after a reboot without typing the command again, add it as a container in Unraid's
**Docker** tab (**Add Container**, then switch to the advanced view) with the same settings, or
paste the command into the **User Scripts** plugin set to run **At Startup of Array**.

## 3. Drive health (optional)

Unraid already has `smartctl`. Use the same small script as in
[Drive health](GHOSTSHIP.md#drive-health-smart), but run it from the **User Scripts** plugin on an
hourly schedule instead of a systemd timer, with the file in `/mnt/user/appdata/ghostship-smart`.
The script needs `jq`; if your Unraid doesn't have it, add it from the Nerd Tools plugin. Then add
to the command above:

```sh
  -v /mnt/user/appdata/ghostship-smart:/smart:ro \
  -e GHOSTSHIP_DRIVES_FILE=/smart/drives.json \
```

and add `drives` to `GHOSTSHIP_ALLOW`. The script already leaves sleeping drives asleep and uses
the last answer for them.

## If something doesn't show

- **No containers:** the socket line or `--group-add 0` is missing, or `containers` isn't in
  `GHOSTSHIP_ALLOW`.
- **No disks:** each disk needs its own `--mount` under `/disks`.
- **"Permission denied" in the log:** `chown 65532:65532` on the appdata folder.
