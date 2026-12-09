# Bottleship on a Raspberry Pi

> **Draft (step 51, `s39`).** Not yet followed from a blank card on every board below. Until it has
> been, treat the board list as the plan, not a promise.

Bottleship runs on a Raspberry Pi with the same image as on any other server. This guide covers
what's different on a Pi: the system, Podman, where to keep the data, and memory.

## Which Pi

| Board | Memory | Notes |
|---|---|---|
| Pi 5 | 2 GB or more | The fastest. 4 GB or more if you run media apps beside Bottleship. |
| Pi 4 | 2 GB or more | Bottleship and a few other apps. On a Pi 4, a 2 GB subdomain upload took about 6 minutes. |

All of them need a **64-bit system**. Bottleship has no image for 32-bit Raspberry Pi OS.

**Not supported: Pi 3, Pi Zero 2 W and older.** Bottleship itself is small (about 20 MB when
idle, about 125 MB if everything happens at once), so it may well start on them. But it's there to sit in front
of your other apps, and those don't fit in 1 GB or 512 MB, over USB 2.0 and slow networking. A
Pi 3 or Zero is a fine home for a small job like Pi-hole, watched by Bottleship from a bigger
machine.

## 1. The system

1. Install **Raspberry Pi Imager** on another computer.
2. Choose your board, then **Raspberry Pi OS Lite (64-bit)**. Lite has no desktop, which leaves
   more memory for Bottleship. Use the current version (based on Debian 13, "Trixie", or newer):
   older versions give a Podman too old for the install guide's quadlet.
3. When the Imager offers to customise the system, set a hostname (for example `homeserver`),
   your user name, an SSH key and the Wi-Fi if you don't use a cable. Then you never need a screen
   or keyboard on the Pi.
4. Put the card in the Pi, start it, and sign in from your computer with the user name you chose:
   `ssh yourname@homeserver.local`.

Use the official power supply. A weak one makes the Pi slow itself down without saying so.

## 2. Podman

Bottleship runs under **Podman**, as your own account, with no root service (the install
guide's recommended way):

```sh
sudo apt update
sudo apt install podman
sudo loginctl enable-linger $USER
```

`podman --version` should say 4.4 or newer. The last line keeps Bottleship running when you
sign out of the Pi. Then follow [INSTALL.md](INSTALL.md) from "1. Start Bottleship", way **A**
(Podman). The steps are the same as on any server.

Docker works too (way **B** in the install guide), but anyone who can use Docker can take
over the whole Pi, which is why Podman comes first.

## 3. Keep the data off the SD card

SD cards wear out when they're written to a lot, and they fail without warning. Bottleship
writes a little all the time (sign-ins, uptime checks, the sites you upload). For anything you'd
miss, put the data folder on a **USB SSD** (a USB stick wears out too).

1. Plug in the SSD and find it: `lsblk`. Say it's `/dev/sda1`.
2. Format it for Linux. **This erases everything on the SSD**, so check the name twice:
   `sudo mkfs.ext4 /dev/sda1`. (New SSDs usually come formatted for Windows or Mac, which
   Bottleship's folder can't use.)
3. Mount it at start-up. Find its ID with `sudo blkid /dev/sda1`, then add a line to
   `/etc/fstab`, with your ID:
   ```
   UUID=your-id-here  /mnt/ssd  ext4  defaults,noatime,nofail  0  2
   ```
   Then `sudo mkdir -p /mnt/ssd && sudo mount -a`. `nofail` lets the Pi start even when the SSD
   is unplugged; without it, a Pi with no screen just never comes back. If Bottleship ever
   won't start after a restart, check first that the SSD is plugged in.
4. Make Bottleship's folder there, owned by you. The install guide's
   `UserNS=keep-id:uid=65532,gid=65532` line runs Bottleship as your own account, so the folder
   needs no other owner:
   ```sh
   sudo mkdir -p /mnt/ssd/bottleship
   sudo chown $USER: /mnt/ssd/bottleship
   ```
   (With Docker instead: `sudo chown 65532 /mnt/ssd/bottleship`.)
5. Use the folder in place of the named volume. In `bottleship.container`, change the
   `Volume=` line to:
   ```ini
   Volume=/mnt/ssd/bottleship:/data
   ```
   then `systemctl --user daemon-reload && systemctl --user restart bottleship`.
   (With Docker: in `compose.yaml`, `- /mnt/ssd/bottleship:/data` under `volumes:`, and delete
   the `volumes:` section at the bottom of the file.)

Backups belong on a different disk again; see [BACKUPS.md](BACKUPS.md).

## 4. Memory

Bottleship keeps its own memory in check: it hashes at most three passwords at once and makes
one backup at a time. Measured on a Pi 4: about 20 MB when idle, 66 MB during a 2 GB upload and a
backup, and 77 MB with three password checks at once: about 125 MB if it all happens together. Leave the rest of the board for your other apps.

**Container memory limits don't work on a stock Pi.** Raspberry Pi OS turns off the part of
the kernel that Podman and Docker use for them (the memory cgroup), so a `Memory=` line in a
quadlet or a `mem_limit:` in `compose.yaml` is quietly ignored, and `podman stats` shows no
memory. If you want limits for your other containers, add ` cgroup_enable=memory` to the end of
the single line in `/boot/firmware/cmdline.txt` and restart the Pi.

## Checking a Pi (for testers)

`scripts/pi/` in the repository has the checks used for this guide:

They use Podman when it's installed, and Docker otherwise; `BOTTLESHIP_ENGINE=docker` picks
Docker.

- `check-board.sh`: is this board ready (64-bit system, Podman, power, where the data is)?
- `fetch-test-image.sh <run id>`: before a release, loads the ARM test image CI built from a
  pushed `pi-image/...` branch (the "Pi test image" workflow) as `bottleship:pi-test`; then
  `run-checks.sh bottleship:pi-test`. Nothing is built on the board.
- `run-checks.sh <image> [version]`: the release smoke test on the board, then a load test (a
  big subdomain upload, a backup, many sign-ins at once) with Bottleship's memory and timings recorded.
- `disk-writes.sh [minutes]`: how much the board writes to its disk.
- `app-writes.sh <container> [minutes]`: how much Bottleship itself writes, even on a busy board.
- `plugin-timing.py <port> <container>`: how long a code plugin's call takes on the board, against
  its 2-second limit, and what happens to one that runs for ever (start a throwaway Bottleship
  first; the script restarts it once).
