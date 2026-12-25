# Backing up Bottleship

A backup holds everything Bottleship needs to start again on another machine:

- every account, group, subdomain, dashboard, page and setting (the database),
  including the history of widgets' numbers (up to about 2 million small readings, some tens
  of MB at most);
- the **key file**, which unlocks two-factor and app widget keys (without it,
  everyone's two-factor would have to be set up again);
- the **subdomain files** (your uploaded sites), unless you leave them out.

Every backup is **locked with a passphrase** you choose. Nobody can open a
backup without it, and neither can Bottleship.

> **Write the passphrase down** and keep it away from the server. If it is
> lost, the backups can't be opened.

## Setting it up

1. Sign in as an admin **with two-factor**. Backups hold every password hash
   and the key file, so only an admin signed in with two-factor can change
   anything here or download a backup.
2. Go to **Settings → Backups**.
3. Set the **backup passphrase**: at least 12 characters. A few words that
   don't go together are easy to remember and hard to guess.

## Downloading a backup

On the Backups page, choose whether to include the subdomain files, then press
**Make and download a backup**. Your browser saves a file named like
`bottleship-backup-2026-11-14-030000.bottleship-backup`.

Leaving subdomain files out makes the backup much smaller, but those subdomains
need uploading again after a restore.

## Scheduled backups

On the same page, turn on **Every day** and pick a time (in the time zone set
on the Settings page). Bottleship then keeps:

- the **last 3** daily backups, and
- **one copy for 14 days**: every two weeks one daily backup is set aside, and
  kept until the next one replaces it.

So there are at most 4 backups at a time. The first one is made as soon as the
schedule is turned on (within a minute). The page shows how the last one went and lists the
backups kept.

Scheduled backups go to `backups/` in the data folder. **A backup on the same
disk doesn't survive that disk dying.** While they are, the Backups page shows the finished lines for
your install under **Put the backups on another disk**. By hand, mount a folder on another disk and
point Bottleship at it. With **Docker** (Bottleship is user 65532 in there, so the folder must be too:
`sudo chown 65532:65532 /mnt/usb/bottleship-backups`):

```yaml
services:
  bottleship:
    volumes:
      - bottleship-data:/data
      - /mnt/usb/bottleship-backups:/backups
    environment:
      BOTTLESHIP_BACKUP_DIR: /backups
```

With **Podman**, add two lines under `[Container]` in `bottleship.container`, then
`systemctl --user daemon-reload && systemctl --user restart bottleship`:

```ini
Volume=/mnt/usb/bottleship-backups:/backups
Environment=BOTTLESHIP_BACKUP_DIR=/backups
```

The folder must be yours (`mkdir -p /mnt/usb/bottleship-backups` as yourself). The install
guide's `UserNS=keep-id:uid=65532,gid=65532` line is what lets Bottleship write there and
makes the backups yours; without it a scheduled backup fails with "Permission denied". (If
your `bottleship.container` was made before that line was in the guide, add it, and add `:U`
to the end of the `Volume=bottleship-data:/data` line, once, so the data is handed over too.)

## Restoring

Bottleship is never restored while it runs. There are two ways.

### On a fresh Bottleship, in the browser

Start Bottleship with an **empty** data folder. The first-run screen has **Or restore
from a backup**: type the passphrase, choose the backup file, press **Restore
this backup**. Bottleship checks the whole file as it arrives, then starts again with
it, which takes a few seconds. Sign in as before.

### From the server, with Bottleship stopped

Easier for a big backup, or for a Bottleship that already has data.

With **Podman**:

```sh
systemctl --user stop bottleship
podman run --rm -it --userns=keep-id:uid=65532,gid=65532 -v bottleship-data:/data \
  -v /mnt/usb/bottleship-backups:/backups:ro \
  ghcr.io/theneighborhoodnerd/bottleship:latest \
  restore /backups/bottleship-backup-2026-11-14-030000.bottleship-backup
systemctl --user start bottleship
```

Use the same version as in your `bottleship.container`. (Tried on dev-box with rootless Podman
5.4, 2026-11-22: restored into a fresh volume, then signed in as before.)

With **Docker**, run these in the folder that holds `compose.yaml`:

```sh
docker compose stop bottleship
docker compose run --rm -v /mnt/usb/bottleship-backups:/backups \
  bottleship restore /backups/bottleship-backup-2026-11-14-030000.bottleship-backup
docker compose start bottleship
```

`docker compose run` uses Bottleship's own data folder from `compose.yaml`. (The
first `bottleship` is the service's name in `compose.yaml`; the image itself runs
`bottleship`, so the command is just `restore`.)

It asks for the passphrase (what you type isn't shown), or reads it from
`BOTTLESHIP_BACKUP_PASSPHRASE`. It refuses while Bottleship is running on that data folder.
What was in the data folder before is moved to `before-restore-…/` in it.
Delete that folder once Bottleship works as expected.

### What a restore checks

Nothing is changed unless the whole backup checks out: the passphrase, every
file's fingerprint, and the database itself. A backup that was cut short,
changed, or made by a **newer** Bottleship is refused (update Bottleship first). A backup
from an older Bottleship is brought up to date when Bottleship starts.

If a backup has no subdomain files, the subdomain files already in the data folder
are kept, and subdomains whose files are missing need uploading again.

## Free space

Making a backup needs free space in the data folder for a copy of the database
while it is made, and room for the backup itself. Restoring needs room for
everything in the backup beside what is there now.

## Disk space

Before making a backup, Bottleship checks there is room for the copy of the database and for the
backup file, and before restoring it checks each file before unpacking it. It always keeps 64 MB
spare so it can keep running. If there isn't room, nothing is written and the page says so: free
some space (old backups, for example), or leave out the subdomain files, and try again.
