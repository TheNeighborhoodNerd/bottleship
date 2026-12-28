# Ghostship: Bottleship's companion on each machine

Ghostship is a small, optional container you run on each machine Bottleship should look after.
It reports the machine's readings (CPU, memory, disks, temperatures) and its containers. Later
parts of step 44 add container care (start, stop, restart, update), logs and a watchdog, each
only if that machine's own settings allow it.

What Ghostship is for, how it stays safe, and what's planned, in one place:
[ghostship/README.md](../ghostship/README.md). This page is the how-to.

**Without Ghostship, Bottleship works as before**, and its Machines and Containers pages stay
out of the menus until a machine is paired. Settings → Host settings is where you pair one; until
then it shows a "Manage your machines and containers" card that says what pairing brings. So
Ghostship is recommended on the machine that runs Bottleship, at least.

What shows, and when:

- **Hosts** (the menu item, dashboard items about hosts): once any host has paired.
  A machine that is only added (its code not used yet) does not count; one that is offline still
  does, so nothing disappears while a machine restarts.
- **Containers** (Settings → Container settings, its page and the board's Containers item): once a
  paired machine allows `containers`.
- **Security** (the menu item): with the Security feature on and a paired machine allowing
  `suricata`.
- Opening one of these pages from an old bookmark before then shows a short page saying how to
  pair, not "not found". Members never get these pages.
- Removing the last paired machine hides them again. Nothing is deleted: alert history, notes
  and settings stay for when a machine is paired again.
- A machine whose Ghostship is older than Bottleship says, on its page in Settings → Host settings,
  "Update Ghostship on this host to use ..." for each thing it allows but can't do yet (host
  watch, the service check, wake on LAN, Suricata alerts, system services).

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
- **Be aware:** if you give Ghostship the container socket (for the container list and container
  care), or with Podman systemd's bus, it can in effect do anything on that machine (with Podman in
  your own account: anything that account can). That is why the safety above matters. The files and
  the command Bottleship shows have them even when you allow only readings, so that you can turn
  containers on later with a code. If you only want readings,
  [leave those lines out](#only-readings).

## Adding a machine

On the machine that runs Bottleship, the [setup command](CADDY.md#the-quick-way-one-command) can do
it all. For other machines, or by hand:

1. In Bottleship, go to **Settings → Host settings**, give the machine a name, and check the address
   Ghostship should use to reach Bottleship (like `http://192.168.1.10:8585`, or your
   `https://` address if it goes through Caddy). Bottleship asks you to confirm it's you.
2. Bottleship shows how to start Ghostship (a quadlet file for Podman first, then a `docker run`
   command). The pairing code is already in it (`GHOSTSHIP_PAIR_CODE`). On that machine, start it.
   Ghostship pairs itself on its first start (#444). The code works once, for 10 minutes. After
   that the line does nothing: a restart never pairs again.

Within a minute the machine shows as **Connected** in Settings → Host settings, with its readings.
Open its page and check that the host name is your machine's, so you know nobody else used the
code first.

If it didn't pair, Ghostship's log says why (`podman logs ghostship`) and it keeps running
unpaired, without calling Bottleship again. (Only when it can't write in its data folder does it stop,
and its service starts it again: with Podman 4.9 that happens once, on a new host.) Pair it by hand within the 10 minutes, or make a new
code:

```sh
podman exec ghostship ghostship pair XXXX-XXXX-XXXX-XXXX    # or: docker exec ...
```

Then check that Ghostship's account can open the container socket (only with `containers`
allowed): `podman exec ghostship ghostship status` (rootful Podman: `sudo podman exec ...`; Docker:
`docker exec ...`). It prints `Container socket ...: Ghostship's account can open it.`, or, when it
can't, the reason and what it found: the socket path, Ghostship's account and groups, and the socket
file's owner, group and mode. It exits with an error then, so a script can test it. The same facts
show on the host's page in Settings → Host settings.

On a machine others can log in to, give the code on standard input instead, so it is in no list of
running programs: `echo XXXX-XXXX-XXXX-XXXX | podman exec -i ghostship ghostship pair -`. The setup
script does this.

**Letting Bottleship change what the machine allows** (later, and only if you want it): run
`ghostship qr` on the machine once (`podman exec -it ghostship ghostship qr`) and scan the QR
code with the authenticator app you use for two-factor. Bottleship then asks for its 6-digit code
before it changes what the machine allows. The secret is made on the machine and stays there.
This is a second, separate entry in that app: the host's own Ghostship code, not the code you sign in to
Bottleship with. It is separate so that someone who breaks into Bottleship can't give themselves more
power over the host. **The two codes**, linked from the host's page, explains both.
Until it has been shown, Bottleship's codes are refused (and don't count as wrong), but
`ghostship unlock` on the machine still works. Readings never need it.

**With a passkey instead of codes** (Bottleship online, with a passkey on your account): one
passkey serves every host. The host is given the passkey's **public** half on its own side, either
in the start command (`GHOSTSHIP_PASSKEY=pk1:…`: tick it under "Add a host"; it starts unticked) or later:

```
docker exec ghostship ghostship passkey add pk1:your-domain:es256:…
```

The host's page then offers **Approve with passkey and save**. The host checks the signature
itself: it is good for that host, that list, once. Bottleship only passes it on, so it can't swap
the key. The host holds nothing secret.

**A passkey is weaker than a code against a taken-over Bottleship.** Your browser doesn't show what
a passkey signs. A taken-over Bottleship could hand it the host's challenge during what looks like
an ordinary passkey sign-in, and signing in as usual would then approve a new allow list, with no
approval page shown. A code has to be typed, so it can't be taken that way without you noticing.
If that matters to you, leave the passkey off the host and use codes. Either way, the words only a
host can set, and the ones only its code can, stay out of reach: an approval never turns them on or off.

`ghostship passkey list` shows the keys; `ghostship passkey forget`
removes the added ones (take any in `GHOSTSHIP_PASSKEY` out of the command). Codes keep working,
and a Bottleship for the home network only uses them. After changing Bottleship's domain, add the
new line.

**On a NAS?** [Unraid](UNRAID.md) and [TrueNAS SCALE](TRUENAS.md) have their own guides (their
disks and Docker sockets differ). **Worried about the whole machine going down?** See
[When a whole machine is down](TAKEOVER.md).

## Adding several machines through Portainer

If Portainer already reaches your machines, it can start Ghostship on all of them:

1. In Portainer: your name, **My account**, **Access tokens**. Make one as an administrator.
2. In Bottleship: **Settings → Host settings → Several, through Portainer**. Give Portainer's address and the
   token. If Portainer has a certificate of its own (as installed, it does), Bottleship shows its
   fingerprint first, and sends the token only after you say it is yours.
3. Tick the hosts, choose what Bottleship may do on them, and check Bottleship's address as those hosts
   reach it.
4. Afterwards, remove the token in Portainer.

**What happens on each host.** Portainer downloads Ghostship and a small helper (`busybox`, one exact
version). The helper runs once, with no network and no privileges, to read the list of disks and the
container socket's group from the host's `/` (read-only); then it is removed. Then Ghostship starts with
the same limits as the start command above, each disk read-only under `/disks`, and pairs itself.

**Each of these hosts gives Ghostship the container socket**, with Docker and with Podman, whatever you
choose in step 3. For a host that should only give readings, add it under **One host** instead and
[leave those lines out](#only-readings).

**The token can control every host in Portainer.** Bottleship holds it in memory only: until you press
Add or 15 minutes pass, and then while the hosts are being added. It is never saved or logged. With an
`http://` address it crosses your network unencrypted, so prefer `https://`.

**If it fails on a host**, the page says why, and Ghostship's container, its new volume and the host's
entry in Bottleship are taken away again. A container named `ghostship` that was already there is never
touched.

What it doesn't do:

- **Rootless Podman or Docker**: add those one by one.
- **Drive health** (`drives`) and anything else that needs a file, a user or a rule on the host: each
  host's page shows how.
- **Podman and restarts.** Podman starts such a container again after the machine restarts only when its
  own service for that is on. When it isn't, the last page says so, with the one command:
  `sudo systemctl enable podman-restart.service`.
- Portainer's edge agents are asked the same way, but this hasn't been tried with them.

## What the start command mounts

| Line | Why |
|---|---|
| `--read-only --cap-drop ALL --security-opt no-new-privileges:true` | Locks the container down |
| `-v /var/run/docker.sock:…` and `--group-add …` | The container list (needs `containers` in `GHOSTSHIP_ALLOW`). [Leave out for readings only](#only-readings) |
| `$(for f in machine-id os-release passwd; …)` | The system disk's space and what the machine is. Three files stand for the disk, read-only: `/etc/machine-id`, `/etc/os-release` and `/etc/passwd`, each only if the machine has it. A quadlet file has a line for each |
| `--mount type=bind,src=/mnt/films,dst=/disks/films,readonly,bind-recursive=disabled` | One line like this for each other disk: its folder, and a name of your choice under `/disks`. In a quadlet file: `Mount=type=bind,src=/mnt/films,dst=/disks/films,ro=true,bind-nonrecursive=true,bind-propagation=private`. Ghostship doesn't start without that folder, so leave out what is plugged in now and then. The [setup command](INSTALL.md) finds the disks and offers to add these lines (with `--yes`, only if you add `--disks`) |
| `-v ghostship-data:/data` | Its keys (readable by Ghostship only) |
| `-e GHOSTSHIP_NAME="$(uname -n)"` | The machine's own name, which a container can't see by itself |

**Podman hosts set up before 0.0.6 need a new file once.** The older one gives Ghostship more of the
host than it needs; the new one leaves that part out. The container socket is still in it, for the
container list ([only readings](#only-readings) says how to do without). In this order: update Ghostship, then open the host's page, which now says so and
shows the new file with the commands, with a line for each disk it showed until now. Bottleship
doesn't change the file by itself. A Podman host added through Portainer before 0.0.6 was finished has
no file yet: put the one its page shows in place, with a line for each disk, and it takes over.

With Podman in your own account, a disk that gets something mounted inside its folder later stops
Ghostship from starting after the host's next restart (`journalctl --user -u ghostship` says ``mount `/mnt/films` to
`disks/films`: Invalid argument``): delete that disk's `Mount=` line from
`~/.config/containers/systemd/ghostship.container`, then run `systemctl --user daemon-reload`,
`systemctl --user reset-failed ghostship` and `systemctl --user start ghostship`.

**Docker hosts set up before 0.0.6 need a new command once too.** The new one gives Ghostship three files
of the system disk instead of the whole disk; the host's page shows the same disks and details as
before. In this order: update Ghostship, then open the host's page, which now says so and shows the new
command. Your other disks aren't in it: Bottleship knows their names, not their folders. The page has a
command that lists what Ghostship is given now, its address for Bottleship too, so you can write those
lines again before you run the new one. Until then the old command keeps working.

`GHOSTSHIP_ALLOW` is a list of words, one for each thing the machine allows (default:
`stats,temperatures,disks`). [All the words](#every-allow-word) are in one table below. An unknown
word stops Ghostship with a message, so a typo never allows more or less than you meant. Podman
works through its Docker-compatible socket.

### Only readings

For a host that only gives readings, leave out these lines before you start Ghostship:

| How it runs | Leave out |
|---|---|
| Podman as root | Every line with `podman.socket`, `/run/podman`, `system_bus_socket`, `/quadlets`, `journal`, `suricata`, `apparmor` or `_GROUP` |
| Podman in your own account | Every line with `/run/podman`, `/run/user-bus`, `/quadlets`, `journal`, `suricata` or `keep-groups` |
| Docker | Every line with `docker.sock`, `journal`, `suricata` or `system_bus_socket` |

If `GHOSTSHIP_ALLOW` has `containers` in it, take that word out too. To see containers later, put the
whole file in place again: with the lines left out, a code alone can't turn containers on. The
[setup command](CADDY.md#the-quick-way-one-command) leaves the lines out by itself with
`--ghostship readings`.

### What only looks

The files and commands Bottleship shows, and hosts added through Portainer, also have these lines, so
that the machine's code can turn on what [only looks](#every-allow-word) with no new file. **They are there
from the start, before you turn anything on.** The words decide what Ghostship reads and sends.

| Line | For |
|---|---|
| `/var/log/journal`, read-only, and its group | `system_logs` |
| `/run/dbus/system_bus_socket`, with Docker and with Podman as root | `disks_read`, `network_read`, `accounts_read`; with `podman run` as root, `update_ghostship` asks whether `podman-restart.service` is on |
| `/srv/suricata/log`, read-only, its group, and `GHOSTSHIP_SURICATA_EVE` | `suricata` |

Three things aren't there until you tick a word that needs them under **Set on the host only** and put
the finished file in place:

- **The machine's own network** (`--network host`, and `GHOSTSHIP_SUBNET`), for `sweep`, `services`,
  `identify` and `hostwatch`. It opens more than it shows: with it Ghostship can also reach programs that listen only on the machine
  itself. `suricata` works without it, but then doesn't know which addresses are the machine's own.
- **The system bus** with Podman in your own account, and on Podman hosts added through Portainer, for
  `disks_read`, `network_read` and `accounts_read`. There it can do more than look.
- **lldpd's socket** and its group, for `lldp`, and **libvirt's read-only socket**, for `vms`. Both are
  gone after a restart until lldpd or libvirt makes them again, so have those start by themselves with
  the machine. If a socket is missing when Ghostship starts, Podman doesn't start Ghostship, and Docker
  makes a folder in the socket's place. lldpd can't start until you remove that folder
  (`sudo rmdir /run/lldpd.socket`).

A line for something the machine doesn't have is left out: the Docker command looks by itself, and the
commands after a Podman file take it out before Ghostship starts. If you install Suricata,
lldpd or libvirt later, or remove one, put the file in place again. `snmp` always needs a line of your own
(`GHOSTSHIP_SNMP`), because it holds your switch's community, which never goes through Bottleship. With
Podman in your own account, Ghostship reads only what your account can: for `system_logs`, `lldp` and
`suricata` your account may have to join a group first, and the machine's page has the command.
Podman passes such a group on only when it runs containers with `crun`, its usual helper
(`podman info --format '{{.Host.OCIRuntime.Name}}'` says which); on a machine with only `runc`, install
`crun` and start Ghostship again.
To give a machine less, delete the lines you don't want: those words then can't be turned on from
Bottleship. A machine added through Portainer has no file to take lines out of: it always gets the ones
in the table, for what it has.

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

Everything Bottleship can do with containers, and how it compares with Portainer, is in
[CONTAINERS.md](CONTAINERS.md).

On a machine's page, each container has **Start**, **Stop** or **Restart** buttons, but only for
what that machine allows. Ghostship decides, not Bottleship: it checks the machine's own list
before every action and answers done or refused (and why). If it doesn't answer within 30
seconds, the page says so; it never claims something happened that it can't confirm. Every
action goes in Activity.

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
   stops the container and keeps it aside, and makes it again on the new image with its
   environment, ports, volumes and their data, networks and aliases, restart policy, user and
   labels (so compose still recognises it). What the old image set by default (its command,
   its version) comes from the new image instead. No compose files are read;
4. watches the new one for 2 minutes. One whose health check is still starting then gets the time
   that check asks for (its start period, then its retries), up to 10 minutes. If it stops,
   restarts, fails its health check, or isn't healthy by the end, it is removed and **the old
   container is put back** as it was, and an alert "App update put back" goes out;
5. otherwise removes the old container. The old image is kept, and volumes are never removed.

One update runs at a time per machine, and while a container is being updated every other action
on it waits. The button opens a page that shows [how far it is](#watching-an-update); the outcome
also goes in Activity. If something goes wrong that can't be put back, the alert
"App update went wrong" says to check it by hand.

If Bottleship loses the connection while an update runs, the update still finishes, but its
outcome only shows in Ghostship's own log (`docker logs ghostship`) until warnings kept while
Bottleship is away arrive (step 44e). If Ghostship itself stops halfway, it puts the old container
back when it starts again.

### Watching an update

**Update**, **Recreate**, a stack's **Deploy** (also the editor's "save and deploy") and **With
selected, Update** each open a page with a block for every container. The one being worked on opens by itself: a square for every part of
the image, a bar for each part being downloaded (with its size, and a speed and time left worked
out from the bytes reported), and the steps (download, stopping, making new, starting, stays
up, and putting back when it comes to that). **Show details** has each part in the engine's
words and Ghostship's message, and stays after a failure.

- Only what the engine says is shown. **Docker** names every part at once and says the bytes,
  also while unpacking. **Podman** names a part when it gets to it, says bytes about once a
  second (nothing for a part done within one) and doesn't say when it unpacks.
- For a **compose** stack, compose's output says the parts.
- A **quadlet** container's update downloads the new image first, so its parts show. So does a
  quadlet stack's Deploy (and Undo), for each image the host doesn't have yet (up to 10 minutes,
  before the units start, so systemd's limit on a start doesn't cut a long download off; other
  changes on that host don't wait for it, unless two are downloading at once). A **Stop** sent
  during the download is done, but the deploy asked before it then starts the stack again: stop
  it once more when the deploy has finished. Podman downloads the rest itself as a unit starts,
  saying nothing, so only the step shows: an `.image` or `.build` unit, a name without its
  registry or with a variable, a unit with `Pull=` other than `missing`, with its own pull or
  platform arguments or with a condition, and a stack with drop-ins.
- The page keeps the newest state, so reloading it or opening it later (for an hour) shows where
  things are. It moves by itself; **Pause** stops that. Without JavaScript, reload it.
- A machine needs a Ghostship of this version or newer; until then its block says to update it.
- Bottleship keeps this in memory only. Ghostship sends at most about one message a second for
  an update, and never waits for Bottleship: a slow link can't slow an update down.

## Updating Ghostship

With **update_ghostship** allowed, a host's page has an **Update Ghostship** button. It asks you to
confirm it's you. Bottleship only says "now": it can't choose an image, a tag or a setting.

1. Ghostship starts a short-lived helper from its own image, named `ghostship-update`. The helper
   has the data folder, the engine's socket and, for a quadlet, systemd's bus; no network and no
   capabilities.
2. The helper downloads the newest image for the tag your file or command already names. It changes
   nothing if the download fails, if that image is older than what runs or has no version label, if
   it is newer than Bottleship (update Bottleship first), or if it is the one that was put back last.
3. It stops Ghostship, copies its keys inside the data folder, starts the new one and waits up to
   5 minutes for it to reach Bottleship.
4. If it doesn't, the helper puts the old version back, and keeps trying for some minutes if
   something is in the way, such as a full disk or an engine that is restarting. Changes are then
   locked, and 6-digit codes used up to that moment stay refused. What you take away meanwhile
   (`ghostship unpair`, `ghostship allow reset`, `ghostship passkey forget`, or removing the host in
   Bottleship) stays taken away.

The button is refused while something else on the host is being changed, and while the update runs
Ghostship takes no other action. A host keeps one earlier Ghostship image, under
`ghostship:previous`. The next update may be 10 minutes later.

**On the page:** each step shows as it happens (download, restart, come back, done). Bottleship keeps how
it went for 30 days, so you can reload the page, open it later or restart Bottleship.
Activity has who asked and how it ended. Where a person is needed, the page has the commands to run on
the host.

**Several hosts:** when hosts have an older Ghostship than Bottleship, the Hosts page has one button for
all that allow it. They go one at a time, and it stops at the first one that fails; the rest say **Not
started**. One press takes up to 50 hosts.

**Turning it on:** hosts you pair from now on with **Look after my containers** have it. A host that was
already paired stays as it is until you type **its own Ghostship code** in the box on its page, or add the
word to `GHOSTSHIP_ALLOW` on the host. A passkey can't turn it on. **The first time is by hand**, because
the Ghostship that runs there now doesn't have this yet; the host's page has the commands. Don't add
`update_ghostship` to `GHOSTSHIP_ALLOW` before that: an older Ghostship doesn't start with a word it
doesn't know.

**If Ghostship stays down** after the power went out in the first seconds of a new version that can't
start: the file's tag still names that version. Find the earlier image in `podman images`, give it
the name in Ghostship's `Image=` line with `podman tag <its id> <that name>`, and restart
`ghostship.service`.

**With `podman run` as root**, Ghostship asks systemd over the system bus whether
`podman-restart.service` is on. The command needs the line for that bus (on Ubuntu with
`--security-opt apparmor=unconfined`), and the host an account with Ghostship's number, because the bus
hangs up on one it doesn't know. The account has no rights and no way to sign in:

```sh
getent passwd 65532 >/dev/null || sudo useradd --system --uid 65532 --no-create-home --shell /usr/sbin/nologin ghostship-container
```

**With `podman run`, if Ghostship stays down** after a power cut during an update, the old one may
still be set aside. **Only if `podman ps -a` lists `ghostship-ghostship-old`**, put it back:

```sh
podman rm --force ghostship
podman rename ghostship-ghostship-old ghostship
podman start ghostship
podman update --restart=always ghostship
```

If an update has worked since, that container is an old one and these steps would bring back an
older version: remove it instead (`podman rm ghostship-ghostship-old`).

**Where the button isn't offered:** a version or digest in the file or command (change that line on
the host); an image built or loaded on the host; the label `update=off`; `Pull=always` or `newer`;
a registry on the host itself; with Docker or `podman run`, a container of yours, or a running one,
under Ghostship's name with `-ghostship-old` added; no engine socket; a quadlet without systemd's bus; `podman run`
without `systemctl enable podman-restart.service` (a restart midway would leave nothing running; with
Podman in your own account it is `systemctl --user enable` with `loginctl enable-linger`, and Ghostship also needs
`GHOSTSHIP_SYSTEMD` with that account's bus, as the quadlet file has it), or
on a Podman older than 5.1 (it can't change a container's restart policy); a user namespace other
than keep-id mapped by hand.

A registry login given only in `GHOSTSHIP_REGISTRY_AUTH` isn't passed to the update's helper. Versions
are compared by their numbers only (0.0.7 and 0.0.7-nightly count as the same against Bottleship's).

**With `AutoUpdate=registry`:** after a put-back, Podman's own timer may fetch the same version
again, and it undoes only a failed start, not a lost connection. To stop that until a newer one is
out, take `AutoUpdate=registry` out of Ghostship's file, then `systemctl daemon-reload`.

**What this adds:** whoever controls Bottleship can choose *when* a host that allows this runs the
registry's current image for its tag, and by not answering can have every update put back. Images
aren't signed.

## Quadlets (Podman run by systemd)

Containers that systemd runs from a quadlet `.container` file are started, stopped, restarted and
updated through systemd, never directly (systemd would fight it). Ghostship checks the unit really
is the quadlet for that container before acting, so a container can't point it at another
service. An update downloads the new image under the same tag and restarts the unit; if the new
version fails, the tag goes back to the old image and the unit is restarted again.

For **rootful Podman** (quadlets in `/etc/containers/systemd/`), Settings → Host settings shows the quadlet
file to use, and the host needs nothing else: no user, no change to Podman's socket, no rule. Put it in
`/etc/containers/systemd/ghostship.container`, then
`systemctl daemon-reload && systemctl start ghostship` as root. What it does, and why:

- `User=0:0` with `DropCapability=ALL` and `NoNewPrivileges=true`: Podman's socket belongs to root
  alone, so Ghostship runs as root with every capability taken away. Whoever can open that socket can do
  anything on the machine, whatever user they are, so a separate user would hold nothing back. systemd
  lets root restart quadlet services without a rule; Ghostship's own check, above, still applies.
- `Wants=podman.socket`: starting Ghostship turns Podman's socket on.
- `Volume=/run/dbus/system_bus_socket:…` and `GHOSTSHIP_SYSTEMD`: systemd's bus, to restart containers
  that run from a quadlet file. As root this too can do anything on the machine.
- `Volume=…:/data:U`: Podman gives the data folder to Ghostship's user, so there is no `chown`.
- `SecurityLabelDisable=true`: for SELinux, as for rootless Podman below.
- `PodmanArgs=--security-opt=apparmor=unconfined`: for AppArmor, see
  [AppArmor](#apparmor-ubuntu-and-the-system-bus) below.

Tried on Podman 5.4 (Debian 13, 2026-12-22): pairing, the container list and leave to restart a
service. Not yet tried with SELinux.

### AppArmor (Ubuntu) and the system bus

Ubuntu's system bus refuses a program that AppArmor confines, and Docker and root Podman confine
every container unless told not to. `SecurityLabelDisable=true` doesn't change that: it is for
SELinux. Without one more line, a Ghostship given the bus can't start, stop, restart or update
quadlet containers, and with Docker it can't read disks, network settings or accounts. The files
and commands Bottleship shows have the line. A host set up before needs only this added, and
its page in Bottleship says so:

- **Root Podman:** in `/etc/containers/systemd/ghostship.container`, under `NoNewPrivileges=true`:

  ```ini
  PodmanArgs=--security-opt=apparmor=unconfined
  ```

  Then `systemctl daemon-reload && systemctl restart ghostship`.

- **Docker:** make the container again with `--security-opt apparmor=unconfined`, or in compose
  add `- apparmor=unconfined` under `security_opt:` and run `docker compose up -d`.

**What it takes away:** AppArmor no longer limits Ghostship at all, not only on the bus. Ghostship
holds the container socket there, which already amounts to root on the machine. Everything else in
its file stays: no capabilities, a read-only filesystem, no new privileges. Rootless Podman isn't
affected and needs nothing. Fedora has no AppArmor, so there the line does nothing. Debian 13 does
have AppArmor, and it confines containers, but its bus doesn't ask it: there the line takes that
protection off Ghostship and gains nothing, so leave it out.

**To leave it out** and keep AppArmor's limits: take the `PodmanArgs` line out of the file, or
`--security-opt apparmor=unconfined` out of the command or compose file, and restart Ghostship. On
Ubuntu it then can't start, stop, restart or update quadlet containers, and with Docker it can't
read disks, network settings or accounts; everything else works, and its page says it is blocked.
A new file or command from Bottleship has the line again, so take it out there too.

### A user of its own (rootful Podman, only for some words)

Ghostship refuses to run as root with `unit_control`, `stack_write` (quadlet stacks), `disks_change`,
`network_change` or `accounts_change`: polkit's rules are what limit those, and polkit never checks root.
If you tick one under "Add a host", the page shows these steps too. They also suit you if you want
systemd itself to limit Ghostship to quadlet services. Once, as root:

```sh
# A user of its own for Ghostship (not 65532, which many images use), allowed Podman's socket
# and the folder it is in (Podman makes /run/podman root-only at every boot).
mkdir -p /etc/containers/systemd
getent group ghostship >/dev/null || groupadd --system --gid 61500 ghostship
getent passwd ghostship >/dev/null || useradd --system --uid 61500 --gid 61500 --no-create-home --shell /usr/sbin/nologin ghostship
mkdir -p /etc/systemd/system/podman.socket.d
printf '[Socket]\nSocketGroup=ghostship\nExecStartPost=/usr/bin/chgrp ghostship /run/podman\nExecStartPost=/usr/bin/chmod 0750 /run/podman\n' > /etc/systemd/system/podman.socket.d/ghostship.conf
systemctl daemon-reload && systemctl enable --now podman.socket && systemctl restart podman.socket

# Allow that user to start, stop and restart quadlet services (and clear a failed one), nothing else.
mkdir -p /etc/polkit-1/rules.d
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

Then start Ghostship with Podman's socket and systemd's bus, as that user (in the quadlet file,
`User=` with its two numbers):

```sh
podman run -d --name ghostship --read-only --cap-drop ALL --security-opt no-new-privileges \
  --user "$(id -u ghostship):$(id -g ghostship)" \
  -v /run/podman:/run/podman -e GHOSTSHIP_SOCKET=/run/podman/podman.sock \
  -v /run/dbus/system_bus_socket:/run/dbus/system_bus_socket \
  -e GHOSTSHIP_SYSTEMD=unix:path=/run/dbus/system_bus_socket \
  --security-opt apparmor=unconfined \
  -v ghostship-data:/data:U \
  … (the rest of the snippet Bottleship shows)
```

**Docker on the same host?** Its firewall can stop root Podman's containers reaching the network.
Ghostship's log then says it couldn't reach Bottleship, though the host itself can. Once, as root,
let Podman's network through (these two rules last until the next restart of the host):

```sh
iptables -I DOCKER-USER -i podman0 -j ACCEPT
iptables -I DOCKER-USER -o podman0 -m conntrack --ctstate RELATED,ESTABLISHED -j ACCEPT
```

**Already set up before this?** Older quadlet files mounted Podman's single socket file, which a restart of `podman.socket` leaves behind (Ghostship then showed no containers until it was restarted). In `ghostship.container`, replace the `Volume=…/podman.sock:/var/run/docker.sock` line with `Volume=%t/podman:/run/podman` (rootful: `Volume=/run/podman:/run/podman`) and add `Environment=GHOSTSHIP_SOCKET=/run/podman/podman.sock`; for rootful Podman also put the two `ExecStartPost` lines above into the socket's drop-in, then run `daemon-reload`, restart `podman.socket` and Ghostship. Without the words above, `User=0:0` and `:U` on the `/data` line do instead of the drop-in. Docker keeps its single file: its socket is in `/run` itself.

For a quadlet to be updated, its `.container` file says so with `AutoUpdate=registry` (Podman
can't confirm where an image came from, so the container must say it comes from its registry).
Quadlets with `Pull=always` or `Pull=newer` aren't updated by Ghostship (they would download the
new image again after a put-back); Podman's own `podman auto-update` suits them.

For **rootless Podman** (Bottleship's own install guide uses it), Settings → Host settings shows the
quadlet file to use: put it in `~/.config/containers/systemd/ghostship.container` (make the folder
first on a new account), switch on D-Bus and Podman's socket for the account once
(`systemctl --user start dbus.socket`, `systemctl --user enable --now podman.socket`), then
`systemctl --user daemon-reload && systemctl --user start ghostship` and
`podman exec ghostship ghostship pair <code>`. No polkit rule is needed: an account may manage its
own units. The file needs your account's own D-Bus session (`/run/user/<id>/bus`): on a fresh
Debian or Ubuntu install `dbus-user-session` and sign in again, or the unit fails with
"statfs /run/user/1000/bus: no such file or directory". Tried on dev-box (Podman 5.4, 2026-11-22): pairing, readings, disks, the container
list, system services and restarting a quadlet from Bottleship all worked. What the file does
differently from Docker, and why:

- `UserNS=keep-id` and `User=%U:%G`: Ghostship runs as your own account, inside the container
  and out. systemd's bus checks that, and refuses Ghostship as any other user.
- `SecurityLabelDisable=true`: with SELinux (Fedora, RHEL, Rocky…) a confined container may
  neither use Podman's socket nor write the stacks folder, and Ghostship stops at the start
  ("can't write" or "Socket not found"). Ghostship drives your account's Podman, which can do
  anything your account can, so SELinux confinement held nothing back; Portainer runs the same
  way. It changes nothing where SELinux is off. Tried on Fedora 45 (Podman 6.1, enforcing,
  2026-12-13).
- The system disk is three files of it, read-only: `/` itself isn't mounted, because rootless Podman
  can't leave out the mounts inside it.
- **On the machine that runs Bottleship**, a rootless container can't reach Bottleship at the
  machine's own address (it reaches itself). Use `http://host.containers.internal:8585` there.
- If that machine doesn't run Bottleship, run `sudo loginctl enable-linger $USER` once, so
  Ghostship keeps running when you're signed out.

Without `GHOSTSHIP_SYSTEMD`, quadlets are listed but every action on them is refused.

## Stacks: writing quadlet and compose files from Bottleship

A **stack** is one app made of a few files: quadlet files for Podman (`.container`, `.pod`,
`.network`, `.volume`, `.kube`, `.image`), or a `compose.yaml` for Docker. A machine's **Stacks**
tab lists the stacks Ghostship can see; **Hosts → Stacks** lists them for every machine.
Each stack has a page with its units and files, and, when the machine allows it, **Edit**,
**Deploy**, **Start**, **Stop**, **Restart**, **Undo** and **Remove**.

Two allow words, both **machine only** (Bottleship can never add them, not even with the
authenticator code):

- `stack_read`: an admin can read a stack's files in full. **That includes any passwords
  written in them.** Every look is in Activity.
- `stack_write`: writing, changing, deploying and removing stacks, **only in Bottleship's own
  folder**. Your own quadlet and compose files elsewhere are shown, never changed.
  It also keeps an admin's own app templates (C5) as files in the data folder's `templates/` (`<key>.json`, owner-only, at most 64, 48 KiB each); Bottleship reads one for the page that shows it and never keeps it.

**Be aware:** with `stack_write` on rootful Podman, Ghostship can run anything as root through a
quadlet it writes. It could already do much the same through the container socket; this makes it
easy. Turn it on only on a machine where you're happy for Bottleship's admins to do that.

### What happens when you write a stack

1. You edit the files in Bottleship, or start a **New stack**, and press **Review changes**.
2. The review shows each file's changes line by line, what the stack will be allowed to do (the
   host's network, folders of the machine, devices, extra powers), and the checks Ghostship will
   run. Nothing is written yet.
3. **Write and deploy** or **Write only**. Ghostship checks the files again itself, keeps the
   version before as the one **Undo last change** puts back, writes them, reloads systemd and
   starts the units.
4. If a file changed on the machine since you opened it, the write is refused: open it again.
   If Podman doesn't accept a file, what was written is put back at once and the page says
   which file and how to see why. If the units don't start, the page shows what the machine
   said, and **Undo last change** puts the version before back.

A protected stack (one that runs Ghostship or Bottleship, or a file labelled
`ghostship.protected`) is never written or removed from Bottleship.

Every write, deploy, undo and remove asks for your two-factor code or a passkey each time.
Undo and Remove go ahead only if the stack's files are still as Bottleship last saw them.
Ghostship checks the whole stack as it will be on disk, not only the files you changed.

**A name that is taken is refused.** systemd starts a quadlet container with `podman run
--replace`, and a `.pod` or `.kube` unit replaces pods the same way, so a file asking for the name
of something that exists would remove it. Before it writes, deploys, starts, restarts or undoes,
Ghostship asks Podman who has each name (`ContainerName=`, `PodName=`, `--name` in `PodmanArgs=`,
the pods in a `.kube` file's YAML, or `systemd-<name>` when a file names none). It goes on only
when the name is free or the container or pod is that unit's own; a stack made by **Convert to
quadlets** may also take over the containers of the compose project it came from. Two files asking
for one name are refused too, also from two stacks. The same goes for starting a quadlet's unit
under **System services** or a stopped quadlet in the containers list. If Podman can't be asked,
nothing is written or started. Where Ghostship's socket is Docker's, quadlet names can't be checked
and aren't. **Stop** and **Remove** don't ask. A container made later, by hand
or by another program, under a quadlet's name is still replaced if systemd starts that unit by
itself (at boot, or with `systemctl`): Ghostship isn't asked then.

**Writing stacks gives Bottleship's admins root on this machine, the same as Portainer. Only
turn it on where you'd give them root.** For now Ghostship writes, deploys, starts, restarts,
undoes and removes stacks only when `GHOSTSHIP_ALLOW` has both `stack_write` and
`stack_powers`; with `stack_write` alone, stacks are shown but not changed (Stop still works).
Viewing a stack's files (`stack_read`), Convert's preview and the templates' preview work
without them. With both on, **Add container** makes a new stack to review instead of a container at
once; with only `create`, it makes the container directly. The checks below still run and show their warnings in the review; they are being
hardened so that a later version can let stacks be written without root.

### Powers over the machine

Without more, a stack can't take over the machine it runs on. The keys a stack may use are
an **allow-list**: each section of a quadlet file (`[Container]`, `[Pod]`, `[Network]`,
`[Volume]`, `[Kube]`, `[Image]`) and each compose service has a list of keys Ghostship has
checked, and any other key is refused, including keys a later Podman or Compose adds
(`post_start` and `pre_stop` hooks, `gpus` and device reservations, `SeccompProfile`,
`Annotation`, `AuthFile`, `Secret`). The allowed keys have their values checked against short
lists too: `Network=` only `none`, `private`, `bridge`, a network name or one of the stack's
`.network` files (with `ip`, `ip6`, `mac`, `alias` and `interface_name` only); users and
groups never root or empty (`0`, `00` and `000:0` are root too); `UserNS=` and `userns_mode`
only `keep-id`, `auto:size=…`, `nomap` or `private`; images only from a registry (never
`oci-archive:`, `dir:`, `containers-storage:` or another transport); networks only the
`bridge` driver (never `macvlan` or `ipvlan`, which put containers on your network past the
machine's firewall) with `mtu`, `isolate`, `metric`, `no_default_route` and `vlan` options.
A `.kube` file needs `stack_powers`: Kubernetes YAML has too many ways to the machine. Ghostship refuses
a stack that asks for any of these, and the review shows the refusal before anything is sent:

- a privileged container, extra capabilities (`AddCapability`, `cap_add`), devices;
- the host's network, processes or shared memory (`Network=host`, `network_mode: host`,
  `pid: host`, `ipc: host`), or the host's user namespace;
- SELinux, seccomp or AppArmor turned off, or other `PodmanArgs` and `security_opt` beyond
  plain limits (memory, processors, processes, shared memory);
- running as root by name (`User=root`, `user: "0"`);
- a folder of the machine outside the **bind roots** below (so never `/`, `/etc`, `/home`,
  `/root`, `/run`, `/var/lib/docker`, `/var/lib/containers` or an engine socket);
- the stack's own folder: a quadlet stack mounts none of it (Podman reads quadlet files in
  subfolders too), and a compose stack mounts only subfolders, never the folder itself,
  `compose.yaml` or a name starting with `.`;
- a volume that is really a folder or a device (`.volume` `Device=`, compose `driver_opts`):
  only a folder inside a bind root mounted with `bind`, `tmpfs`, or an NFS or SMB share;
- a network made outside the stack (`external`), or one named `host` or `none`;
- a `Mount=` line with quotes, a key twice or a key Podman's own list doesn't have;
- a systemd specifier in a value (`%p`, `%n`, `%t`…): systemd fills them in when the unit
  runs, so `Network=%p` in a file named `host.container` is the host's network. Write `%%`
  for a plain `%`; `%h` (your home folder) is allowed in `Environment=` only;
- logs written anywhere but the journal or Podman's own log (`LogDriver` other than
  `journald`, `k8s-file` or `none`; `LogOpt` other than `max-size`, `max-file` and `tag`;
  compose `logging` other than `json-file`, `local`, `journald` or `none`);
- sysctls the machine shares with its containers (only `net.*` and the IPC ones);
- a path with `..` in it (it is refused, not cleaned), or a folder mounted inside another
  folder the same stack mounts writable (a container could plant a link there that a later
  restart follows; mount one folder, or the outer one read-only);
- a named volume that isn't the stack's: quadlet stacks use their own `.volume` files or
  names starting with the stack's name (`books-db`, `books_db`); compose stacks never use
  `external` volumes or rename one with `name:` (volume names belong to the whole machine);
- an `env_file` inside a folder a container mounts (the container could change what the next
  start reads);
- the same things in a `.kube` file's YAML, for a machine with `stack_powers` (`hostNetwork`, `hostPath`, `privileged`, added
  capabilities, a seccomp or AppArmor profile from a file), whatever the case of the keys
  (Podman reads `HostNetwork` as `hostNetwork`);
- YAML anchors, aliases, tags and merge keys (they can hide what a key says), and `${...}`
  in the compose keys that decide any of the above, and more than one YAML document.

Ghostship runs these checks again on the files as they are on the machine before every deploy,
start, restart and undo (a container could have changed them), and refuses to run a stack
when a folder it mounts is reached through a symbolic link, or when it can't check the way
(a bind root it can't see, or a part of the path it can't read).

**Bind roots.** To let stacks mount folders like your media, name them on the machine:
`GHOSTSHIP_STACK_BIND_ROOTS=/srv/media,/mnt/disk1` (at most eight; system folders are
refused, and so are hidden folders like `~/.config`, and `/var`, `/opt` and the library
folders themselves). A stack may then mount those folders and anything inside them.
Ghostship walks each mounted folder before a stack runs, so in a container mount every bind
root into Ghostship too, at the same path and read-only; a root it can't see means the stack
isn't run. Keep the bind roots folders that the stacks' containers can't rearrange: a
container that can write to a bind root could put a symbolic link where another stack's folder
will be, and systemd follows it on the next restart. So give each stack its own bind root
rather than sharing one between stacks. A bind root may not hold Ghostship's own stacks or
quadlet folders (Ghostship refuses to start with such a setting).

**`stack_powers`.** Adding this word to `GHOSTSHIP_ALLOW` on the machine turns the power checks
above off, for stacks that really need it (a VPN, a device, the host's network). Anchors,
aliases, tags, merge keys and `${...}` in those keys stay refused, so the review always shows
what will run. **With it, anyone
who can write a stack in Bottleship is root on that machine.** Bottleship can never add it.

**Ghostship's own data is given to nothing.** The folder or volume that holds its keys and what
the machine allows (`/data` in its container) can't be had by a stack, a container made or edited
from Bottleship, or a volume made from it, also with `stack_powers`: not by the volume's name, not
as a folder or anything in it, not through a link, and not by borrowing Ghostship's volumes. A
folder *above* it is refused without `stack_powers` (an Edit keeps one the container has already,
as long as it runs the same and is reached the same way). With it, such a folder (`/`, Docker's
volumes folder) is given, so that backup and monitoring stacks work, and the review says so for
`/` and the engines' folders. On Unraid, `/mnt/user`, `/mnt/cache` and `/mnt/disk…` count as one
place. If Ghostship can't find its own container to see what is its own, it gives no folder or
volume away. What this doesn't cover:

- a container that mounts a folder above the data folder can read it, keys included;
- links in folders Ghostship doesn't see at the machine's own path (only bind roots and the
  compose stacks folder are), and paths that systemd or Compose fill in (`%h`, `~`, `${…}`);
- another volume already on the host whose `device` is the data folder, or in it;
- Podman's own annotations on a Kubernetes volume claim (`volume.podman.io/device`);
- relative paths in a rootless quadlet, and a `device` without a leading `/`;
- Unraid pools with other names than `cache` (`/mnt/nvme/…`);
- Update and Recreate don't check: they give a container nothing it doesn't have;
- the folder behind Ghostship's own data volume, where its socket doesn't allow asking about
  volumes (a socket proxy);
- what already runs keeps running, also after a restart of the machine. What is refused is
  writing, deploying, starting, restarting and undoing a stack from Bottleship; Stop and Remove
  always work, and starting a single container or service that is on the machine already isn't
  looked at;
- a stack with `stack_powers` can run commands on the machine, so this is no wall against someone
  who means to get at it.

Keep bind roots away from the data folder; Ghostship says in its log when one holds it.

**`GHOSTSHIP_STACKS_HOST`** (optional): where each `GHOSTSHIP_STACKS` folder is on the host,
in the same order. Ghostship acts only on units systemd says come from that stack's own files;
without this setting only the standard folders count: `/etc/containers/systemd/bottleship/<stack>/`
(rootful) and `~/.config/containers/systemd/bottleship/<stack>/` (rootless). A unit systemd
can't answer for counts as someone else's.

When Podman refuses a file, Podman's own reason is printed by
`/usr/libexec/podman/quadlet -dryrun` (add `-user` for rootless), and after a reload it is in the
journal: `journalctl -b --grep quadlet-generator` (rootless: `journalctl --user -b --grep
quadlet-generator`; checked on Podman 5.4.2, where `-t quadlet-generator` finds nothing because
the lines are logged under `systemd`).

### Turning it on: rootful Podman

Once, as root (after the steps in [A user of its own](#a-user-of-its-own-rootful-podman-only-for-some-words)):

```sh
install -d -o ghostship -g ghostship -m 0750 /etc/containers/systemd/bottleship
cat > /etc/polkit-1/rules.d/52-ghostship-stacks.rules <<'RULES'
// Ghostship may reload systemd, and start, stop and restart only units made from files in
// Bottleship's stacks folder. Nothing else.
polkit.addRule(function(action, subject) {
    if (subject.user != "ghostship") {
        return polkit.Result.NOT_HANDLED;
    }
    if (action.id == "org.freedesktop.systemd1.reload-daemon") {
        return polkit.Result.YES;
    }
    if (action.id != "org.freedesktop.systemd1.manage-units") {
        return polkit.Result.NOT_HANDLED;
    }
    var verb = action.lookup("verb");
    var unit = action.lookup("unit");
    if (["start", "stop", "restart", "reset-failed"].indexOf(verb) < 0 ||
        !/^[A-Za-z0-9:_.\-]+\.service$/.test(unit)) {
        return polkit.Result.NOT_HANDLED;
    }
    try {
        var source = polkit.spawn(["/usr/bin/systemctl", "show", "--property=SourcePath", "--value", "--", unit]).trim();
        if (/^\/etc\/containers\/systemd\/bottleship\/[a-z0-9][a-z0-9_-]*\/[A-Za-z0-9][A-Za-z0-9_.-]*\.(container|pod|kube|network|volume|image)$/.test(source)) {
            return polkit.Result.YES;
        }
    } catch (error) {
    }
    return polkit.Result.NOT_HANDLED;
});
RULES
```

Then in `/etc/containers/systemd/ghostship.container` add:

```ini
Volume=/etc/containers/systemd/bottleship:/stacks
Environment=GHOSTSHIP_STACKS=/stacks
```

add `stack_read,stack_write` to `GHOSTSHIP_ALLOW`, and run
`systemctl daemon-reload && systemctl restart ghostship`. The existing `50-ghostship.rules`
stays as it is. Ghostship refuses to start with `stack_write` and a stacks folder if
`GHOSTSHIP_SYSTEMD` isn't set, or if it runs as root (polkit never checks root, so the rule
would protect nothing).

### Turning it on: rootless Podman

```sh
mkdir -p ~/.config/containers/systemd/bottleship
```

Then in `~/.config/containers/systemd/ghostship.container` add
`Volume=%h/.config/containers/systemd/bottleship:/stacks` and the same `Environment` line and
words, and run `systemctl --user daemon-reload && systemctl --user restart ghostship`. No polkit
rule: an account may reload and manage its own units. Several accounts on one machine, each
with its own Ghostship, show as one machine with a row for each account.

**SELinux** (Fedora, RHEL and the like): the stacks folder may need a label so both Ghostship
and systemd can use it; the line is added here once the plan's host check on Fedora confirms it.
When SELinux is on, the review warns about a folder of the machine mounted without `:z` or `:Z`
and offers **Add :z** (shared with other containers) or **Add :Z** (this container only).

### Turning it on: Docker (compose)

```sh
mkdir -p /srv/bottleship/compose
chown 65532:65532 /srv/bottleship/compose   # the user the Ghostship image runs as (it has no `id` to ask)
```

If Ghostship runs as its own user on this host (`--user 61500:61500`, for `unit_control` and the
three `…_change` words), that is `61500:61500`. When you switch between the two, its data and the
stacks it wrote must change hands too, or it loses its pairing. The host's page writes those lines.

Then start Ghostship with
`-v /srv/bottleship/compose:/srv/bottleship/compose -e GHOSTSHIP_COMPOSE_STACKS=/srv/bottleship/compose`
(the **same path** inside and out, so `./data` in a compose file means the same folder) and the
two words. Compose stacks are run by `docker compose` in a short-lived helper container that
Ghostship starts for each deploy: the official Docker CLI image, pinned to one exact version,
with no network, a read-only root, no extra powers, and the stack's folder read-only. Ghostship
downloads it the first time. It never builds images (a compose file with `build:` is refused)
and **Remove** never deletes volumes.

A compose stack's files are `compose.yaml`, a `.env` with your own variables (Compose reads it by
itself) and other files ending `.env`. Of Compose's own settings (names starting `COMPOSE_`) the
`.env` may set only `COMPOSE_PROJECT_NAME` (the stack's name still counts) and `COMPOSE_PROFILES`.
A Ghostship from before 0.0.7 doesn't take a file named `.env`. A `.env` on the machine that is a
link or over 32 KiB isn't shown or changed from Bottleship (the stack's page says so), and is never
written over. Compose follows a link only while it stays inside the stack's folder, which is all of
the machine's folders it is given: a `.env` that leads outside is missing to it, without an error,
so its variables are empty. Ghostship doesn't check a `.env` over 32 KiB or one that links to a
file inside the stack's folder, though Compose reads it. **Stop** and **Remove** also reach the
services of a profile that isn't on. If Compose fails that way, they are tried again for the
profiles that are on, and **Stop** then says the others may still run. **Remove** keeps the files
while any container of the stack is left. Undo leaves a `.env` as it is when the change being undone
didn't touch it.

### Converting a compose project to quadlets (Podman)

On a Podman machine, a compose stack's page offers **Convert to quadlets**. Bottleship turns the
compose file into quadlet files (one `.container` per service, the project's network, named
volumes, and the project's `.env` as an environment file) and shows them with notes on what was
changed or left out. Anything it can't carry over safely (`build`, `secrets`, `configs`,
`extends`, `deploy` other than memory, relative folders, unknown keys) is named and nothing is
offered. Then **Write as a new quadlet stack** goes to the review, or **Edit before writing**. You can tick
**Let Bottleship update these containers** (adds `AutoUpdate=registry`) and **Stop the compose
containers first** (they are stopped, not removed, so you can go back).

### Templates

**Add an app** on a machine's Stacks tab lists ready-made stacks (Vaultwarden, Prowlarr,
Paperless-ngx and more), searchable by name and kind. Pick one, fill in its few fields (a port,
a folder on the machine, a choice), and Bottleship makes the files and goes to the same
**Review changes** page as a stack you wrote yourself: nothing is written until **Write and
deploy**. Passwords a template needs are made for you, kept only in the review and then in the
stack's `.env` on the machine; Bottleship stores none. A template whose app Bottleship can
connect to offers **Add it as an app** on the stack's page once it runs. Templates need the
same two words as writing stacks.

### Deploying from Git

A stack in Bottleship's own folder can follow a branch of a Forgejo, Gitea or GitHub
repository: on the stack's page, under **Deploy from Git**, give the repository, branch, the
folder in it and, for a private one, a read token, and choose **When the Git host says
(webhook)** or every 5, 15, 60, 360 or 1440 minutes. **Save and fetch the first version** shows
the webhook's address and secret once (paste both into the repository's webhook settings, with
push events and `application/json`), then the first version on the review page. Nothing is
deployed until you press **Approve and deploy**.

- Bottleship takes only the files directly in that folder whose names a stack may have (at most
  16, from a branch archive of at most 16 MiB). It never runs anything from the repository and
  never builds images. Files that are only on the machine stay. A `.env` in the repository isn't
  used; the stack's own `.env` is made and changed in its editor.
- Later versions deploy on their own, and are put back if they don't start (alert: **Stack
  update put back**). A version that asks for more power than the approved one (a new system
  folder, the host's network, privileged, a socket, devices…), fails the checks or can't be
  converted waits instead (alert: **A stack update waits for you**); the stack's page shows why,
  with **Review the waiting version**.
  In a stack that holds any power over the host, only these change without you: the image, the
  environment, the published ports, the command and the health check. Any other change waits,
  however it is written. After updating Bottleship, such a stack's next version waits once.
- A `compose.yaml` in the folder of a quadlet stack is converted on each deploy, with the same
  rules as **Convert to quadlets**.
- Each check and deploy is in Activity as the admin who set it up. If they are no
  longer an admin, nothing deploys on its own until someone sets it up again.
- It is off when Git is switched off in Settings → General → Optional features.

### Scheduled jobs

Settings → Container settings → **Scheduled jobs** has two kinds, per machine, and no others: **Remove
unused images** (off, every day or every week) and **Update in the window** (off or on). Both
run in that machine's update window (see "The update window"): a machine without one says
"Set an update window for this host first." Each runs once per window opening, and "every
week" at most once in 6.5 days. **Update in the window** puts every container with an update
available in the machine's queue, which updates them one at a time and puts back one that
doesn't start. A job is only offered where the machine allows `prune` or `update`. Jobs run in
Bottleship, not on the machine; if Bottleship or the machine is down in the window, the job
waits for the next one. Each run is in Activity as "Scheduled job" and on the page;
one that fails raises **A scheduled job failed**.

### Taking it away

Remove the two words and restart Ghostship; remove the folder mount and, rootful, the rule
file. Stacks already written keep running: they are plain quadlet files. The pairing page's
quadlet files never turn this on: it is the owner's choice, made on the machine.

## System services (apps that run directly on the machine)

Apps that aren't in a container, like Caddy, Jellyfin or Plex run by systemd, can show on their
machine's page under **System services**: running, stopped, failed, starting, stopping or not
found, and since when. You are alerted when one **fails** or **stops without being asked to**
(a service you stop from Bottleship doesn't alert). Where the machine's owner allows it, an admin
can also start, stop and restart them, with a second step signed in, like containers. Every use
goes in the activity log.

The **machine's own settings decide everything**; Bottleship can't widen them:

- `GHOSTSHIP_SNMP`: the switches to read with `snmp`, separated by commas (at most 8), each
  `name=address@community`: `GHOSTSHIP_SNMP=core=192.168.1.2@mycommunity`. The address must be a
  private one (add `:port` if not 161); the name is optional (else the switch's own); the
  community is the switch's **read-only** SNMP community, 1 to 64 plain characters with no space,
  comma or `=`. It stays in Ghostship's own settings: it is never sent to Bottleship, never shown
  and never put in an error. SNMP v2c sends it unencrypted to the switch, so use it on a home
  network only. Ghostship starts only if `snmp` has at least one switch here.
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
(`apt install polkitd`). As root, with the `ghostship` user from
[A user of its own](#a-user-of-its-own-rootful-podman-only-for-some-words):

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
an hour come from one machine. User services (`systemctl --user`) aren't read; what services write
to the system log is on the **System** tab ([The host itself](#the-host-itself-the-system-tab)).

## The host itself (the System tab)

A host's page has a **System** tab for the machine itself. Each part is off until its word is allowed,
with the machine's own code or in its `GHOSTSHIP_ALLOW`. It needs two-factor sign-in, and on
a host the Admin added, only the Admin can open it. Ghostship reads when you open the page;
Bottleship keeps nothing.

### System logs

What systemd's journal holds: the messages of the kernel, services and programs. Search them, show
warnings or errors only, one service, or the last hour, day, week or month; follow new ones live;
download up to 5,000. A chart counts them over the time you chose, and shows warnings and errors
only on a machine with too many messages to count in time.

A journal can hold **anything a program writes**, also what your containers write if their logs go
to the journal (Podman's default), even for a container labelled `ghostship.deny=logs`. Ghostship
hides the passwords and keys it recognises, but it can't recognise every one. That is why it is off
until you turn it on, and why a passkey can't.

A file or command from Bottleship has the first two steps in it. By hand:

1. The journal has to be kept on disk: `/var/log/journal` exists on most systems. If not:
   `sudo mkdir -p /var/log/journal && sudo systemctl restart systemd-journald`.
2. Give Ghostship the folder, read only, and the group that may read it (find its number with
   `stat -c %g /var/log/journal`). In a quadlet:

   ```ini
   Volume=/var/log/journal:/journal:ro
   PodmanArgs=--group-add=999
   ```

   (`GroupAdd=999` says the same, but Podman 4.9, in Ubuntu 24.04, refuses the whole file for it.)

   In compose:

   ```yaml
       volumes:
         - /var/log/journal:/journal:ro
       group_add:
         - "999"
   ```

   With **rootless** Podman, add the user that runs Ghostship to the group
   (`sudo usermod -aG systemd-journal ghostship`, then sign it in again) and use
   `PodmanArgs=--group-add=keep-groups`. With SELinux, add `SecurityLabelDisable=true`: never relabel the journal
   with `:z`.
3. Restart Ghostship, and turn `system_logs` on with the machine's code, or add it to `GHOSTSHIP_ALLOW`.

`GHOSTSHIP_JOURNAL` names the folder if you mount it somewhere other than `/journal`. Ghostship
reads it with systemd's own `journalctl`, which is in its image, with fixed arguments: what you type
is only ever text to find or a service's name.

### Disks, network settings and accounts

Ghostship asks the machine's own services for these, over the machine's system bus:

| Part | Word | Who answers | What it shows |
|---|---|---|---|
| Disks | `disks_read` | UDisks2 (`udisks2`) | each disk, what is on it, where it is mounted, and disks that work as one (RAID, btrfs) |
| Network settings | `network_read` | NetworkManager | each network card with its addresses, router and name servers, and the machine's name |
| Accounts | `accounts_read` | AccountsService (`accountsservice`) | the people with an account, who is an administrator, and when they last signed in |

A machine without one of these services says so on that part; the others still work. Reading needs
no rights on the machine and no polkit rule; [changing](#changing-them-from-bottleship) does. Passwords and Wi-Fi keys are never read, and accounts
made for services aren't listed.

1. Give Ghostship the system bus. In a quadlet:

   ```ini
   Volume=/run/dbus/system_bus_socket:/run/dbus/system_bus_socket
   PodmanArgs=--security-opt=apparmor=unconfined
   ```

   In compose:

   ```yaml
       volumes:
         - /run/dbus/system_bus_socket:/run/dbus/system_bus_socket
       security_opt:
         - no-new-privileges:true
         - apparmor=unconfined
   ```

   The second line is for [AppArmor](#apparmor-ubuntu-and-the-system-bus); rootless Podman
   doesn't need it. You may have these lines already, for quadlets or system services. With SELinux, add
   `SecurityLabelDisable=true`.
2. With Docker only: the bus answers no account the machine doesn't know, and the image's is 65532.
   Give the machine one, once, as root. It has no rights and can't sign in:

   ```sh
   getent passwd 65532 >/dev/null || useradd --system --uid 65532 --no-create-home --shell /usr/sbin/nologin ghostship-container
   ```

   Not needed if Ghostship runs as [a user of its own](#a-user-of-its-own-rootful-podman-only-for-some-words).
   Until then these three stay under "Set on the host only" for that machine; ticking one there shows
   this command too.
3. Restart Ghostship, and turn the words you want on with the machine's code, or add them to
   `GHOSTSHIP_ALLOW`. A file or command from Bottleship has the first step in it.

How full a place is shows only for the disks Ghostship can see: the system disk, and each other disk
with its own line
([What the start command mounts](#what-the-start-command-mounts)). `GHOSTSHIP_SYSTEM_BUS` names the
bus if it is somewhere other than `unix:path=/run/dbus/system_bus_socket`.

### Changing them from Bottleship

With a second word each, the same three parts also have buttons. **These words are powerful:** who can
add an administrator, or change a disk, can take over the machine. They are off unless you add them
here, on the machine, and write the polkit rule below.

| Word (with the one for reading) | What it allows |
|---|---|
| `disks_change` | mount and unmount places the system doesn't use; erase and format a disk that isn't in use |
| `network_change` | the IPv4 address, router and name servers of a cable or Wi-Fi card NetworkManager looks after |
| `accounts_change` | add, change, lock, unlock and remove people's accounts, administrators too |

- **Every change needs a new six-digit code** from the authenticator you set up with `ghostship qr`.
  Ghostship checks the code itself, so Bottleship doesn't ask for your password too, and says each
  change in its own log; Bottleship puts each one in its activity log.
- **Disks:** a disk the system runs from, one with something mounted, one in a disk group and one
  with encryption or swap on it can't be formatted. Neither can two disks that look just the same
  and have no serial number of their own. You type the disk's name to confirm, and Ghostship checks
  that it is still the very disk the page showed: a restart can swap device names.
  **Bottleship can't always see that a virtual machine uses a disk.** With `vms` in `GHOSTSHIP_ALLOW`
  Ghostship asks libvirt and leaves the disks its machines name alone;
  without it, and for disks handed over another way (a whole controller, a storage pool, Proxmox),
  check that yourself before you format one. Formatting
  makes one new part over the whole disk (ext4, XFS, Btrfs, exFAT or FAT; the machine needs that
  kind's own tools). The machine chooses where a place is mounted: the place `/etc/fstab` names, or
  else a folder under `/run/media` or `/media`. A mount that isn't in `/etc/fstab` is gone after a
  restart.
- **Network:** new settings are **on trial for one minute**. NetworkManager itself goes back to the old
  ones unless someone presses **Keep them**, even if Ghostship or Bottleship can't be reached, and a
  restart of the machine during the trial brings the old ones back too. IPv6, Wi-Fi networks, the
  firewall and cards made by containers or a VPN are shown only.
- **Accounts:** the last administrator can't be locked, removed or made a normal user. root,
  `ghostship` and accounts made for services are never touched. Removing an account leaves its files,
  and is refused while the person is signed in. **Locking stops the password only**: SSH keys the
  person has on the machine still work. Bottleship sends the password's hash, never the password, and
  neither keeps nor logs it.

**Ghostship must run as the `ghostship` user** (not root), as for quadlets: it asks the machine's
services, and polkit decides. Ghostship doesn't start with one of these words if it runs as root.
As root, with the `ghostship` user from
[A user of its own](#a-user-of-its-own-rootful-podman-only-for-some-words), write the rule and leave out the lists
you don't want:

```sh
mkdir -p /etc/polkit-1/rules.d
cat > /etc/polkit-1/rules.d/53-ghostship-host.rules <<'RULES'
polkit.addRule(function(action, subject) {
    if (subject.user != "ghostship") {
        return polkit.Result.NOT_HANDLED;
    }
    var disks = [
        "org.freedesktop.udisks2.filesystem-mount",
        "org.freedesktop.udisks2.filesystem-mount-system",
        "org.freedesktop.udisks2.filesystem-fstab",
        "org.freedesktop.udisks2.filesystem-unmount-others",
        "org.freedesktop.udisks2.modify-device",
        "org.freedesktop.udisks2.modify-device-system"
    ];
    var network = [
        "org.freedesktop.NetworkManager.checkpoint-rollback",
        "org.freedesktop.NetworkManager.network-control",
        "org.freedesktop.NetworkManager.settings.modify.system"
    ];
    var accounts = [
        "org.freedesktop.accounts.user-administration"
    ];
    // Leave out the lists you don't want.
    if (disks.concat(network, accounts).indexOf(action.id) >= 0) {
        return polkit.Result.YES;
    }
    return polkit.Result.NOT_HANDLED;
});
RULES
```

Then add the words to `GHOSTSHIP_ALLOW` and restart Ghostship. A machine that refuses says so on the
page, and nothing is changed.

## The container map

**Settings → Container settings** (also linked from each machine's page) draws what every machine runs:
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
being able to work out what is in it. **The one exception** is `stack_read`, which the machine's
owner can set on the machine only: with it, an admin can open a stack's files in full, passwords
and all (see [Stacks](#stacks-writing-quadlet-and-compose-files-from-bottleship)). Without it,
the promise above holds.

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

## A container's page

Click a container's name anywhere in Bottleship (a machine's Containers tab, the Machines table
and tiles, Settings → Container settings) to open its own page. It has three tabs:

- **Details** (needs `inspect`): the image, command, restart rule, ports, mounts, networks,
  environment and labels, asked from the machine each time. Values that look like secrets
  (names with `PASSWORD`, `TOKEN`, `SECRET`, `KEY` and the like, codes in web addresses, and
  secret command-line flags) show as **hidden**: Ghostship hides them before they leave the
  machine, and Bottleship hides them again. To hide more names on one container, give it the
  label `ghostship.hide-env=NAME,OTHER_NAME`. Ghostship's, Bottleship's and Caddy's own details
  are shown only with the label `ghostship.allow=inspect`; `ghostship.deny=inspect` refuses a
  container's details.
- **Stats** (needs `containers`): processor, memory, network, disk reads and writes and processes
  now, updated every few seconds (with a Pause button), and graphs over time. Rootless Podman
  often doesn't report a container's network use; the page then says so instead of showing 0.
- **Logs** (needs `logs`): see below.

The page also has **Open in Dozzle** when a Dozzle app is set up on the same machine, and
**Open in Grafana** when Settings → Container settings has a Grafana link template (it must start with
your Grafana app's address). Opening a container's details or logs goes in Activity.

## Reading a container's logs

With **logs** allowed, a container's page has a **Logs** tab. With no search, it shows the newest
200 lines and follows new ones every 5 seconds, errors in red and warnings in amber, times in UTC.
Nothing is kept: Bottleship asks the machine each time.

- **Search** and **From** (the last 15 minutes, hour, 6 hours, 24 hours, or everything kept) look
  back through the log once and mark the matches. All lower case ignores case; a capital letter
  matches exactly. New lines don't appear while searching: clear the search to follow again.
  If there are more matches than fit, the page says how far back it searched.
- **Lines**: 200, 1000 or 5000. **Wrap long lines** and **Show times** can be turned off.
- **Download** saves the same choice as a text file named after the machine, the container and
  the time, with the same secrets hidden.
- **Open in Dozzle** opens from the same time.
- **Style**: *readable* shows a JSON line as its message and fields, and a web server's access
  line as client, method, path, status and size; *raw* shows lines as written. **Fold repeats**
  turns a run of the same line into one line with a count. Stack traces are kept with their line.
- **Regular expression** treats the search as one (too large or not valid: the page says so).
- **From → Custom** picks any start and end; **Previous** and **Next** move by the same span.
  Above the lines, a chart shows how many lines (and errors) fell in each part of the range;
  click a bar to look at just that part.
- **Copy lines** and **Copy link** copy what is shown, or a link to the same view.
- If the container is recreated (an update), the page follows the new one.

**Logs together** (on Containers, and **All logs** on a stack) shows up to 20 containers' lines
in one list, each line marked with its container, and downloads them as a zip.

Search and download need an up-to-date Ghostship; an older one still shows the newest lines.

Logs can hold secrets, so:

- Common codes in web addresses (reset, invite and confirmation links; anything named like a
  token, key, password or signature, also inside encoded addresses) are hidden in what is shown.
  Not every secret can be recognised, so treat logs as private anyway.
- **Ghostship's, Bottleship's and Caddy's own logs** (the protected containers) are read only if
  the container has the label `ghostship.allow=logs`: a proxy's access log holds the addresses
  people opened, password-reset links among them.
- `ghostship.deny=logs` on a container refuses its logs.
- Every time someone opens or downloads a container's logs, it goes in Activity.

## Labels Bottleship reads

Set on a container (in its compose file or quadlet). Dozzle's own `dev.dozzle.*` names work too;
when both are set, the `ghostship.*` one wins. Values are at most 200 characters.

| Label | What it does |
|---|---|
| `ghostship.name` | The name shown on the Containers page |
| `ghostship.url` | An **Open** link next to the name (http or https only) |
| `ghostship.group` | Groups containers together on the container map |
| `ghostship.icon` | An app icon beside the name, by its selfh.st name (`jellyfin`), when an admin has already added that icon (Settings, Appearance, Branding); a web address is ignored, so a label never makes Bottleship download anything |
| `ghostship.keep=true` | Stopping is expected: no "stopped" warning |
| `ghostship.update=off` | Bottleship refuses to update it; `auto` lets it update along with the rest |

The Containers page's **Table** view also shows each container's memory, network, disk speed
(bytes read and written a second, from the engine's block counts), disk (what it has written
itself, from a Ghostship that reports it) and when it was made. Each row has a **Details** fold.
Disk speed is in the readings every 15 seconds; an older Ghostship leaves it out, and the page
then shows a dash, not 0. Rootless Podman gives block counts only when systemd delegates the
`io` controller to the user (many systems delegate only `cpu memory pids`); without it Podman's
containers show a dash too. Docker sends no counts for a container that has not used its disk
yet, which Ghostship reads as 0.

## Images, volumes and networks

A machine's Containers tab starts with **Containers · Images · Volumes · Networks**. The other
three show what is on the machine's disk: sizes, how many containers use each one, and an
**unused** mark. A search box and **Show: Unused** narrow each table. Disk use sits at the top,
with what could be freed.

Ghostship decides what may be removed, never Bottleship, and says why it keeps something:

- anything a container uses, running or stopped;
- anything named in a quadlet file (set `GHOSTSHIP_QUADLETS` to the quadlet folder, and
  `GHOSTSHIP_SYSTEMD` to read the units systemd made from them). A stopped quadlet has no
  container, so without this its volume would look unused. On Podman without
  `GHOSTSHIP_QUADLETS`, every volume is kept;
- anything with the compose label `com.docker.compose.project` (a stack that is down still owns
  it);
- anything labelled `ghostship.protected`, or `ghostship.deny=prune`;
- the built-in networks, and the images of Ghostship, Bottleship and Caddy.

With `prune` allowed, there are **Remove untagged images**, **Remove unused images**, **Remove
unused networks**, and **Remove** on each unused row nothing keeps. **Remove unused volumes**
deletes the data in them for good, so it needs `prune_volumes`, which only `GHOSTSHIP_ALLOW` on the
machine can turn on, and the machine's name typed to confirm. Ghostship removes things one by
one with these rules, the same on Docker and Podman, and never forces. What was removed, freed
and kept shows after each removal, and goes in Activity.

## Updates across machines

**Hosts → Updates** (shown once a machine allows `update`) lists, for every machine, the
containers whose image has a newer version waiting, and why one can't be updated ("pinned to one
image", "started with --rm"). **Show** picks **Update available**, **Can't update** or
**Everything checked**. Each machine's line says when it was last checked and has **Check now**
(at most once in 10 minutes; Ghostship checks by itself once a day). A container that keeps its
data in named volumes says so: a newer image may change that data so the old version can't read
it.

The Containers list marks each of these with a blue arrow before the image's name. While there
is one, two buttons stand beside **Pause updates** (which only pauses the page's own refreshing):
**Needs update** lists just those containers, and **Update all** (when at least one of them can be
updated from here) opens **What is changing**, as the arrow does. Updating a container clears its mark.

**Needs update** has the same tools as Hosts → Updates. **Update checks**, one line above the list,
opens to each host's last check, update window and **Check now**. A row says underneath what named
volumes a newer image may change, or why the container can't be updated; **State → Can't be
updated** lists only those. With containers ticked, **Update in the window** stands beside
**Update**.

**What is changing** (for an admin who has passed the second step) has one card for each image:
the version now and the newer one, the day it was built, the release notes, the named volumes
whose data the new version may change, and a tick box for each container. **Update** then works
like **With selected, Update**, at most 50 at a time.

The versions and the project page come from labels the image's maker put in it
(`org.opencontainers.image.version` and `.source`), so an image without them shows less.
Ghostship reads the newer image's labels from its registry, a few files and not the image, for at
most 20 newer images a check; Docker Hub counts such reads toward its download limit. Release
notes are asked from GitHub only when you open the screen, and only for images whose project page
is there; see [PRIVACY.md](PRIVACY.md).

How Ghostship knows:

- **Podman's own check** when Podman has one. Newer Podman answers on its socket and needs
  nothing more. Podman 5 (Debian 13, for example) has no such answer, so it needs a small timer
  of Ghostship's **own**, `ghostship-autoupdate-check.service` and `.timer`, that runs
  `podman auto-update --dry-run --format json` once a day into a file, and
  `GHOSTSHIP_AUTOUPDATE_FILE` naming that file (mounted read-only into Ghostship). Do **not**
  turn on Podman's own `podman-auto-update.timer` for this: that one installs updates every day,
  on its own. For rootless Podman, give the timer `--authfile ~/.config/containers/auth.json`,
  because the usual login file under the runtime folder is gone after a reboot.
- **The registry**, for everything else: Ghostship asks the image's registry which image its tag
  names now and compares it with the one running. A registry that doesn't answer is asked again
  at the next check.

One container started by hand with the auto-update label but without `PODMAN_SYSTEMD_UNIT` makes
Podman's whole check fail. The machine's line then says "Podman's own check failed:" with
Podman's words, and the registry's answers still show.

### Several at once

On the Containers table, a machine's Containers tab and the Updates tab, tick the containers, pick
**With selected** (Start, Stop, Restart, Update) and **Apply**; **Select all shown** ticks what
the filter shows. At most 50 at a time. Machines work side by side; on one machine, one container
after another, and each update waits for the last to finish. The run's page shows each one as
waiting, working, done, refused (with Ghostship's words) or no answer; for updates it also shows
[how far each one is](#watching-an-update). The run goes on if you close
the page, and every action is in Activity. A container Ghostship protects has no tick
box.

### Pods in the list

On Podman, the Containers list shows each pod as a row with its containers under it. The arrow opens
and closes it. The pod's row says how many containers it has, the worst state among them ("1 of 3
failed") and the ports and address they share. Ticking the pod ticks its containers that are listed;
protected ones stay as they are. If some of the ticked containers are in a closed pod, Stop, Kill,
Restart, Pause and Update first name every container they go to and ask. The pod itself is started,
stopped or removed under **Pods**, below the list when one host is picked.

This needs Ghostship 0.0.7 on the host. With an older one the containers are listed one by one.

Pods missing, or an unhealthy container not marked? Podman may be slow to answer: when it takes more
than 3 seconds, Ghostship's own log says so (`podman logs ghostship`).

### The update window

A machine's Settings page has an **Update window**: the days, the time it starts (in the site's
time zone, Settings → General) and how many hours it lasts (1 to 12). **Update in the window**
(under Containers → Needs update, or on the Updates tab) puts the ticked containers in that machine's queue; they run in the window, one
at a time, until the window ends. A start time that doesn't exist on the night the clocks go
forward starts at the first minute after; one that happens twice when they go back starts at the
first. If the machine is offline in its window, its updates wait for the next one and the Updates
tab says "Missed the last window". Queued updates can be cancelled on the Settings page. Before
each one Bottleship checks again that the machine allows `update`. A queued update waits while
Bottleship itself is down.

### Private registries

With `registries` allowed, a machine's Settings page has **Registry logins**: a registry (host
and port only, like `ghcr.io` or `registry.example.com:5000`), a user, and a password or token.
Adding or removing one needs the authenticator code, like changing what the machine allows.
Ghostship tries the login on the registry first and keeps it only if the registry accepts it, in
`registries.json` in its data folder, readable only by Ghostship (at most 20). The password is
never sent back, never written in a log, and never kept by Bottleship: not in its database, not in
Activity ("added a registry login for ghcr.io as robot").

A login is used for that registry's update checks and for downloading its images when updating.
It is only ever sent to the registry's own host, or its own login service (`auth.docker.io` for
Docker Hub, `ghcr.io` for GitHub's).

The machine's own login files can be read too, never changed: set `GHOSTSHIP_REGISTRY_AUTH` to
one or two read-only mounted files, comma separated (Podman's `auth.json` or Docker's
`config.json`; the first wins when both name a registry). They show as "the machine's login
file". A registry that uses a credential helper shows as "uses a helper: not read".

A registry at home (a private address) is reached only when its host is named in
`GHOSTSHIP_REGISTRY_HOSTS` (comma separated); the machine itself and link-local addresses never
are.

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
the machine rather than by Ghostship, which has no access to the drives themselves: see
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
  page, choose **Watch Bottleship from this host** (choosing another host moves the job there). Then, on Settings,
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
them on **Settings → Network settings** with what your router reports. No packets are sent.

With `sweep` as well, once an hour (or as `GHOSTSHIP_SWEEP_EVERY` says) Ghostship sends one empty packet to each address in **one home
subnet** you name, so the neighbour table fills with everything that's on. Only `10.x`,
`172.16–31.x` and `192.168.x` ranges, no wider than a `/22` (1,024 addresses), at most 50 a second.
Nothing in Bottleship can stop a sweep or change its range: only these settings on the machine.
**Scan now** on Network's Scan tab can only ask for the next hourly sweep to come sooner; Ghostship
runs one sweep at a time, at least a minute apart, over the same subnets. To sweep more or less often than once
an hour, set `GHOSTSHIP_SWEEP_EVERY` to the minutes between sweeps, from 15 to 1440 (a day), like
`GHOSTSHIP_SWEEP_EVERY: "30"`; Network's Scan tab shows each machine's pace. Only the host can set
it. (`devices` can be ticked on the machine's page in Bottleship, with the authenticator code,
like any other word; `sweep` can't.) The sweep keeps its own pace, whatever happens to the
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

First turn on **Intrusion alerts** in **Settings → General**; they are off until you do.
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

With `hostwatch` allowed (in `GHOSTSHIP_ALLOW`, or with the machine's own code), Ghostship reads a few things about the machine every 5 minutes and Bottleship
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
Reading SMART needs root with raw access to the disks, which Ghostship never has, so a small timer on the machine reads
it every hour and writes one file Ghostship reads. Serial numbers are never kept. As root, once
(Debian or Ubuntu: `apt install smartmontools jq`). With **Drive health** ticked, the page that adds a
host and **Show the file to copy** on the host's page give these steps too:

```sh
mkdir -p /var/lib/ghostship-smart
cat > /usr/local/sbin/ghostship-smart <<'SCRIPT'
#!/bin/sh
# Reads every drive's SMART for Ghostship (Bottleship's drive health), as JSON.
set -eu
# Stop here if either is gone: an old file is noticed, an empty one is not.
command -v smartctl >/dev/null
command -v jq >/dev/null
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

Ghostship does not believe the file if it is older than 3 hours, bigger than 4 MB or not in this
form, and keeps at most 64 drives (the page says how many more there are). A drive behind a USB enclosure or a RAID card may say nothing;
`smartctl --scan` lists what it can reach.

**What it needs, plainly.** `smartctl` can only read a drive as root (or with the same raw access to
the disks), which is why the hourly timer above does it and Ghostship does not: Ghostship only
reads the file the timer writes. Run as anyone else, `smartctl` says "permission denied" and the file
has nothing for that drive. The full SMART attribute table (an ATA drive's attributes, an NVMe
drive's health log, a SAS or SCSI drive's error counters) is already in the same `smartctl -j -a`
answer, so the script needs no change: Ghostship keeps up to 64 attributes a drive, and Bottleship
stores one snapshot a drive an hour for 90 days and shows them under Hosts, Drives, Attributes. One
report holds up to 300 rows (200 with more than 32 drives); with more, the drives send their tables
in turns, a minute each, and what is wrong with a drive goes along every time. An older Ghostship
leaves the table out; the rest of drive health still works.

**SAS and SCSI drives** have no attribute table. Their page shows the grown defects (sectors that
went bad since the drive was made) and, for reading, writing and verifying, the errors the drive
corrected and could not correct. A drive is one to watch above 0 grown defects or uncorrected errors,
and failing above 40 grown defects or 10 uncorrected errors of one kind; a count that grew in the last
day is a warning. Corrected errors are only shown.

**When the reader stops.** The Drives page says when each drive was last read. If the file is missing,
too old or can't be used, the page says which, and the drives stay on it as they were last read, with
their alerts. After an hour and a half of that Bottleship sends a warning, because a drive that goes
bad then would not be noticed; it says so again when the file is back. A file that names no drives is
not a fault: the page says that no drive gave its health.

**Your own limit for a known fault.** A few reallocated sectors that have not changed for years still
mark a drive as one to watch. Under Hosts, Drives, Attributes, **Your limits** lets an admin leave one
reading of one drive alone up to a count, with a reason. The drive then says "Healthy, within your
limit" and raises no alert for that reading; one more than the limit and it warns again. A limit never
covers the drive's own failing verdict, its critical warning or a failed attribute. Serial numbers are
never kept, so a swapped drive of the same model is told apart by its running hours and its count: if
they don't fit, the limit is set aside and the normal warning is back. Two drives of one model with
nearly the same hours and the same count can't be told apart. A drive that doesn't say its hours can't
have a limit.

**Sleeping drives** are left asleep: the timer asks with `-n standby`, and when a drive is in standby
it keeps the last answer it had for that drive (so a drive that sleeps all day still shows its last
health, but the timer never wakes it to look).

**eMMC** (the small flash storage on many boards) has no SMART. With `drives` allowed, Ghostship reads
its life used and its end-of-life warning from the kernel's own files, with no timer, and shows it
like an NVMe drive's wear. A warning or urgent end-of-life raises a critical alert. SD cards say
nothing about themselves and are not listed.

## Changing what a machine allows

### Every allow word

Each power is off until the machine allows it. The words marked **machine only** can be turned on
only in `GHOSTSHIP_ALLOW` on the machine itself: Bottleship can never add or remove them.

The words marked **code only** only look at things, except `update_ghostship`. `GHOSTSHIP_ALLOW` can have them, and the **6-digit
code of the machine's own Ghostship** turns them on and off from the machine's page. A passkey can't,
because a taken-over Bottleship could ask for one during a sign-in. They stay off until you turn
them on. The files and commands Bottleship shows already give Ghostship what these words read, where
the machine has it ([What only looks](#what-only-looks)). The page offers only the ones that can work on that
machine. The rest are listed under **Set on the host only** until the machine has the newer Ghostship and
the new file. After giving up the code for 15 minutes, anything that controls Bottleship in that time
can turn them on too, `system_logs` included, and logs can hold passwords.

**You don't have to write that file by hand.** On the host's page, under **Set on the host only**, tick
what you want and press **Show the file to copy**. Bottleship shows Ghostship's whole file for the way it
runs there (root Podman, your own account's Podman, or Docker) with every line each word needs, what the
host must have first, and the commands. It changes nothing itself. The file replaces the one you have.
For a host that has paired, its Ghostship says where its data is, whether Podman updates it and which
settings its own file has: the new file keeps the data's place and `AutoUpdate=`, and the page lists
the lines it leaves out. The data's place goes in only where it is a volume or folder named for
Ghostship (such as `/srv/ghostship`); otherwise put your own `:/data` line in, copied from your file.
Compare a folder with your file before you use the new one. Values of `Environment=` lines never leave the host. Where that can't be
read (an older Ghostship, one that isn't connected, or Docker's, which has no file of its own), the
page says what would change: copy over lines you added yourself, such as your own `:/data` line, more
disks or a graphics card, before you replace yours. **A new file that keeps the data somewhere else
than before loses the pairing.** `unit_control`,
`disks_change`, `network_change` and `accounts_change` are left out for Podman in your own account: there,
the polkit rule would give every program you run the same power.

| Word | What it allows | Who can turn it on |
|---|---|---|
| `stats` | Processor, memory, load and uptime readings (on by default) | |
| `temperatures` | Temperature readings (on by default) | |
| `disks` | Disk space for each disk mounted under `/disks` (on by default) | |
| `gpus` | Graphics cards: temperature, memory and use ([Graphics cards](#graphics-cards)) | |
| `drives` | Drive health and attribute table from SMART; needs the root-run timer ([Drive health](#drive-health-smart)) | |
| `containers` | The list of containers, pods, quadlets and compose projects (needs the container socket) | |
| `start` | Starting a stopped container from Bottleship | |
| `stop` | Stopping a container from Bottleship | |
| `restart` | Restarting a container from Bottleship | |
| `update` | Updating a container to a newer image ([Updating a container](#updating-a-container)) | |
| `update_ghostship` | Updating Ghostship itself when an admin presses the button ([Updating Ghostship](#updating-ghostship)) | **code only** |
| `logs` | Reading a container's logs, live or searched, and downloading them, admins only ([Reading a container's logs](#reading-a-containers-logs)) | |
| `inspect` | A container's details: image, command, ports, mounts, environment with secrets hidden, and on the Inspect tab the engine's own answer hidden by the same rules at every depth ([A container's page](#a-containers-page)) | |
| `prune` | Removing unused images and networks ([Images, volumes and networks](#images-volumes-and-networks)) | |
| `prune_volumes` | Removing unused volumes, whose data is gone for good | **machine only** |
| `pods` | Podman pods: the list, and starting, stopping and restarting a whole pod | |
| `remove` | Removing a stopped container or pod | |
| `kill` | Stopping a container at once, without waiting for it to finish up (a quadlet's through systemd) | |
| `pause` | Pausing a container and resuming it | |
| `healthcheck` | Running a container's health check now (Podman; Docker has no call for it) | |
| `rename` | Renaming a container (not a quadlet: change its file in Stacks) | |
| `storage_create` | Making volumes (name, labels, and the `local` driver's options: type none, tmpfs, nfs or nfs4; a folder of the machine, or any device that is a path, only inside `GHOSTSHIP_STACK_BIND_ROOTS` and never through a symbolic link, unless `stack_powers`; each option once) and networks (bridge, macvlan or ipvlan, with subnet, gateway, range, internal and labels; macvlan and ipvlan name the interface). The engines' own networks can't be made or removed | |
| `images` | The Images part's tools: download an image (with the machine's own registry logins, never Bottleship's), search Docker Hub through the engine, give an image another name, save a container as an image (not protected ones; this also needs `console`, since the image holds the container's files and hidden values), download an image as a `.tar` and upload one (up to 8 GiB, in 40 KiB pages through a file in the data folder's `images-moving/`, at most two at once, removed when done or after 30 minutes). **Names in use stay on their images:** a name that a container on the machine was made from, that a stack or quadlet file Ghostship reads names, or that a quadlet's container seen running here was made from (remembered in the data folder's `quadlet-images.json`, at most 300, forgotten when systemd no longer knows the unit; if that file can't be read, no name is moved until it is moved away on the machine) can't be given to another image, by a new name, by saving a container or by an upload that carries it. So a stopped quadlet or a compose project taken down doesn't start again from another image. If Ghostship can't read the machine's containers or images, it refuses. Not covered: a stack file over 32 KB or past the first 800, a name written with a variable (`${TAG}`, `%i`), a compose service that builds its image, and a quadlet or compose project in a folder Ghostship can't read that it never saw running. A machine that allows both `stack_write` and `stack_powers` holds no name, since Bottleship can run any image there with any power | |
| `events` | The engine's events on the machine's Events part: the last hour, then new ones every 5 seconds while the page is open; filter by kind and search by action or name. Only each event's time, kind, action, name and image are sent, never its other attributes | |
| `console` | Machine only. Showing a container's hidden values one at a time (Details tab, **Show**, with the two-step code; logged by name, never the value, never kept), and a **Console** in a running container: a command (a shell, or another) as a chosen user, or attaching to its own process. Two-step and the password; one per admin per container, at most 4 on a machine; closed after 15 minutes without typing, after an hour at most, when the sign-in ends, or when what the machine allows changes; opening and closing logged, never what was typed or shown. Whoever can open a shell can read the hidden values anyway, so only someone on the machine can allow it. A protected container has neither, unless its label `ghostship.allow` lists `console` | |
| `app_files` | Copying the one file Bottleship imports from a known app (Uptime Kuma, Homarr, Homepage, Portainer, Dozzle, Caddy, Homelable, Beszel), when an admin with two-factor presses **Import** ([Moving from another app](IMPORT.md#found-on-your-hosts)). Such a file can hold the app's passwords. Which file is on Ghostship's own list; Bottleship only names the app. The app isn't stopped or changed, and the copy is deleted once it is read. A container labelled `ghostship.deny=app_files` refuses | **machine only** |
| `import_files` | Finding the files Import knows by name (`compose.yaml`, `Caddyfile` and others) in one folder you give Ghostship for it, and copying the one an admin with two-factor picks ([Choose from a host](IMPORT.md#choose-from-a-host)). Such files can hold passwords. Needs that folder, read only, at `/import/opt`, and ends by itself 24 hours after Ghostship started | **machine only** |
| `create` | Making containers and pods through the engine: **Add container**, **Duplicate**, **Edit** (made again in its place, the old one put back if the new one fails) and **Recreate**. Edit needs a Ghostship that keeps the settings the form doesn't show; Duplicate is off for now. Privileged, devices, extra capabilities, the machine's network and folders outside the bind roots also need `stack_powers` and a second press. A volume of a protected container isn't given to another container (Ghostship's own never; the others only with `stack_powers`; if the machine's containers can't be read, no volume is given). **Edit** keeps the volumes its container already has, also one it shares with a protected container, but never turns a read-only one into a writable one; **Duplicate** makes another container, so it is refused. A volume stays its protected container's while that container is stopped, removed or being made again: Ghostship remembers the volumes it has seen protected containers with (the data folder's `protected-volumes.json`, at most 300 volumes and 8 containers for each). A volume leaves the list when the engine says it is gone, or when you take the protection off on the machine: once Ghostship sees a container by the remembered name, with that volume and no longer protected, the volume is free again (unless another protected container was seen with it). So that this can't be arranged from Bottleship, a container can't be renamed to a name the list holds. If that list can't be read, no named volume is given until the file is moved away on the machine, which starts the list again. Any other volume on the machine can be given to a new container, so with `create` Bottleship can read and change the data of apps that aren't protected: give a container the label `ghostship.protected=true` to keep its volumes its own (Bottleship then never touches that container either). A folder of the machine is walked from its bind root first, as for stacks: one reached through a symbolic link is refused, and so is one in a bind root Ghostship can't see (mount each bind root into Ghostship's container at the same path, read-only). A link made after that check and before the engine mounts the folder is still followed, so keep the bind roots folders that containers you don't trust can't write to. Without `console`, hidden values are kept only in a container with the same image, the same program and no folder the first one doesn't have; otherwise write them out. On Podman with `stack_write` and `stack_powers`, Add container and Add pod write a `.container` or `.pod` file through Stacks' review instead | |
| `processes` | The processes inside a container (the engine's `top`), on its Stats tab, sortable and searchable; command lines hidden like log lines | |
| `reconfigure` | Changing a running container's restart policy, and connecting it to or disconnecting it from a network (not a quadlet: change its file in Stacks; disconnecting its only network asks first) | |
| `registries` | Registry logins kept on the machine, for update checks and updates ([Private registries](#private-registries)) | |
| `units` | The state of named system services: apps run straight on the machine ([System services](#system-services-apps-that-run-directly-on-the-machine)) | |
| `unit_control` | Starting, stopping and restarting those system services | **machine only** |
| `watch` | This machine may watch Bottleship and tell you when it stops answering ([When Bottleship itself is down](#when-bottleship-itself-is-down)) | |
| `devices` | Reading this machine's neighbour table, for the network map | |
| `sweep` | Looking for devices on chosen subnets, and their names ([Finding the devices on your network](#finding-the-devices-on-your-network)) | **code only** |
| `services` | The service check: which common ports answer on devices already found | **code only** |
| `identify` | With `services`: asking the ports of 316 well-known apps and services (150 ports) a few fixed questions to see which answers, and the camera (554), remote desktop (3389), UPS monitor (3493) and VNC (5900) ports their protocol's first step, never signing in | **code only** |
| `snmp` | Reading the switches named in `GHOSTSHIP_SNMP` over SNMP, read only, to say which port each device is on ([the network map guide](NETWORK.md#which-switch-port-a-device-is-on)), and, while the map shows traffic, the bytes each port counted; the switches' read passwords stay on the machine | **code only** |
| `vms` | Listing the virtual machines of a libvirt (KVM/QEMU) host, read only, from libvirt's read-only socket ([Virtual machines](NETWORK.md#virtual-machines-on-a-libvirt-host)) | **code only** |
| `wake` | Waking a device with Wake-on-LAN | |
| `hostwatch` | Host watch: new listening ports, risky containers, changed compose and quadlet files, failed SSH logins ([Host watch](#host-watch)) | **code only** |
| `system_logs` | Reading the machine's own system logs (systemd's journal) on its System tab ([System logs](#system-logs)) | **code only** |
| `disks_read` | Listing the machine's disks, what is on them and where, on its System tab ([Disks, network settings and accounts](#disks-network-settings-and-accounts)) | **code only** |
| `network_read` | Reading the machine's network settings ([Disks, network settings and accounts](#disks-network-settings-and-accounts)) | **code only** |
| `accounts_read` | Listing the people with an account on the machine ([Disks, network settings and accounts](#disks-network-settings-and-accounts)) | **code only** |
| `disks_change` | Mounting, unmounting and formatting disks ([Changing them from Bottleship](#changing-them-from-bottleship)) | **machine only** |
| `network_change` | Changing network settings, on trial for a minute ([Changing them from Bottleship](#changing-them-from-bottleship)) | **machine only** |
| `accounts_change` | Adding, changing, locking and removing accounts ([Changing them from Bottleship](#changing-them-from-bottleship)) | **machine only** |
| `suricata` | Reading Suricata's intrusion alerts ([Intrusion alerts from Suricata](#intrusion-alerts-from-suricata)) | **code only** |
| `stack_read` | Reading stack files in full, including any passwords in them ([Stacks](#stacks-writing-quadlet-and-compose-files-from-bottleship)) | **machine only** |
| `stack_write` | Writing, deploying and removing stacks, only in Bottleship's own folders ([Stacks](#stacks-writing-quadlet-and-compose-files-from-bottleship)) | **machine only** |
| `stack_powers` | Stacks with power over the machine itself (privileged, devices, the host's network, any folder): **root on the machine** ([Powers over the machine](#powers-over-the-machine)). That includes Ghostship's own data: its keys and what the machine allows | **machine only** |


The list starts as `GHOSTSHIP_ALLOW` (it knows `stats`, `temperatures`, `disks`, `gpus`, `drives`, `containers`,
`start`, `stop`, `restart`, `kill`, `pause`, `healthcheck`, `rename`, `reconfigure`, `processes`, `create`, `storage_create`, `events`, `images`, `console`, `app_files` and `import_files` (all three machine only), `logs`, `inspect`, `prune`, `prune_volumes`, `pods`, `remove`, `registries`, `update`, `watch`, `devices`, `sweep`, `hostwatch`,
`suricata`, `services`, `wake`, `units`, `unit_control`, `lldp`, `identify`, `snmp`, `vms`, `system_logs`, `disks_read`, `network_read`, `accounts_read`, `disks_change`, `network_change`, `accounts_change`, `stack_read`, `stack_write` and `stack_powers`; see [SECURITY_ALERTS.md](SECURITY_ALERTS.md) for `suricata`, and
[the network map guide](NETWORK.md#which-devices-answer-and-waking-one) for the service check and
waking devices, and for `lldp` and `identify`). `unit_control`, `prune_volumes`, `console`, `app_files`, `import_files`, `disks_change`, `network_change`, `accounts_change`, `stack_read`, `stack_write` and `stack_powers` are set only by `GHOSTSHIP_ALLOW`
on the machine. To change the rest from Bottleship, go to the machine's page, **What
this machine allows**, tick what you want, and give the **6-digit code from the authenticator
app** you scanned when pairing. Ghostship checks the code itself; a right one lets Bottleship
change the list for 15 minutes. Five wrong codes lock it for 15 minutes.

Without the phone, on the machine:

```sh
docker exec ghostship ghostship unlock        # open changes for 15 minutes
docker exec ghostship ghostship allow reset   # back to GHOSTSHIP_ALLOW
docker exec ghostship ghostship passkey list  # passkeys that may approve changes
```

The changed list is kept in Ghostship's `/data`, so it survives restarts.

**Wi-Fi signal.** A Wi-Fi card that is joined to a network shows its signal in dBm beside its
speeds (closer to 0 is stronger). It is part of `stats`, only reads, and needs no extra right.
Ghostship sees the card only on the host's network (`network_mode: host`); otherwise, or with no
Wi-Fi, nothing is shown. There is no history of it.

## Ghostship's own log

Ghostship writes what it does in its own log on the machine, where you can read it without
Bottleship: `podman logs ghostship` or `docker logs ghostship`. A line that starts with "Bottleship
asked to" says what Bottleship asked for and, at its end, how that went.

**Stacks.** A write or an action gets two lines: one when Ghostship starts on it and one with how
it ended, also when it is refused. One turned away before that, because the machine is busy,
Ghostship is stopping or being updated, or the request was too old, gets only one line:

```
Bottleship asked to write and deploy the stack web (files: web.container, web.env; removed: old.volume): started
Bottleship asked to write and deploy the stack web (files: web.container, web.env; removed: old.volume): done
Bottleship asked to restart the stack web: refused (this machine is busy; try again in a moment)
```

A `started` line that never gets its end line means Ghostship was stopped or died in between: look
at the stack.

At most five written and five removed files are named; the rest are counted. A `refused (…)` line
gives one of Ghostship's fixed reasons, and then nothing was changed. Otherwise the line says
`refused or failed, and may be part done`, or `written, but the deploy failed`, and the reason is
shown in Bottleship only, because it can quote a file. `not finished` and `cut short` mean the
change may be done, part done or still going. After any of these, look at the stack.

**Hidden values.** Each time Bottleship asks to see one:

```
Bottleship asked to show the hidden value of the variable API_TOKEN in web: done
```

`done` means Ghostship read the value to give it to Bottleship.

**What the machine allows.** Each change Bottleship asks for, and whether it came with the
machine's own code or a passkey:

```
Bottleship asked to change what this host allows, with the host's code: on: logs; off: update; now allowed: stats, containers, logs
Bottleship asked to change what this host allows, with a passkey: refused (only this host's own Ghostship code turns "update_ghostship" on or off, not a passkey)
```

These three kinds of line hold names only: never a value, a file's text, a code, a key or a
program's output. A stack, file, container or variable name that couldn't be a real one is not
printed as it came. A word for the allow list that Ghostship doesn't know is quoted in its refusal,
cut to 20 characters.

The log has other lines too, such as starting, stopping and updating containers and system
services, changes to disks, the network and accounts, files copied for an import, and wrong codes.
Not everything Bottleship asks for is logged, and some things only when they went through. The log
is on the machine, so it is no proof against someone who already has root there, and
`stack_write` with `stack_powers` gives Bottleship's admins just that.

Docker keeps a container's log only as long as the container: when Ghostship is made again, for
example by an update, its log starts empty. To keep the older lines, send the engine's logs to the
machine's journal or another place.

## History

Bottleship keeps every reading for 7 days, hourly figures (averages and highs) for 30 days and a
daily summary for 90 days, for the graphs. The 30-day charts start with what was kept when this was
installed, and have the machine's totals only, not each interface or disk. Only admins see them.

## A host health tile on a dashboard

On a dashboard's page, **Add a tile**, choose **Host health** and pick the host. The tile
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

`docker exec ghostship ghostship status` says whether it is paired and what it may do, and, with
`containers` allowed, whether its account can open the container socket (or what it found when it
can't, and then exits with an error).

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

## The Hosts page

Hosts opens as a **table**, one row for each machine, with its services, its Ghostship version and
two buttons: the bell (alert limits, in a panel over the page) and **⋯** (that machine's
settings). **Cards** show the same machines as rings for processor, memory, disk and heat (each
judged by that machine's own limits), a strip of 24 blocks for how busy it was each hour of the
last day, and a line counting its containers. **Needs attention** lists what is wrong now, worst
first, each with a link to the machine.

A machine that went quiet is dimmed and says when it was last heard; its rings show "Not known",
never a level or 0 %. Every ring says its state in words and a shape (● OK, ▲ Warning or Critical,
○ Not known), never colour alone.

## A machine's page

The name, one strip of facts (up or down, up time, system, processor, memory, and after a second
step its address), the time range, **View**, **Alerts** and **⋯**. Ranges are 1 hour, 12 hours,
24 hours, 7 days and 30 days. **View** picks the average or the highest of each stretch, one or two
charts a row, and tabs or everything on one page.

- **Core**: processor, memory, disks, network, swap and load, with what each container used
  stacked beside the machine's own. A box filters those by container name.
- **Network**, **Disk**, **Sensors and GPU**: the same, by interface, disk and sensor; the Disk
  tab also stacks each container's disk speed.
- **Containers**: this machine's containers, the same list as the Containers page.
- **Services**, **Drives**, **Traffic**.
- **System**: the machine itself ([The host itself](#the-host-itself-the-system-tab)).

**⋯ → Pick a stretch of time** opens the graphs for any window in the last 7 days, or 3 months of
daily figures. The host name and Ghostship's version show only after a second step.
