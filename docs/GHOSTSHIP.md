# Ghostship: Bottleship's companion on each machine

Ghostship is a small, optional container you run on each machine Bottleship should look after.
It reports the machine's readings (CPU, memory, disks, temperatures) and its containers. Later
parts of step 44 add container care (start, stop, restart, update), logs and a watchdog, each
only if that machine's own settings allow it.

What Ghostship is for, how it stays safe, and what's planned, in one place:
[ghostship/README.md](../ghostship/README.md). This page is the how-to.

**Without Ghostship, Bottleship works as before**, but it has no machine stats, container care
or watchdog. So it's recommended on the machine that runs Bottleship, at least.

## How it stays safe

- **It opens no port.** Ghostship connects out to Bottleship; nothing can connect to it.
- **It pairs with a one-time code**, made in Bottleship and typed on the machine. The code works
  once, for 10 minutes, and allows 3 wrong tries from one address (20 in all), so someone else
  can't use it up for you. Its secret part is never sent.
- **Everything between them is encrypted and checked**, with the Noise protocol (the one
  WireGuard uses). Each side proves who it is on every connection, so a stranger can't pretend to
  be either.
- **A reinstalled Bottleship can't take over your machines.** Its key is new, so each machine
  shows as not connected until you pair it again by typing a new code on the machine itself.
- **It does only what that machine allows**, in `GHOSTSHIP_ALLOW`. Plugins, code plugins and
  program tokens can never reach it.
- **Be aware:** if you give Ghostship the container socket (for the container list, and later
  container care), it can in effect do anything on that machine. That is why the safety above
  matters. Leave the socket out if you only want readings.

## Adding a machine

1. In Bottleship, go to **Settings → Machines**, give the machine a name, and check the address
   Ghostship should use to reach Bottleship (like `http://192.168.1.10:8585`, or your
   `https://` address if it goes through Caddy). Bottleship asks you to confirm it's you.
2. Bottleship shows how to start Ghostship (a quadlet file for Podman first, then a `docker run`
   command). The pairing code is already in it (`GHOSTSHIP_PAIR_CODE`). On that machine, start it.
   Ghostship pairs itself on its first start (#444). The code works once, for 10 minutes. After
   that the line does nothing: a restart never pairs again.

Within a minute the machine shows as **Connected** in Settings → Machines, with its readings.
Open its page and check that the host name is your machine's, so you know nobody else used the
code first.

If it didn't pair, Ghostship's log says why (`podman logs ghostship`) and it keeps running
unpaired, without calling Bottleship again. Pair it by hand within the 10 minutes, or make a new
code:

```sh
podman exec ghostship ghostship pair XXXX-XXXX-XXXX-XXXX    # or: docker exec ...
```

**Letting Bottleship change what the machine allows** (later, and only if you want it): run
`ghostship qr` on the machine once (`podman exec -it ghostship ghostship qr`) and scan the QR
code with the authenticator app you use for two-factor. Bottleship then asks for its 6-digit code
before it changes what the machine allows. The secret is made on the machine and stays there.
Until it has been shown, Bottleship's codes are refused (and don't count as wrong), but
`ghostship unlock` on the machine still works. Readings never need it.

**On a NAS?** [Unraid](UNRAID.md) and [TrueNAS SCALE](TRUENAS.md) have their own guides (their
disks and Docker sockets differ). **Worried about the whole machine going down?** See
[When a whole machine is down](TAKEOVER.md).

## What the start command mounts

| Line | Why |
|---|---|
| `--read-only --cap-drop ALL --security-opt no-new-privileges:true` | Locks the container down |
| `-v /var/run/docker.sock:…` and `--group-add …` | The container list (needs `containers` in `GHOSTSHIP_ALLOW`). Leave out for readings only |
| `--mount type=bind,src=/,dst=/disks/system,readonly,bind-recursive=disabled` | Disk space, read-only and without the mounts inside `/` (so not the Docker socket either). Each folder under `/disks` is one disk: add another the same way for each disk |
| `-v ghostship-data:/data` | Its keys (readable by Ghostship only) |

`GHOSTSHIP_ALLOW` is a list of words, one for each thing the machine allows (default:
`stats,temperatures,disks`). [All 20 words](#every-allow-word) are in one table below. An unknown
word stops Ghostship with a message, so a typo never allows more or less than you meant. Podman
works through its Docker-compatible socket.

## Graphics cards

With `gpus` in `GHOSTSHIP_ALLOW`, the machine's page has a **Graphics cards** section: each card's
name, temperature, how busy it is, video memory used, and power. Bottleship keeps these like the
other readings. Nothing about a card is ever changed, and no programs or fan speeds are shown.

- **NVIDIA:** Ghostship runs `nvidia-smi` (nothing else, with fixed options). The container has to
  be given the card by NVIDIA's container toolkit, which also puts `nvidia-smi` inside it. With
  Docker, add `--gpus all` (or `--gpus device=0`) to the `docker run` command. With Podman, set
  up the toolkit's CDI file once on the host (`sudo nvidia-ctk cdi generate
  --output=/etc/cdi/nvidia.yaml`) and add `--device nvidia.com/gpu=all`.
- **AMD:** Ghostship reads the card's files under `/sys`. A container already sees `/sys`, the same one the
  Temperatures section reads; no extra setting.
- **Intel:** only the temperature, which the Temperatures section already shows.

If there is no card, or `nvidia-smi` isn't in the container, the section just doesn't appear.
Add `gpus` to the allowed list with a six-digit code like the other words; it is not on by default.

## Starting, stopping and restarting containers

On a machine's page, each container has **Start**, **Stop** or **Restart** buttons, but only for
what that machine allows. Ghostship decides, not Bottleship: it checks the machine's own list
before every action and answers done or refused (and why). If it doesn't answer within 30
seconds, the page says so; it never claims something happened that it can't confirm. Every
action goes in Settings → Activity.

**Note:** with start, stop or restart allowed but not the container list, Bottleship can still learn whether a container name exists (from the answer). **Never touched from Bottleship:** Ghostship itself, Bottleship and Caddy, and any container with
the label `ghostship.protected=true`. A container labelled `ghostship.deny=stop,restart` refuses
those actions.

## Updating a container

With **update** allowed, each container on a machine's page has an **Update** button. Ghostship:

1. checks it can be put back if things go wrong, and refuses (changing nothing) if not:
   - a container pinned to one exact image (`@sha256:…`): nothing can be newer;
   - one started with `--rm`: it deletes itself when stopped;
   - one whose image wasn't confirmed to come from its registry: with Docker, the registry must
     confirm it has the very image running now; with Podman, or a registry on the machine itself,
     the container must carry the label `io.containers.autoupdate=registry` (`AutoUpdate=registry`
     in a quadlet), set on the container, not by its image. Ghostship never swaps a locally built
     image for a downloaded one that happens to have the same name;
   - one that other containers share a network, processes or volumes with
     (`network_mode: container:…`, `volumes_from`): update those by hand;
   - Bottleship, Caddy, Ghostship itself, and containers labelled `ghostship.deny=update`;
2. downloads the newest image for the container's tag (`:latest` or `:1.4` can move);
3. if it is new, notes what it is about to do (so it can undo it if Ghostship stops halfway),
   stops the container and keeps it aside, and makes it again on the new image with all its own
   settings: environment, ports, volumes and their data, networks and aliases, restart policy,
   user, labels (so compose still recognises it). What the old image set by default (its command,
   its version) comes from the new image instead. No compose files are read;
4. watches the new one for 2 minutes. If it stops, restarts, fails its health check, or isn't
   healthy by the end, it is removed and **the old container is put back** as it was, and an
   alert "App update put back" goes out;
5. otherwise removes the old container. The old image is kept, and volumes are never removed.

One update runs at a time per machine, and while a container is being updated every other action
on it waits. The button answers straight away ("updating…"); the outcome goes in
Settings → Activity a few minutes later. If something goes wrong that can't be put back, the alert
"App update went wrong" says to check it by hand.

If Bottleship loses the connection while an update runs, the update still finishes, but its
outcome only shows in Ghostship's own log (`docker logs ghostship`) until warnings kept while
Bottleship is away arrive (step 44e). If Ghostship itself stops halfway, it puts the old container
back when it starts again.

## Quadlets (Podman run by systemd)

Containers that systemd runs from a quadlet `.container` file are started, stopped, restarted and
updated through systemd, never directly (systemd would fight it). Ghostship checks the unit really
is the quadlet for that container before acting, so a container can't point it at another
service. An update downloads the new image under the same tag and restarts the unit; if the new
version fails, the tag goes back to the old image and the unit is restarted again.

Ghostship needs systemd's bus and permission to start, stop and restart units. For **rootful
Podman** (quadlets in `/etc/containers/systemd/`), once, as root:

```sh
# A user of its own for Ghostship (not 65532, which many images use), allowed Podman's socket.
useradd --system --user-group --no-create-home --shell /usr/sbin/nologin ghostship
mkdir -p /etc/systemd/system/podman.socket.d
printf '[Socket]\nSocketGroup=ghostship\n' > /etc/systemd/system/podman.socket.d/ghostship.conf
systemctl daemon-reload && systemctl enable --now podman.socket && systemctl restart podman.socket

# Allow that user to start, stop and restart quadlet services (and clear a failed one), nothing else.
cat > /etc/polkit-1/rules.d/50-ghostship.rules <<'RULES'
polkit.addRule(function(action, subject) {
    if (action.id != "org.freedesktop.systemd1.manage-units" || subject.user != "ghostship") {
        return polkit.Result.NOT_HANDLED;
    }
    var verb = action.lookup("verb");
    var unit = action.lookup("unit");
    if (["start", "stop", "restart", "reset-failed"].indexOf(verb) < 0 ||
        !/^[A-Za-z0-9:_.@\-]+\.service$/.test(unit)) {
        return polkit.Result.NOT_HANDLED;
    }
    try {
        var source = polkit.spawn(["/usr/bin/systemctl", "show", "--property=SourcePath", "--value", "--", unit]).trim();
        if (/^\/(etc|usr\/share|usr\/lib|run)\/containers\/systemd\/.+\.container$/.test(source) &&
            source.indexOf("/../") < 0) {
            return polkit.Result.YES;
        }
    } catch (error) {
    }
    return polkit.Result.NOT_HANDLED;
});
RULES
```

Then start Ghostship with Podman's socket and systemd's bus, as that user:

```sh
podman run -d --name ghostship --read-only --cap-drop ALL --security-opt no-new-privileges \
  --user "$(id -u ghostship):$(id -g ghostship)" \
  -v /run/podman/podman.sock:/var/run/docker.sock \
  -v /run/dbus/system_bus_socket:/run/dbus/system_bus_socket \
  -e GHOSTSHIP_SYSTEMD=unix:path=/run/dbus/system_bus_socket \
  -v ghostship-data:/data:U \
  … (the rest of the snippet Bottleship shows)
```

For a quadlet to be updated, its `.container` file says so with `AutoUpdate=registry` (Podman
can't confirm where an image came from, so the container must say it comes from its registry).
Quadlets with `Pull=always` or `Pull=newer` aren't updated by Ghostship (they would download the
new image again after a put-back); Podman's own `podman auto-update` suits them.

(The stricter rule above, limited to quadlet services, and the user with its own number are the
recommended set-up; the live test so far used a rule allowing any unit and uid 65532.)

For **rootless Podman** (Bottleship's own install guide uses it), Settings → Machines shows the
quadlet file to use: put it in `~/.config/containers/systemd/ghostship.container`, switch on
Podman's socket once (`systemctl --user enable --now podman.socket`), then
`systemctl --user daemon-reload && systemctl --user start ghostship` and
`podman exec ghostship ghostship pair <code>`. No polkit rule is needed: an account may manage its
own units. Tried on dev-box (Podman 5.4, 2026-11-22): pairing, readings, disks, the container
list, system services and restarting a quadlet from Bottleship all worked. What the file does
differently from Docker, and why:

- `UserNS=keep-id` and `User=%U:%G`: Ghostship runs as your own account, inside the container
  and out. systemd's bus checks that, and refuses Ghostship as any other user.
- `/` is mounted read-only **with** the mounts inside it: rootless Podman can't leave them out.
  Rootless, that only shows Ghostship what your account can already read.
- **On the machine that runs Bottleship**, a rootless container can't reach Bottleship at the
  machine's own address (it reaches itself). Use `http://host.containers.internal:8585` there.
- If that machine doesn't run Bottleship, run `sudo loginctl enable-linger $USER` once, so
  Ghostship keeps running when you're signed out.

Without `GHOSTSHIP_SYSTEMD`, quadlets are listed but every action on them is refused.

## System services (apps that run directly on the machine)

Apps that aren't in a container, like Caddy, Jellyfin or Plex run by systemd, can show on their
machine's page under **System services**: running, stopped, failed, starting, stopping or not
found, and since when. You are alerted when one **fails** or **stops without being asked to**
(a service you stop from Bottleship doesn't alert). Where the machine's owner allows it, an admin
can also start, stop and restart them, with a second step signed in, like containers. Every use
goes in the activity log.

The **machine's own settings decide everything**; Bottleship can't widen them:

- `GHOSTSHIP_UNITS`: the services to show, by name, separated by commas (at most 16), each ending
  in `.service`: `GHOSTSHIP_UNITS=jellyfin.service,caddy.service,plexmediaserver.service`.
  Ghostship only ever looks at these. Use the unit's **real name** (`systemctl show -p Id
  jellyfin.service`), not an alias, in this list and in the polkit rule below: polkit sees the real
  name. A service that can't be read for a moment shows as unknown, not as gone.
- `units` in `GHOSTSHIP_ALLOW`: read their state. Like `temperatures`, it can also be turned on
  from Bottleship with the six-digit code.
- `unit_control` in `GHOSTSHIP_ALLOW`: allow start, stop and restart (and clearing a failed
  state before a start). **Only the machine's own setting turns this on or off**, and it needs the
  polkit rule below. **Ghostship must run as the `ghostship` user** (not root) for this: polkit
  never checks root, so the rule would protect nothing, and Ghostship refuses to start with
  `unit_control` as root.
- Ghostship needs systemd's bus, like quadlets: `GHOSTSHIP_SYSTEMD=unix:path=/run/dbus/system_bus_socket`
  (mount `/run/dbus/system_bus_socket`; see [Quadlets](#quadlets-podman-run-by-systemd)).

**Never touched, even if named:** anything starting with `ssh`, `sshd`, `dbus`, `systemd-`,
`polkit`, `docker`, `containerd`, `podman`, `ghostship` or `bottleship`, the network and firewall
services (`NetworkManager`, `networking`, `wpa_supplicant`, `tailscaled`, `cloudflared`, `nftables`,
`iptables`, `ufw`, `firewalld`), templates (names with `@`), and
anything with `/` or `..`. Stopping those could lock you out of the machine or stop Ghostship
itself. Ghostship checks the name you typed **and** the real name and every alias systemd has for
the unit (on Debian `sshd.service` is another name for `ssh.service`), when reading and again
before each action. A name that fails stops Ghostship at start with a message saying which.

Reading needs no rule. **Controlling needs a polkit rule written by you** that lists the same
services and allows only start, stop, restart and reset-failed for them, so even a bug in
Ghostship couldn't touch any other service. On Debian, polkit has to be installed first
(`apt install polkitd`). As root, with the `ghostship` user from the Quadlets section:

```sh
cat > /etc/polkit-1/rules.d/51-ghostship-services.rules <<'RULES'
// The same names as GHOSTSHIP_UNITS; nothing else is allowed.
var allowedUnits = ["jellyfin.service", "caddy.service", "plexmediaserver.service"];
polkit.addRule(function(action, subject) {
    if (action.id != "org.freedesktop.systemd1.manage-units" || subject.user != "ghostship") {
        return polkit.Result.NOT_HANDLED;
    }
    var verb = action.lookup("verb");
    var unit = action.lookup("unit");
    if (["start", "stop", "restart", "reset-failed"].indexOf(verb) >= 0 &&
        allowedUnits.indexOf(unit) >= 0) {
        return polkit.Result.YES;
    }
    return polkit.Result.NOT_HANDLED;
});
RULES
```

Starting a service also starts what it depends on, and can stop services it conflicts with
(`Conflicts=`). Stopping a service also stops the services that need it. That is systemd's
normal behaviour.

Ghostship also never acts on services that would cut you off: ssh, the network (NetworkManager,
dhcpcd, Wi-Fi, VPNs such as WireGuard, Tailscale, ZeroTier, NetBird and OpenVPN), the firewall,
the sign-in prompts, cron, the container engines and itself, even if they are listed. That list
only catches mistakes; this polkit rule is the real limit.

Without this rule, or a service that isn't in it, the buttons show but systemd refuses and the
page says so. To stop controlling from Bottleship, remove `unit_control` and restart Ghostship;
remove the rule file to take the power away from Ghostship altogether.

A service stopped on purpose by you (`systemctl stop`) alerts once, because Bottleship can't tell
who did it, and stays flagged until it runs again. Leave out services that are meant to stop
(one-shot jobs). A service in a restart loop alerts once, not every time, and at most ten alerts
an hour come from one machine. Service logs (journald) and user services (`systemctl --user`)
aren't read.

## The container map

**Settings → Containers** (also linked from each machine's page) draws what every machine runs:
its Podman pods and compose projects, their containers, and, for each app Bottleship puts behind
Caddy, the way in from the internet ("sonarr.example.com → Caddy → through the gate →
sonarr:8989"). Watchdog warnings sit on the container they are about. Below the map are tables
of the containers (ports, networks, the folders and volumes each one uses, what it depends on,
its quadlet file), the images (size, age, which containers use each one, unused ones marked),
the networks, and the quadlet files. Only admins who signed in with their second step see it.

It needs `containers` in `GHOSTSHIP_ALLOW`. Bottleship asks each machine's Ghostship for the
details when it connects and every 10 minutes, and again when you open the page if they are more
than a minute old. An older Ghostship doesn't know how to answer, so it is never asked; update it
to see more than the container list.

**What is never read for it:** a container's environment (where passwords usually are), its
command, and labels other than the few that name its compose project, service, dependencies, the
systemd unit that runs it and whether it updates itself. Quadlet files are read for a short list
of settings only (`Image`, `Pod`, `PodName`, `Network`, `PublishPort`, `ContainerName`,
`ServiceName`, `AutoUpdate`, `Requires`, `After`, `Wants`), never `Environment`, `Secret`,
`Exec` or the rest. Each file is also sent as a fingerprint made with a key only that Ghostship
holds (`inventory.key` in its data volume), so Bottleship can tell a file changed without anyone
being able to work out what is in it.

**Showing quadlet files.** Mount the quadlet folders into Ghostship read-only and name them, at
most four, in `GHOSTSHIP_QUADLETS`:

```sh
  -v /etc/containers/systemd:/quadlets/system:ro \
  -e GHOSTSHIP_QUADLETS=/quadlets/system \
```

(and for a user's own quadlets, `-v /home/<user>/.config/containers/systemd:/quadlets/<user>:ro`,
added to the list with a comma). Ghostship reads each folder and one folder down, skips links,
anything that isn't a plain file and files over 64 KB, and never follows a link out of the
folder. A container is shown in its pod only when systemd confirms which quadlet runs it, which
needs `GHOSTSHIP_SYSTEMD` (see Quadlets above); a container's label alone is never trusted.

**Newer at its registry.** On a machine that allows `update`, Ghostship asks each image's own
registry once a day which image its tag points to now, and the Images table says whether a newer
one is there. It asks only over HTTPS, only the image's own registry (and Docker Hub's or GitHub's
token service), never an address on your own network, and never with a password: a private image
shows "Not known". Podman and Docker images alike.

**Limits.** Podman doesn't report a container's networks and folders through the connection
Ghostship uses, so those columns are empty for Podman containers; pods come from quadlet files,
so a pod made by hand with `podman pod create` shows its containers "on their own". Compose
dependencies need Docker Compose 2.20 or later (podman-compose doesn't record them). "Newer at
its registry" needs `update` allowed (see below).

## Reading a container's logs

With **logs** allowed, each container on a machine's page has a **Logs** link: its newest 200
lines, errors in red and warnings in amber, times in UTC. New lines appear every 5 seconds (or
press Refresh). Nothing is kept: Bottleship asks the machine each time.

Logs can hold secrets, so:

- Common codes in web addresses (reset, invite and confirmation links; anything named like a
  token, key, password or signature, also inside encoded addresses) are hidden in what is shown.
  Not every secret can be recognised, so treat logs as private anyway.
- **Ghostship's, Bottleship's and Caddy's own logs** (the protected containers) are read only if
  the container has the label `ghostship.allow=logs`: a proxy's access log holds the addresses
  people opened, password-reset links among them.
- `ghostship.deny=logs` on a container refuses its logs.
- Every time someone opens a container's logs, it goes in Settings → Activity.

## Warnings

Bottleship watches what each Ghostship reports and shows anything wrong under **Needs attention**
on the machine's page:

- a disk **85 %** full (warning) or **95 %** (critical);
- a temperature sensor at **80 °C** (warning) or **85 °C** (critical) for five minutes or more;
- a container that keeps restarting, fails its health check, or stopped with an error after
  running;
- a system service that failed or stopped by itself (see [System services](#system-services-apps-that-run-directly-on-the-machine));
- a drive that says it is failing, has a critical warning or has sectors it can't read (see
  [Drive health](#drive-health-smart), which needs a small timer on the machine);
- the processor, memory, load or network traffic held over a limit for ten minutes (the limits and
  the minutes are yours to set for each machine, or for every machine at once, on the machine's
  page and on the list of machines);
- a battery that is discharging at 20 % (warning) or 10 % (critical);
- a storage pool or RAID array that is not healthy (see [Storage pools](#storage-pools-and-raid));
- a network check from the machine that has failed three times in a row (see
  [Network checks](#network-checks-from-the-machine));
- the machine not heard from for three minutes (checked every minute, starting five minutes after
  Bottleship itself starts, so a restart of Bottleship doesn't raise it).

An alert goes to your alert services (Settings → Alerts, "a machine needs
attention") only when something is raised, gets worse, or is fixed, never once per reading. A
problem counts as fixed after five minutes without it, so a crash loop isn't told as fixed and
broken again over and over. At most ten alerts an hour are sent about one machine; past that, one
summary says to look at its page. A disk or reading that is no longer reported (unmounted, or
turned off) is simply dropped, not told as fixed. Disk health (SMART) is read by a small timer on
the machine rather than by Ghostship, which never runs as root: see
[Drive health](#drive-health-smart).

### The watchdog

While Bottleship is online, the same Needs attention list also warns when something can be
reached without going through Bottleship's gate:

- **Ghostship's container publishing a port**: it never needs one. Remove it.
- **An app behind the gate whose port a container on that machine publishes on every address**
  (an app reached at `localhost:8989`, and Sonarr's container started with `-p 8989:8989`):
  people on the network can open it around the gate. Publish it on `127.0.0.1` only, or put Caddy
  and the app on one Docker network and publish nothing. Apps Caddy reaches by container name on a
  Docker network are checked too.

Bottleship's own container published for use at home (`-p 8585:8585`) isn't warned about: other
machines' Ghostships and at-home use need it, and once online Bottleship refuses anything that
didn't come through Caddy anyway.

At home only, these aren't warned about: the gate isn't in play then.

### Other alerts

- **Wrong authenticator codes**: when wrong codes for a machine reach Ghostship's limits, an alert
  says so: five in 15 minutes (changes refused for 15 minutes), and ten in a day (refused until
  someone runs `ghostship unlock` on the machine). If that wasn't you, check who has admin
  access.
- **A Co-Admin changing what a machine allows**: the Admin is told, like other Co-Admin changes to
  the Admin's things.

### While Bottleship is away

Ghostship keeps watching when it can't reach Bottleship (Bottleship stopped, the network down).
It notes each change once, merged: what, how bad at its worst, first and last seen, how many
times, and whether it is still so, at most 50 things, plus any updates that finished meanwhile.
When it gets through again it sends one summary, and Bottleship adds one entry to the activity
log ("While Media server couldn't reach Bottleship (3 hours 5 minutes, until 19:10 UTC): Disk
system reached 96 % full (critical), still so; sonarr kept restarting, 3 times") and one alert if
anything is still wrong or got critical. Ghostship keeps the summary until Bottleship says it
stored it, so a connection that drops at the wrong moment doesn't lose it.

With `hostwatch` allowed, host watch keeps looking too: every 5 minutes it compares the machine
with the last report Bottleship got, and notes a new listening port, a new container, a container
newly given the machine's own powers, a changed or new watched file, or a burst of failed SSH
logins. These go in the same summary (only to a Bottleship that knows host watch), and Bottleship's
own host watch judges everything again once it's back.

### When Bottleship itself is down

Bottleship can't send an alert while it is down itself. Two things help:

- **"The ship is down" page.** If Bottleship stops answering, Caddy shows visitors a small page
  that says so ("Send help (and snacks)") instead of an error. It needs nothing from Bottleship.
- **A machine that watches Bottleship.** The machine must allow `watch` (see below). On its
  page, choose **Watch Bottleship from this machine** (choosing another machine moves the job there). Then, on Settings,
  Alerts, tick **Bottleship itself stops answering** for the services that should hear
  about it (ntfy, Gotify or Discord; email needs Bottleship, so it isn't offered).
  - If that machine can't reach Bottleship for 5 minutes, and Bottleship's address doesn't answer
    either, its Ghostship sends "Bottleship isn't answering" once. When Bottleship is back, it
    sends "Bottleship is answering again".
  - To do this, the addresses of those services (including their tokens) are copied to that
    machine, in Ghostship's `/data` (readable by Ghostship only). Changing or removing a service
    updates the copy. It is removed when you stop watching from it, choose another machine, take
    `watch` off what it allows, or re-pair it, and after a week without reaching Bottleship (for a
    machine removed while it was off).
  - Ghostship writes those two alerts itself from the service's details (fixed paths and
    headers), so a Bottleship that was taken over could at most send those alerts somewhere else,
    nothing more.
  - A service under a sub-path (such as `https://example.com/gotify`) isn't offered to the
    watcher.
  - A watcher in the same house can't tell you the internet line itself is down: the alert
    services can't be reached either.

## Finding the devices on your network

Off unless the machine allows it. With `devices`, Ghostship reads the machine's neighbour table
(the devices it has talked to recently) every 10 minutes and sends it to Bottleship, which shows
them on **Settings → Network** with what your router reports. No packets are sent.

With `sweep` as well, once an hour Ghostship sends one empty packet to each address in **one home
subnet** you name, so the neighbour table fills with everything that's on. Only `10.x`,
`172.16–31.x` and `192.168.x` ranges, no wider than a `/22` (1,024 addresses), at most 50 a second.
Nothing in Bottleship can start a sweep, stop it or change its range: only these settings on the
machine. (`devices` can be ticked on the machine's page in Bottleship, with the authenticator code,
like any other word; `sweep` can't.) The sweep keeps its own hourly pace, whatever happens to the
connection.

Both need Ghostship on the host's network, so it sees the real neighbour table:

```yaml
    network_mode: host
    environment:
      GHOSTSHIP_ALLOW: "stats,temperatures,disks,devices,sweep"
      GHOSTSHIP_SUBNET: "192.168.1.0/24"
```

Ghostship still opens no port: the sweep sends from a short-lived socket and answers nothing.

**More than one subnet.** If you keep some devices on their own network (cameras, smart plugs or
guests on a VLAN), name up to four subnets, separated by commas:
`GHOSTSHIP_SUBNET: "192.168.1.0/24,192.168.20.0/24"`. Each follows the rules above, and none may
overlap another. The machine must be able to reach each one (an address on that VLAN, or a route
to it). The sweep, the names, the service check and waking a device all cover every subnet you
name; nothing else is ever swept.

### Names for what the sweep finds

After each sweep, Ghostship looks for names for the devices it found in that subnet (and only
those), and sends them to Bottleship with the device list:

- **Reverse names.** It asks the DNS servers in the machine's own `/etc/resolv.conf` (often your
  router or Pi-hole) for each device's name, one question at a time, at most 10 a second, waiting
  at most a second for each. Only servers at home addresses (or on the machine itself) are asked:
  if `resolv.conf` names a public server like `1.1.1.1`, no reverse names are asked for, so the
  questions never leave home.
- **Multicast DNS.** It sends **one** multicast DNS packet (to `224.0.0.251`, port 5353, which
  stays on your local network), asking each device for its own name, and listens for two seconds.
  It sends from a random port and never takes port 5353, so it can't get in the way of Avahi or
  anything else on the machine. A reply counts only if it comes from a device that was asked about
  and names that same device: one device can't name another.

Every reply is checked before it's used: at most 9,000 bytes, read by a well-known DNS library
(Hickory DNS), and a name must be a plain host name (letters, digits, hyphens and dots, at most
64 characters). Anything else is dropped. The names live in Ghostship's memory until the next
sweep; nothing is written to disk.

Names are sent only to a Bottleship that reads them: Ghostship's hello says it can send names
(`names`), and a Bottleship that knows them answers once per connection that it wants them.
Until then, and always with an older Bottleship, the device list goes without names, so the
two can be updated in either order.

## Intrusion alerts from Suricata

First turn on **Intrusion alerts** in **Settings → Optional features**; they are off until you do.
With it off, Bottleship keeps no alerts and does not ask Ghostship for them.

With `suricata` allowed, Ghostship reads the alerts of a Suricata container on the same machine,
through a read-only mount of its log folder, and Bottleship shows them on **Settings → Security**.
Ghostship gets no new rights for this: Suricata does the watching in a container of its own. An
older Bottleship that doesn't know the alerts just gets none (Ghostship waits for Bottleship to say
it knows them). See [SURICATA.md](SURICATA.md) and [SECURITY_ALERTS.md](SECURITY_ALERTS.md).

With `suricata` allowed, Ghostship also sends the machine's own addresses with its readings, so the
"open door" summary under a watchdog warning counts only alerts aimed at this machine, not its own
outgoing connections or, on a mirror port, other devices' traffic. That needs Ghostship on the
host's network (`network_mode: host`); otherwise it sees only the container's addresses.

## Host watch

With `hostwatch` in `GHOSTSHIP_ALLOW` (only the machine's own setting can turn it on or off;
Bottleship can't), Ghostship reads a few things about the machine every 5 minutes and Bottleship
warns, through the machine's warnings and your alerts, about:

| Warning | Read from |
|---|---|
| A new port listening on the machine | the machine's own list of listening TCP ports (Ghostship must be on the host's network, `network_mode: host`, to see it; otherwise this one is left out) |
| A new container, or an image from a new place, that Bottleship didn't start | the container list (an update to a newer version of an image already there isn't news) |
| A container given the container socket, privileged mode, rights about as strong (`SYS_ADMIN`, `SYS_MODULE`, `SYS_PTRACE`, `SYS_RAWIO`, `DAC_READ_SEARCH`, `BPF`, `PERFMON`), the machine's processes (`--pid=host`) or its system folders (`/`, `/run`, the engine's own folder) (all critical), or the machine's own network (a warning), or devices (a warning for a graphics card, sound or USB stick; critical for anything else, like a disk) | the container list, and one look at each new container's settings (only those few settings are kept) |
| A quadlet or compose file that changed, appeared or went | a fingerprint of each file in the folders named in `GHOSTSHIP_QUADLETS` and `GHOSTSHIP_COMPOSE` (never their contents) |
| More than 20 failed SSH login attempts in 5 minutes (over 200: critical) | a small file the machine's own timer writes (below) |

**What was there when you turn it on counts as known**, so the first look warns about nothing
new (only about containers with the socket or privileged mode, which are always worth a look).
So turn it on when you trust what is running. Turning it off and on again starts afresh.

Each warning on the machine's page has an **Expected** button (it asks you to confirm it's you).
Expected means "I know, don't warn me about this again": for a changed file, its new version
becomes the known one. A container with the socket, privileged mode, rights as strong, the machine's processes or
system folders, or devices can be marked expected only by the Admin, and only as it is: if it
later gains more rights, devices or folders, or runs another image, it is warned about again, and a Co-Admin's "expected" is told to the Admin. A port that closes, or a
container that goes, clears by itself. Host watch only reads: Ghostship gains no new action.

To watch compose files, mount their folder read-only and name it (at most four folders, each
read with one folder below it):

```sh
  -v /srv/compose:/compose/main:ro \
  -e GHOSTSHIP_COMPOSE=/compose/main \
```

### Failed SSH logins

Ghostship's container has no shell and can't read systemd's journal, and the old
`/var/log/btmp` list stays empty for failed key logins (checked on Debian 13). So a small timer on
the machine counts them from the journal every 5 minutes and writes only the count and up to five
addresses, never user names, to a file Ghostship reads. As root, once:

```sh
mkdir -p /var/lib/ghostship-ssh
cat > /usr/local/sbin/ghostship-ssh-count <<'SCRIPT'
#!/bin/sh
# Counts failed SSH logins in the last 5 minutes for Ghostship (Bottleship's host watch).
# One attempt is one connection (an address and its port), however many lines it logs; the
# address is taken only from the line's end ("... ADDRESS port N"), never from a user name.
set -eu
attempts=$(journalctl -u ssh.service -u sshd.service --since -5min -o cat 2>/dev/null \
  | grep -E 'Invalid user|Failed (password|publickey)|Connection closed by (authenticating|invalid) user|maximum authentication attempts exceeded' \
  | sed -nE 's/.* ([0-9a-fA-F:.]+) port ([0-9]+).*/\1 \2/p' | sort -u || true)
if [ -z "$attempts" ]; then failed=0; else failed=$(printf '%s\n' "$attempts" | wc -l); fi
sources=$(printf '%s\n' "$attempts" | awk 'NF==2 {print $1}' | sort | uniq -c | sort -rn | head -5 \
  | awk '{printf "%s\"%s\"", (NR>1?",":""), $2}')
tmp=$(mktemp /var/lib/ghostship-ssh/.count.XXXXXX)
printf '{"at":%s,"failed":%s,"sources":[%s]}\n' "$(date +%s)" "$failed" "$sources" > "$tmp"
chmod 644 "$tmp"
mv "$tmp" /var/lib/ghostship-ssh/count.json
SCRIPT
chmod 755 /usr/local/sbin/ghostship-ssh-count
cat > /etc/systemd/system/ghostship-ssh-count.service <<'UNIT'
[Unit]
Description=Count failed SSH logins for Ghostship
[Service]
Type=oneshot
ExecStart=/usr/local/sbin/ghostship-ssh-count
UNIT
cat > /etc/systemd/system/ghostship-ssh-count.timer <<'UNIT'
[Unit]
Description=Count failed SSH logins for Ghostship every 5 minutes
[Timer]
OnBootSec=1min
OnUnitActiveSec=5min
[Install]
WantedBy=timers.target
UNIT
systemctl daemon-reload && systemctl enable --now ghostship-ssh-count.timer
```

Then give Ghostship the folder read-only and the file's place:

```sh
  -v /var/lib/ghostship-ssh:/ssh:ro \
  -e GHOSTSHIP_SSH_FILE=/ssh/count.json \
```

Ghostship ignores the file if it is older than 15 minutes, bigger than 4 KB or not in this form.

### Storage pools and RAID

With `disks` allowed (it is by default), Ghostship also reads, as files and without running
anything, each **ZFS pool** (its state, from `/proc/spl/kstat/zfs`), each **btrfs filesystem** (its
data space, a missing device and the errors its devices counted, from `/sys/fs/btrfs`) and each
**Linux software RAID array** (from `/proc/mdstat`: an underscore in `[U_]` is a missing disk).
Mount `/proc` and `/sys` as the start command already does, and for ZFS and btrfs nothing else is
needed. They are listed under **Storage pools** on the machine's page. A pool that isn't healthy
raises a warning (degraded, btrfs errors, an inactive array) or a critical alert (ZFS faulted,
unavailable, suspended or removed). Hardware RAID cards need their maker's tool and are not read.

### Network checks from the machine

To tell "the app is down" from "Bottleship can't reach it", the machine can try things itself.
List them in `GHOSTSHIP_CHECKS`, on the machine, separated by `;`:

```sh
  -e 'GHOSTSHIP_CHECKS=Web=https://example.com/health;Database=tcp:db.local:5432;Lookup=dns:example.com' \
```

- `name=tcp:host:port` opens a connection and closes it; nothing is sent.
- `name=http://address` or `https://address` asks for the page (redirects aren't followed); any
  answer below 400 is good.
- `name=dns:host` looks the name up.

Each one is tried once a minute, with 5 seconds to answer, at most 16. The newest answers are on the
machine's page under **Network checks**, and a check that fails three times in a row raises a
warning (ten times, critical). Only the machine's own setting names a target: Bottleship can't add,
change or run a check, so no one can use it to make a machine reach into your network. A mistake in
the list stops Ghostship with a message saying which. Pings and certificate expiry aren't checked
yet.

### Drive health (SMART)

The machine's page can show each drive's health, like Scrutiny: whether the drive says it is
failing, its temperature, hours on, wear (NVMe), and sectors it moved or can't read. Bottleship
alerts you when a drive says it is failing, has a critical warning, or has sectors it can't read.
Reading SMART needs root, and Ghostship never runs as root, so a small timer on the machine reads
it every hour and writes one file Ghostship reads. Serial numbers are never kept. As root, once
(Debian or Ubuntu: `apt install smartmontools jq`):

```sh
mkdir -p /var/lib/ghostship-smart
cat > /usr/local/sbin/ghostship-smart <<'SCRIPT'
#!/bin/sh
# Reads every drive's SMART for Ghostship (Bottleship's drive health), as JSON.
set -eu
tmp=$(mktemp /var/lib/ghostship-smart/.drives.XXXXXX)
{
  printf '{"at":%s,"drives":[' "$(date +%s)"
  first=1
  for device in $(smartctl --scan -j | jq -r '.devices[].name'); do
    # -n standby leaves a sleeping drive asleep; its last answer is used instead.
    safe=$(echo "$device" | tr '/ ' '__')
    answer=$(smartctl -n standby -j -a "$device" | jq -c 'del(.serial_number, .wwn, .logical_unit_id)') || true
    if [ -n "$answer" ] && echo "$answer" | jq -e '.smart_status' >/dev/null 2>&1; then
      printf '%s' "$answer" > "/var/lib/ghostship-smart/last$safe.json"
    elif [ -f "/var/lib/ghostship-smart/last$safe.json" ]; then
      answer=$(cat "/var/lib/ghostship-smart/last$safe.json")
    else
      continue
    fi
    [ "$first" = 1 ] || printf ','
    printf '%s' "$answer"
    first=0
  done
  printf ']}\n'
} > "$tmp"
chmod 644 "$tmp"
mv "$tmp" /var/lib/ghostship-smart/drives.json
SCRIPT
chmod 755 /usr/local/sbin/ghostship-smart
cat > /etc/systemd/system/ghostship-smart.service <<'UNIT'
[Unit]
Description=Read drive health for Ghostship
[Service]
Type=oneshot
ExecStart=/usr/local/sbin/ghostship-smart
UNIT
cat > /etc/systemd/system/ghostship-smart.timer <<'UNIT'
[Unit]
Description=Read drive health for Ghostship every hour
[Timer]
OnBootSec=2min
OnUnitActiveSec=1h
[Install]
WantedBy=timers.target
UNIT
systemctl daemon-reload && systemctl enable --now ghostship-smart.timer
```

Then give Ghostship the folder read-only and the file's place, and add `drives` to
`GHOSTSHIP_ALLOW` (or tick it later on the machine's page):

```sh
  -v /var/lib/ghostship-smart:/smart:ro \
  -e GHOSTSHIP_DRIVES_FILE=/smart/drives.json \
```

Ghostship ignores the file if it is older than 3 hours, bigger than 1 MB or not in this form, and
keeps at most 32 drives. A drive behind a USB enclosure or a RAID card may say nothing;
`smartctl --scan` lists what it can reach.

**Sleeping drives** are left asleep: the timer asks with `-n standby`, and when a drive is in standby
it keeps the last answer it had for that drive (so a drive that sleeps all day still shows its last
health, but the timer never wakes it to look).

**eMMC** (the small flash storage on many boards) has no SMART. With `drives` allowed, Ghostship reads
its life used and its end-of-life warning from the kernel's own files, with no timer, and shows it
like an NVMe drive's wear. A warning or urgent end-of-life raises a critical alert. SD cards say
nothing about themselves and are not listed.

## Changing what a machine allows

### Every allow word

Each power is off until the machine allows it. The five marked **machine only** can be turned on
only in `GHOSTSHIP_ALLOW` on the machine itself: Bottleship can never add or remove them.

| Word | What it allows | Machine only |
|---|---|---|
| `stats` | Processor, memory, load and uptime readings (on by default) | |
| `temperatures` | Temperature readings (on by default) | |
| `disks` | Disk space for each disk mounted under `/disks` (on by default) | |
| `gpus` | Graphics cards: temperature, memory and use ([Graphics cards](#graphics-cards)) | |
| `drives` | Drive health from SMART ([Drive health](#drive-health-smart)) | |
| `containers` | The list of containers, pods, quadlets and compose projects (needs the container socket) | |
| `start` | Starting a stopped container from Bottleship | |
| `stop` | Stopping a container from Bottleship | |
| `restart` | Restarting a container from Bottleship | |
| `update` | Updating a container to a newer image ([Updating a container](#updating-a-container)) | |
| `logs` | Reading a container's logs, live, admins only ([Reading a container's logs](#reading-a-containers-logs)) | |
| `units` | The state of named system services: apps run straight on the machine ([System services](#system-services-apps-that-run-directly-on-the-machine)) | |
| `unit_control` | Starting, stopping and restarting those system services | **machine only** |
| `watch` | This machine may watch Bottleship and tell you when it stops answering ([When Bottleship itself is down](#when-bottleship-itself-is-down)) | |
| `devices` | Reading this machine's neighbour table, for the network map | |
| `sweep` | Looking for devices on chosen subnets, and their names ([Finding the devices on your network](#finding-the-devices-on-your-network)) | **machine only** |
| `services` | The service check: which common ports answer on devices already found | **machine only** |
| `wake` | Waking a device with Wake-on-LAN | |
| `hostwatch` | Host watch: new listening ports, risky containers, changed compose and quadlet files, failed SSH logins ([Host watch](#host-watch)) | **machine only** |
| `suricata` | Reading Suricata's intrusion alerts ([Intrusion alerts from Suricata](#intrusion-alerts-from-suricata)) | **machine only** |


The list starts as `GHOSTSHIP_ALLOW` (it knows `stats`, `temperatures`, `disks`, `gpus`, `drives`, `containers`,
`start`, `stop`, `restart`, `logs`, `update`, `watch`, `devices`, `sweep`, `hostwatch`,
`suricata`, `services`, `wake`, `units` and `unit_control`; see [SECURITY_ALERTS.md](SECURITY_ALERTS.md) for `suricata`, and
[the network map guide](NETWORK.md#which-devices-answer-and-waking-one) for the service check and
waking devices). `sweep`, `hostwatch`, `suricata`, `services` and `unit_control` are set only by `GHOSTSHIP_ALLOW`
on the machine. To change the rest from Bottleship, go to the machine's page, **What
this machine allows**, tick what you want, and give the **6-digit code from the authenticator
app** you scanned when pairing. Ghostship checks the code itself; a right one lets Bottleship
change the list for 15 minutes. Five wrong codes lock it for 15 minutes.

Without the phone, on the machine:

```sh
docker exec ghostship ghostship unlock        # open changes for 15 minutes
docker exec ghostship ghostship allow reset   # back to GHOSTSHIP_ALLOW
```

The changed list is kept in Ghostship's `/data`, so it survives restarts.

## History

Bottleship keeps every reading for 7 days, and a daily summary (averages and highs) for 90 days,
for the graphs. Only admins see them.

## A server health tile on a dashboard

On a dashboard's page, **Add a tile**, choose **Server health** and pick the machine. The tile
shows what that machine's Ghostship last reported: its warnings first, then the processor,
memory, each disk (fullest first) and the temperatures, as many lines as the tile's height has
room for. It updates by itself every 30 seconds while the dashboard is open.

- **It starts admins only.** A machine's health says a lot about your setup. To show it to more
  people, change "Who can see this tile" on the tile. Anyone who can't see the tile sees nothing
  of the machine, on the page or anywhere else.
- **Which warnings it shows:** a disk filling up and running hot, always. A container in
  trouble ("keeps restarting") names what runs on the machine, so it shows only on an
  admins-only tile. The watchdog's findings (an app that can be opened around the gate) never
  show on a tile: they stay on the machine's page.
- **A Co-Admin can't change who sees the Admin's machine.** Bottleship remembers which admin
  added each machine; machines added before it did, or whose admin is gone, count as the
  Admin's. A Co-Admin can put such a machine on an admins-only tile, and can save a wider tile
  the Admin made exactly as it is (to rename it, say) or make it admins only. Any other change to
  who sees it, pointing it at another of the Admin's machines, or changing who sees its
  dashboard, is refused. This doesn't cover people: a Co-Admin who moves someone into a group or
  up a rank can let them see a tile that is for that group or rank.
- **When a machine goes quiet** (nothing for 3 minutes), the tile says "Not heard from since"
  with the time and stops showing numbers, as they are no longer "now". If the machine is
  connected but its last reading is old, it says "No new readings since". A machine still
  waiting for its pairing code says so, and a removed machine's tile says it was removed, until
  you choose another machine or delete the tile.

## Removing a machine

On the machine's page, **Remove** (confirm it's you): Bottleship forgets it and its history and
tells Ghostship to forget Bottleship's keys. Then stop the container on that machine. On the
machine, `docker exec ghostship ghostship unpair` forgets the keys from that side.

## Other commands

`docker exec ghostship ghostship status` says whether it is paired and what it may do.

`docker exec ghostship ghostship healthcheck` says whether it is running and, once paired, in
touch with Bottleship, and exits with an error if not. It is what the container's health line
runs, so `docker ps` and `podman ps` show **unhealthy** when something is wrong. Ghostship opens
no port, so it writes a small heartbeat file in its own data folder every ten seconds (times and
yes or no only, no keys) and the check reads that:

- not written for a minute (the program stopped, hung, or can't write its data folder):
  **unhealthy**;
- not paired yet: **healthy**, since it is waiting for the code (`status` says it isn't paired);
- paired and connected: **healthy**;
- paired but not connected: healthy for three minutes (it tries again from one second up to a
  minute, and Bottleship may be starting), **unhealthy** after that.

## Package updates and an outside heartbeat

Two small extras, both set on the machine itself (Bottleship can't turn either on):

- **Waiting package updates.** Ghostship never runs the package manager. A small timer on the machine
  writes `{"at": <seconds>, "count": 12, "security": 3}` to a file once a day (on Debian or
  Ubuntu, `apt-get -s upgrade` lists what would be installed), you mount its folder read-only
  and set `GHOSTSHIP_UPDATES_FILE=/updates/updates.json`. The machine's page then shows "12
  waiting, 3 of them security updates". Nothing alerts on it. A file older than three days is
  ignored.
- **A heartbeat for an outside monitor.** Set `GHOSTSHIP_HEARTBEAT` to the ping address a
  monitoring service gives you (like a Healthchecks.io ping address). Ghostship asks it every five
  minutes, so the service tells you if this machine stops, even when Bottleship is the thing that
  is down. Only the machine's own setting names the address.
