# Running containers with Podman quadlets

A **quadlet** is a small text file that describes a container. Put it in the right folder and
systemd (the part of Linux that starts your services) runs that container like any other
service: it starts with your computer, restarts if it stops, keeps a log, and can be started,
stopped and updated with the commands you already know.

You don't need to know Podman or systemd to follow this page. It starts from nothing, makes one
working container, then explains each part so you can make your own. Bottleship's own
[install guide](INSTALL.md) and [Ghostship](GHOSTSHIP.md) use quadlets, so everything here
applies to them too.

**Why quadlets and not `podman run` or Docker Compose?**

- One file per container, easy to read, back up and share.
- systemd does the supervising: no extra program watches your containers.
- They start at boot with nothing else to set up.
- With Podman they can run as **your own account, with no root service**.

**What you need:** Podman 4.6 or newer (`podman --version` says which) on a Linux computer that
uses systemd (Debian, Ubuntu, Fedora and most others do). On Debian or Ubuntu:
`sudo apt install podman`. Some keys below need Podman 5; they say so. Every file in this guide
was checked with Podman 5.4 on Debian 13 (the first example was run, the rest were read by
Podman's own file checker).

## 1. Rootless or rootful?

| | **Rootless** (recommended) | **Rootful** |
|---|---|---|
| Runs as | your own account | root |
| Files go in | `~/.config/containers/systemd/` | `/etc/containers/systemd/` |
| Manage with | `systemctl --user …` | `sudo systemctl …` |
| Starts at boot | only after you turn on "linger" (below) | yes, by default |
| Ports below 1024 | not allowed by default | allowed |
| If the container is broken into | the attacker is only your account | the attacker is root |

Use rootless unless you have a reason not to. Everything below is rootless; for rootful, use the
other folder, leave out `--user` and put `sudo` in front.

Run this once, so your containers keep running when you are signed out and start after a reboot:

```sh
sudo loginctl enable-linger $USER
```

## 2. Your first quadlet

This runs a tiny web page that says who it is. Make the folder, then the file:

```sh
mkdir -p ~/.config/containers/systemd
nano ~/.config/containers/systemd/hello.container
```

```ini
[Unit]
Description=A tiny test web page

[Container]
Image=docker.io/traefik/whoami:latest
ContainerName=hello
PublishPort=8080:80

[Service]
Restart=always

[Install]
WantedBy=default.target
```

Tell systemd about the new file, and start it:

```sh
systemctl --user daemon-reload
systemctl --user start hello
```

Open `http://localhost:8080` (or run `curl http://localhost:8080`): you should see a few lines
about the container. That's it. To stop and remove it, delete the file, then:

```sh
systemctl --user stop hello
rm ~/.config/containers/systemd/hello.container
systemctl --user daemon-reload
```

**The name matters.** The file `hello.container` becomes a service called `hello.service`.
That's the name you use with `systemctl` and `journalctl`. You never run `systemctl enable`:
the `[Install]` part of the file does that when systemd reads it.

## 3. What is in the file

A quadlet has four parts, each in `[square brackets]`:

- **`[Unit]`**: a description, and what to wait for (for example `After=network-online.target`,
  or `After=database.service` to start after another quadlet).
- **`[Container]`**: the container itself. This is the part you will write most.
- **`[Service]`**: how systemd treats it. `Restart=always` brings it back if it stops.
  `TimeoutStartSec=300` gives a big image longer to download on the first start.
- **`[Install]`**: when to start it. `WantedBy=default.target` means "when I log in or the
  computer starts" (with linger turned on, that is at boot).

Lines starting with `#` are comments. A key can appear more than once (several
`PublishPort=` or `Volume=` lines are fine).

## 4. From a `docker run` command to a quadlet

Each part of a `docker run` or `podman run` command has a matching key:

| `run` option | Quadlet line |
|---|---|
| `--name web` | `ContainerName=web` |
| `-p 8080:80` | `PublishPort=8080:80` |
| `-v data:/data` | `Volume=data:/data` |
| `-e KEY=value` | `Environment=KEY=value` |
| `--env-file file` | `EnvironmentFile=/path/to/file` |
| `--restart always` | `Restart=always` in `[Service]` |
| `--read-only` | `ReadOnly=true` |
| `--cap-drop ALL` | `DropCapability=ALL` |
| `--security-opt no-new-privileges` | `NoNewPrivileges=true` |
| `--user 1000:1000` | `User=1000:1000` |
| `--network mynet` | `Network=mynet.network` (see section 6) |
| `--health-cmd …` | `HealthCmd=…` (see section 7) |
| `--label a=b` | `Label=a=b` |
| `--memory 512m` | `PodmanArgs=--memory=512m` |
| anything else | `PodmanArgs=--the-option` |

`PodmanArgs=` hands any other option straight to Podman, so nothing is out of reach.

**Use the full image name**, with the registry: `docker.io/library/nginx:1.27`, not `nginx`.
A short name can be refused or ask you a question, and updates (section 8) need the full name.

To convert a whole Compose file or `podman run` command for you, the free tool
[podlet](https://github.com/containers/podlet) writes the quadlet files. Check what it gives
you: it is a good start, not a finished file.

## 5. Where a container keeps its files

Anything a container writes disappears with it, unless you give it a place to keep it:

```ini
# A named volume: Podman makes it and looks after where it lives. Easiest.
Volume=myapp-data:/data

# A folder you choose (a bind mount), with the same permissions as you:
Volume=/srv/myapp:/data:Z
```

The `:Z` at the end matters on Fedora, RHEL and anything with SELinux (it lets the container use
the folder). It does no harm on other systems.

**"Permission denied" on a folder** is the most common problem. A rootless container's
"root" is really your account, so folders you own work as they are. If the program inside runs as
another user (many images do), either:

- add `UserNS=keep-id:uid=1000,gid=1000` (use the number the image's program runs as), so that
  user is you on the outside, or
- add `:U` to the volume (`Volume=/srv/myapp:/data:U`), which changes the folder's owner to
  match. Don't use `:U` on a folder you also use for other things.

To make a read-only mount, end it with `:ro` (`Volume=/srv/media:/media:ro`).

## 6. Containers that talk to each other

Two containers on Podman's default network can't find each other by name. Make a network (its own
file) and put both on it:

```ini
# ~/.config/containers/systemd/apps.network
[Network]
```

```ini
# in each .container file
[Container]
Network=apps.network
```

On the same network a container reaches another by its `ContainerName` (a database called
`db` is at the address `db`). Only publish a port (`PublishPort=`) for what people really open from
outside. To publish a port only for the computer itself, put the address first:
`PublishPort=127.0.0.1:8585:8585`.

> [!WARNING]
> **Never forward port 8585 on your router.** Until you finish "Go online" with Caddy, Bottleship must only be reachable from your home network. On Podman 4, add `Network=pasta` to the `[Container]` section so Bottleship sees each visitor's real address (Podman 5 and newer already do). See [Never forward the port](INSTALL.md#never-forward-the-port).

To start one after another, in the second file's `[Unit]` part:

```ini
[Unit]
Requires=db.service
After=db.service
```

## 7. Health checks

A health check is a command Podman runs now and then to ask "are you working?". `podman ps`
then shows **healthy** or **unhealthy**.

```ini
HealthCmd=curl -f http://localhost:8080/ || exit 1
HealthInterval=30s
HealthTimeout=10s
HealthRetries=3
HealthStartPeriod=20s
```

Small images often have no shell and no `curl`. For those, use the program's own check as a list
(no shell needed), the way Bottleship does:

```ini
HealthCmd=["/usr/local/bin/bottleship","healthcheck"]
```

A check only reports. To have systemd restart an unhealthy container, add
`HealthOnFailure=restart` (Podman 5).

## 8. Keeping images up to date

Put this in `[Container]`:

```ini
AutoUpdate=registry
```

and turn on Podman's timer once (it checks daily):

```sh
systemctl --user enable --now podman-auto-update.timer
```

To see what it would change without changing anything: `podman auto-update --dry-run`.
To update right now: `podman auto-update`.

Know what you are choosing. An image tag like `:latest` moves, so an update can bring a new
version of the app, including changes to its data. For something you can't afford to break,
use a fixed tag (`:1.27.3`) and update it by hand after making a backup. `AutoUpdate=registry`
only works with a full image name (section 4).

## 9. Locking a container down

These four lines make a container much harder to misuse. Add them to everything that allows it:

```ini
ReadOnly=true
DropCapability=ALL
NoNewPrivileges=true
User=1000:1000
```

`ReadOnly=true` makes the container's own files read-only: it can only write to the volumes you
gave it. If a program fails with "read-only file system", give it a place to write with
`Tmpfs=/tmp` or another `Volume=`. Add back only what it needs (for example
`AddCapability=NET_BIND_SERVICE`). Bottleship and Ghostship both run this way.

## 10. Passwords and keys

Don't put a password straight in the file: it's readable by anyone who can read the file. Make
a Podman secret once, and name it in the quadlet:

```sh
printf '%s' 'the-password' | podman secret create db-password -
```

```ini
Secret=db-password,type=env,target=DB_PASSWORD
```

The program sees an environment variable `DB_PASSWORD`. For several settings at once, put them in
a file only you can read (`chmod 600`) and use `EnvironmentFile=`.

## 11. Everyday commands

| To | Rootless | Rootful |
|---|---|---|
| Start, stop, restart | `systemctl --user start NAME` | `sudo systemctl start NAME` |
| See if it is running | `systemctl --user status NAME` | `sudo systemctl status NAME` |
| Read its log | `journalctl --user -u NAME` | `sudo journalctl -u NAME` |
| Follow the log live | `journalctl --user -fu NAME` | `sudo journalctl -fu NAME` |
| After you change a file | `systemctl --user daemon-reload`, then `restart` | the same with `sudo` |
| See the real unit made from your file | `systemctl --user cat NAME` | `sudo systemctl cat NAME` |
| List containers | `podman ps` | `sudo podman ps` |

`NAME` is the file name without `.container`. A running container is in `podman ps`; one that
exited is in `podman ps -a`.

## 12. When it doesn't work

**Nothing happens and `systemctl status NAME` says the unit isn't found.** systemd turned your
file down. Ask Podman why:

```sh
/usr/lib/systemd/system-generators/podman-system-generator --user --dryrun
```

(without `--user` for rootful; on Fedora and some others the program is at
`/usr/libexec/podman/quadlet`, which the first path is a link to on Debian). It prints the unit
it would make, or says which line is wrong (a misspelled key, a missing `Image=`). The same
command is a good check before you restart.

**It starts and stops straight away.** Read the log: `journalctl --user -u NAME`. The program's
own error is there. The usual causes: a folder it can't write to (section 5), a missing
setting, or a port already taken (`ss -ltn` shows what is using it).

**"Permission denied" publishing port 80 or 443 as rootless.** Rootless can't use ports below
1024 by default. Publish a higher port and put a proxy in front of it, or allow low ports once:
`echo 'net.ipv4.ip_unprivileged_port_start=80' | sudo tee /etc/sysctl.d/50-low-ports.conf`
and `sudo sysctl --system`.

**It doesn't start after a reboot (rootless).** You haven't turned on linger:
`sudo loginctl enable-linger $USER`.

**I changed the file and nothing changed.** systemd only rereads files when told:
`systemctl --user daemon-reload`, then `restart`.

**"Failed to pull image".** Check the full name and tag, whether the image is private (then
`podman login REGISTRY` first), and that this computer reaches the internet.

## 13. Examples from Bottleship

Bottleship itself, as in the [install guide](INSTALL.md):

```ini
[Unit]
Description=Bottleship

[Container]
Image=ghcr.io/theneighborhoodnerd/bottleship:latest
ContainerName=bottleship
# Never forward port 8585 on your router: see INSTALL.md, "Never forward the port".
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

Ghostship, its optional companion for each machine, has its own file made for you under
**Settings → Host settings**. See [Ghostship](GHOSTSHIP.md) for what each line does.

## From Bottleship

Once a machine runs [Ghostship](GHOSTSHIP.md) and its owner allows `stack_read` and
`stack_write` on the machine, you can write quadlet stacks from Bottleship instead of by hand:
**Hosts → Stacks**, then **New stack**, or **Edit** on one of Bottleship's own stacks. The
review shows each change and what the stack may do before anything is written, and **Undo**
puts the version before back. Bottleship writes only in its own folder (`bottleship/` inside
the quadlet folder); your own files are shown, never changed. A compose project on a Podman
machine can be turned into quadlets with **Convert to quadlets**. How to turn it on:
[Stacks](GHOSTSHIP.md#stacks-writing-quadlet-and-compose-files-from-bottleship).

## Back up what matters

A quadlet file is only the recipe. Your data is in the volumes and folders it names. Back up
both: copy the `.container` files, and back up the volumes (for Bottleship, use its own backup
under Settings → Backups, see [Backing up Bottleship](BACKUPS.md)). A recipe and its data together
bring a container back on a new computer in a few minutes.
