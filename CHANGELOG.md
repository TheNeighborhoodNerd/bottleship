# Changes

## 0.0.4 (2026-12-16)

### Updating from 0.0.3

- Make a backup first (Settings → Backups). Your data is updated by itself at the first start.
- **Update Ghostship on every host too.** On a host with Podman, change its file as
  `docs/GHOSTSHIP.md` says (the socket's folder instead of the single file), so it finds Podman again
  after Podman restarts.
- A website that isn't open to everyone may show fewer table values than before: see "Tables on
  websites" below.

### What's new

- **Home and Containers are no longer items of the left menu.** The logo leads to Home; Containers is under Settings → Containers and on each host's page. A menu saved with them loses only those two and keeps its order. A member with nothing to choose no longer sees an empty menu table on their account page.
- **A whole-project review's findings fixed.** An app link on a line (Sonarr's and Radarr's "open this in the app") is the app's home address, so only admins get it, also on a public board. Opening the join page's form with a made-up code shows nothing about the server (no about text, no rules) and counts as a wrong try. The setup script refuses a folder, its sites folder or its admin folder that is a link, and undo takes such a link out without following it. `ghostship pair -` reads the code from standard input, and the setup script uses it, so the code is in no process list. Changes to the join page's about text and rules, the privacy page's own text, and a group's start page are in the activity log (the texts are not). One address can add at most 2,000 new visitors a day to the visit counts, so it can't fill the day's room. Checks are kept a week, as the public status page's past incidents say (the two days before were too few for it).
- **Tables on websites: a security review's findings fixed.** *This changes what some private sites show:* `{{bs:table.field}}` on a website is now filled only when everyone who may open that website may also see the table (the table is open to everyone, or has the same access as the site), not by whoever is looking; an admins-only table never is. Before, whoever could put a page on a site could read an admins-only table through an admin who opened it. A table set to "signed-in people" no longer fills a site for one group or rank. Also: a page of unfinished `<bottleship-block` tags no longer makes reading it slow, a tag longer than 4,000 characters is no tag, the tables drawn into one page may add up to 4 MB and a list or cards draw a table's first 300 rows, tables are no longer copied again for each tag, filling happens off the threads that answer requests, `/data/<table>.json` and placeholders say nothing while the table's plugin is off, a filled private page keeps `no-store`, switching incoming notices on or off asks for the password and is written in the activity log, and full-screen own HTML pages get their table tags filled.
- **A table shown as a chart** no longer makes the whole page scroll sideways.
- **Status opens fast with many checks**: it read every result kept to show the last 48 of each; with 200 checks that took over a second.
- **Passkeys use a maintained library in the browser, and offer themselves on the sign-in page**: the browser part of passkeys is now SimpleWebAuthn's (kept in Bottleship, no download from elsewhere) instead of our own conversion code. Passkeys that are already added or made for another address now say so, instead of "didn't work". When Bottleship is online, the browser also offers your passkeys on the username box (passkey autofill): pick one and you are signed in without typing a name. It keeps doing so on a page left open. New passkeys ask to be kept on the device or account so this works; passkeys added before still sign in by typing the name first.
- **Ghostship follow-ups from the live check**: a paused or stuck Docker or Podman is reported as "not answering in time" after 20 seconds, not minutes (or never). The rootless Podman steps now make the folder for the file and say that the account's own D-Bus session is needed (`dbus-user-session` on a fresh Debian). The Docker stacks guide gives the user the image runs as (65532), not a command the image can't run. Removing a quadlet stack clears its stopped units' failed state before the files go, so root Podman's permission rule allows it and nothing stays listed as failed.
- **Ghostship finds Podman again after its socket restarts**: the quadlet files now give Ghostship Podman's socket folder instead of the single socket file, which a restart leaves behind (Ghostship showed no containers until it was restarted). On rootful Podman the setup also opens that folder to Ghostship's group each time the socket starts, because Podman makes it root-only. Settings → Hosts says how to change an existing file. Docker is as before.
- **Containers say why they can't be read**: a missing socket, a socket Ghostship may not open, a socket nobody answers on and a socket that answers too slowly are named in plain words with what to do, instead of "Error in the hyper legacy client: client error (Connect)". Ghostship also looks for a socket that was missing when it started again every round.
- **Jellyfin sign-in follow-ups**: an account Bottleship makes in Jellyfin for a member ("Bob Jones" becomes "bob jones" there) is no longer listed as a name clash with that member in the next Jellyfin import; it counts as already here. Pressing **Sign in with Jellyfin** after Jellyfin was disconnected now says on the sign-in page that signing in with Jellyfin is switched off, instead of showing the page again without a word.
- **Uploaded websites are read the way a browser reads them** when looking for what they load from other sites: embeds meant for browsers without scripts wait for a click too, and words typed in a text box or title are left alone.
- **DNS checks ask for more**: a name's IPv6 address, the name it points to, its mail or its text records, not only its IPv4 address, and a check can say what the answer should contain. Uptime Kuma's DNS checks of these kinds are imported too.
- **"Keep it local" and "click to load" read untidy pages right**: a copied stylesheet or script could be refused by the browser when its tag held a `>` or was spread over lines, pictures with commas in their address were missed, and a space before an embed's address broke the page.
- **An IPv6 address needs its brackets**: `http://fd00::5:8080` was read as machine `fd00::5`, port 8080, which is a guess. App connections, tiles and the new-version check now refuse it; write `http://[fd00::5]:8080`.
- **Tables read spreadsheets saved with `;` between the cells**, as Excel does where the decimal sign is a comma, with amounts like `1.234,56`. A number that could mean two things (`1,234`) is refused, not guessed.
- **More of a Homarr board comes over**: countdowns were left out ("there is nothing in it"), and notes lost their italics, strike-through, links and numbered lists.
- **The Hosts item on a dashboard** calls its Online column "State", not "Host".
- **News feeds show a line of each story**, under its title.
- **A host shows its own name**: in a container, Ghostship gave the container's id as the host's name, which the pairing page asks you to check.
- **Page access never leaves a change out unseen**: a very long table was cut off and still said "Saved", and one dashboard that couldn't be changed stopped the ones after it.
- **Security review of what comes from outside**: an app's SVG icon could hide parts from the check on how much there is to draw, and keep a processor core busy or stop Bottleship; "Keep it local" took hours on a stylesheet made to be slow; a table's download could hold a formula where lists are separated by `;`; and removing a member with a space in their name didn't lock their mailbox.
- **Easier to read and to use on a phone**: the chosen filter, choice and mail service have enough contrast, and so do the calendar's days of other months; Settings → Apps, Dashboards and the network's Workloads no longer make the page scroll sideways on a phone, the alerts panel stays on its screen, and a device reached with the keyboard on the network map is brought into view.
- **More in the top bar is gone when nothing is in it**: with room for every page it opened an empty box.
- **The network map zooms smoothly on a trackpad**: a small movement jumped straight to the closest or farthest view. The map can't be dragged out of sight any more either.
- **A dashboard fits a phone again**: its name, buttons and the key to the lights go on two lines instead of past the edge of the screen. A group's heading no longer has an empty band above it there, and the name is whole while editing.
- **The preview of a Caddyfile change works for large files**: past about 2,000 changed lines it showed everything as removed and added again.
- **App tiles show their icons bigger, as Homarr's do**: the name on top and the icon filling the rest, at every tile size. Imported apps are square tiles (one cell on a phone). On dark pages icons have no white plate any more; a logo too dark to be seen there (GitHub's, Radarr's) gets a light copy that keeps its colours. The import's table fits its last column.
- **Usernames with spaces, from Jellyfin**: while Bottleship is connected to Jellyfin, a username may have one space at a time between words ("John Smith"), in the Jellyfin import, Sign in with Jellyfin, the join page and Add user. "John Smith" and "JohnSmith" count as the same name, and sign-in forgives extra spaces. The import tidies doubled or end spaces and lists them before you say yes. Apps that don't take spaces get `john_smith`.
- **Every theme fits the new frame**: Default's light side is a darker grey, its Status icon is always red, and Rainbow Vomit's unicorn is back. Starship is off the theme list until 0.0.5; a site already using it keeps it.
- **Security review fixes**: reports go to Forgejo by themselves only when Forgejo has just said the repository is private; an `@name` in a report's title notifies nobody; one member's report pictures can take up 25 MB at most; only the Admin can set or remove the Mastodon key; and the privacy notice now covers reports and Forgejo.
- **SVG icons and Homepage's `mdi-` symbols** (#512): an app whose own icon is an SVG now gets it, drawn once as a plain PNG; the SVG itself, which can carry scripts, is never kept or shown. A Homepage file's `mdi-…` names (with their colour, if given) become the same symbols, built into Bottleship, so nothing is downloaded for them. See `docs/IMPORT.md`.
- **Internet history chart, like the router's own** (#517): a small Internet panel beside the chart, download and upload lines with the amounts at the left, latency (milliseconds at the right) and packet loss when a Status ping check is set up (an outside host is followed if there is one), a 1h / 1D / 1W / 1M switch, a status strip under it (online, slow or lossy, offline) with its key, and a hover readout with the average and peak of each. Pressing the chart, or the arrow keys on it, shows the map as it was then, for any of the four times.
- **Kill, pause, resume, rename, remove and run a health check** (Portainer-level container management, C5): a container's page offers each only when it makes sense (Stop and Kill for a running one, Resume for a paused one, the health check only where the container has one), and the bulk bar has Kill, Pause and Resume. New allow words `kill`, `pause` (resuming comes with it), `healthcheck` and `rename`; `remove` now covers single containers too. On a quadlet, Kill goes through systemd and rename and remove are refused with a pointer to Stacks; remove needs a stopped container, and only removes its unnamed volumes when ticked (named volumes are always kept). The health check is Podman's own (Docker has no call for it). Only sent to a Ghostship that knows them (`more_actions`); every one goes in Settings → Activity.
- **Containers list extras** (C5): every container card has quick links (Details, Stats, Logs, and Console where the machine allows each). Choose how many show to a page (10, 25, 50, 100) and which facts each card shows (status, CPU and memory, image, ports); the address keeps the choice. The live controls gain a refresh choice (off, 10 s, 30 s, 1 min), kept in your browser.
- **Your own app templates** (C5): beside the built-in templates, **Your templates on this machine**: write one (same form as the built-in ones, with `{{key}}` fill-ins), or use **Save as template** on a stack's page. Saving from a stack leaves the `.env` files out and turns the values it recognises as secrets (secret-sounding names, addresses with a login, block values, Kubernetes `name`/`value` pairs) into password fields, made new each time. It is best effort, so the page asks you to check the files; a Kubernetes Secret file is refused. Templates are kept as files on the machine you choose, never in Bottleship.
- **Copy a stack to another machine** (C5): a stack's page gains **Copy to another machine**. Pick the machine and a name; the files open on that machine's own review page, checked against what it allows, and nothing is written until you write it there. Compose stacks go to Docker machines and quadlet stacks to Podman ones. `.env` files stay behind and recognised secrets are left empty unless both machines allow showing hidden values; a Kubernetes Secret file stops the copy.
- **Images** (C5): with the new allow word `images`, a machine's Images part can download an image (using the machine's own registry logins), search Docker Hub, give an image another name, and download any image as a `.tar` or upload one (up to 8 GiB; the upload asks you to confirm it's you first). A container's Details tab gains **Save as image**. Every one of these is logged.
- **Engine events** (C5): with the new allow word `events`, a machine's storage bar gains **Events**: what happened to its containers, images, volumes and networks in the last hour, then new events every 5 seconds while the page is open (like the logs). Filter by kind, search by action or name. Only each event's time, kind, action, name and image leave the machine.
- **Add volume and Add network** (C5): with the new allow word `storage_create`, a machine's Volumes and Networks parts have a folded form. A volume takes a name, labels and the local driver's options; a folder of the machine is only allowed inside its bind roots (or with `stack_powers`), checked on the machine. A network is bridge, macvlan or ipvlan, with subnet, gateway, address range, internal and labels; macvlan and ipvlan need the interface they sit on. The engines' own networks can't be made or removed.
- **Engine page** (C5): a machine's Containers · Images · Volumes · Networks bar gains **Engine**: whether it is Docker or Podman, its version and API version, the system and kernel, whether it runs rootless, its storage and logging drivers, control groups, data folder, security options, container and image counts, processors and memory, and disk use by images, containers, volumes and build cache. Read only, with the usual `containers` word.
- **Container console** (Portainer-level container management, C5): a running container's page has **Console** where the machine allows the machine-only word `console`. It opens a terminal in the page: a shell (`/bin/sh`, `/bin/bash`, `/bin/ash`) or another command, as a chosen user, or attached to the container's own process. It needs two-step and your password, and only one per admin per container is allowed (at most 4 on a machine). It closes after 15 minutes without typing, or when your sign-in ends. Opening and closing go in Settings → Activity; what is typed or shown is never logged or kept. The terminal is xterm.js 5.5.0 (MIT), served from Bottleship itself; it is the only admin page that needs JavaScript.
- **Add, duplicate, edit and recreate containers** (Portainer-level container management, C5): a machine's Containers tab has **Add container**: image, command, ports, volumes and folders, environment, labels, restart policy, networks, limits, and a separate part for what gives power over the machine (privileged, devices, capabilities). On a Podman machine where Bottleship writes stacks, it becomes a `.container` file shown in Stacks' review, so systemd runs it and it starts again after a restart. Elsewhere, with the new allow word `create`, the engine makes it; anything with power over the machine is listed for a second press and needs `stack_powers`, and folders must be inside the machine's bind roots. A container's Details tab has **Duplicate**, **Edit** and **Recreate** (with or without downloading its image again): Edit and Recreate make it again in its place the way an update does, and put the old one back if the new one doesn't start. Hidden values are never put on the page: they are copied on the machine. Quadlets are changed through their file. Outcomes go in Settings → Activity, with the update alerts if one is put back or broken.
- **Show a hidden value** (Portainer-level container management, C5): where the machine allows the new machine-only word `console`, each hidden environment variable and label on a container's Details tab has **Show**. It asks for your two-factor code or a passkey, shows that one value on a page the browser doesn't keep, and Settings → Activity names the variable, never its value; Bottleship's database never holds it. A protected container's values stay withheld.
- **A container's processes** (Portainer-level container management, C5): with the new allow word `processes`, a running container's Stats tab lists what runs inside it (the engine's `top`), sorted by any column and searched, with command lines hidden like log lines. A stopped one says it has none.
- **The engine's own answer for a container** (Portainer-level container management, C5): a container's new **Inspect** tab shows everything the engine says about it, as a folding tree or as indented text, with secrets hidden by the same rules as Details at every depth (environment lines, labels, commands, health checks, addresses with passwords; a container's `ghostship.hide-env` names too; a protected container's environment and labels withheld). Hidden on the machine and again in Bottleship; an answer too big for one message has its long values and lists shortened, and says so. Needs `inspect`; opening it is logged like Details.
- **Change a running container's restart policy and networks** (Portainer-level container management, C5): with the new allow word `reconfigure`, a container's Details tab sets its restart policy (never, always, unless stopped by hand, only after a failure) and connects it to a network or disconnects it from one, without recreating it. A quadlet's are in its file (Stacks); a container on the machine's network or another container's can't join or leave networks; disconnecting the only network a container has asks first. Logged in Settings → Activity.
- **Pods** (Portainer-level container management, C5, from the Cockpit study): a Podman machine's Containers tab lists its pods, each with its containers under it (the pod's placeholder container is never shown), its ports, and Start, Stop, Restart and Remove as they fit its state. A quadlet pod is started and stopped through systemd and never offered Remove (its `.pod` file is in Stacks); removing a pod first lists the containers that go with it. Needs `pods` and the action's word; logged in Settings → Activity.
- **Thingport shows more** (Homarr parity): its newest models, today's featured model and how much was done in the last year, beside the library numbers. A read's path can now ask by day (`{day:0}`).
- **Pods** (Portainer-level container management, C5, from the Cockpit study): a Podman machine's Containers tab lists its pods, each with its containers under it (the pod's placeholder container is never shown), its ports, and Start, Stop, Restart and Remove as they fit its state. A quadlet pod is started and stopped through systemd and never offered Remove (its `.pod` file is in Stacks); removing a pod first lists the containers that go with it. **Add pod** opens Stacks with a `.pod` file to fill in where Bottleship writes stacks, so the pod starts again with the machine; elsewhere, with the new allow word `create`, Podman makes the pod directly with the ports you give. Needs `pods` and the action's word; logged in Settings → Activity.
- **Archive Team Warrior** (Homarr parity): connect a Warrior's address and App news shows its status, project, items in progress, finished and failed, download speed and broadcast message. A read listens to the Warrior's own websocket for 2.5 seconds, reads at most 1 MB and 256 KB a frame, keeps at most 200 items and goes through the same address check as every other read; plain `http://` only. Homarr's Warrior item imports as that connection.
- **The rest of Homarr's items** (stock price, Minecraft server status, latest releases, Wazuh): four more apps that can be connected and shown in App news. A stock symbol, a Minecraft server's name or a GitHub `owner/repo` is the connection's key and goes into the address (a new built-in-only sign-in, `path`, that refuses anything but plain characters); Wazuh signs in with a Basic-auth request and no body (`basic` on the `login` sign-in). Homarr's items of these kinds import as App news items with their key; Bedrock servers and releases from places other than GitHub are named as not carried over. The stock price comes from Yahoo Finance's public chart address, which isn't an official interface and may change; the game server status from mcsrvstat.us; releases from api.github.com. Each is a connection you add on purpose. The timetable (search.ch's stop board, key = the stop) came with them. Archive Team Warrior came after (below). Not built: Homarr's assistant.
- **Scheduled container jobs** (Portainer-level container management, C4): Settings → Containers → **Scheduled jobs** offers two kinds per machine, and only two: **Remove unused images** (every day or every week) and **Update in the window**, which queues every container with an update available for the machine's update window. Both run inside that machine's update window, once per opening; a machine without one says so, with a link to set it. Each choice is only offered where the machine allows `prune` or `update`. Runs are logged as "Scheduled job"; a failure raises the new alert **A scheduled job failed**. New table `container_jobs` (migration 178). See `docs/GHOSTSHIP.md`, "Scheduled jobs".
- **Stacks: deploy from Git** (Portainer-level container management, C4): a stack in Bottleship's own folder can follow a branch of a Forgejo, Gitea or GitHub repository, either when the Git host's webhook says (`/hooks/stack/{id}`, signed like Git publishing's) or every 5, 15, 60, 360 or 1440 minutes. Bottleship takes only the stack's files directly in the chosen folder (at most 16, from a branch archive of at most 16 MiB), never runs anything from the repository and never builds images; files only on the machine (a template's `.env`, say) stay. The first version waits for **Approve and deploy** on the review page. Later ones deploy on their own and are put back if they don't start, unless they ask for more power than the approved version, fail the checks or can't be converted (compose in Git on a Podman machine is converted on each deploy). Then they wait, and the new alerts **Stack update put back** and **A stack update waits for you** say so. Each check and deploy is logged as the admin who set it up; once they're no longer an admin, nothing deploys on its own. Off with Git in Optional features. New table `stack_git` (migration 177).
- **Stacks: write, deploy, undo and remove quadlet and compose stacks** (Portainer-level container management, C3): a machine's new **Stacks** tab and **Machines → Stacks** list the stacks Ghostship can see, grouped as Bottleship's own, others', pods, compose and loose files, with the account each rootless one runs under. Each stack has a page with its units and, with the new machine-only allow word `stack_read`, its files in full (passwords included, so every look is in Settings → Activity). With `stack_write` and `stack_powers` (both machine only: writing stacks gives Bottleship's admins root on that machine, the same as Portainer, so only turn them on where you'd give them root) an admin can edit a stack or start a new one in Bottleship's own folder, or add one from **Add an app**'s templates; **Review changes** shows each file's changes line by line, what the stack may do (host network, the machine's folders, devices, extra powers), SELinux warnings with **Add :z** and **Add :Z**, and Podman's checks, before **Write and deploy** or **Write only**. Ghostship checks again, keeps the version before for **Undo last change**, reloads systemd through a polkit rule that allows only Bottleship's folder, and puts files back if Podman refuses one. On Docker, compose stacks are deployed by a short-lived, locked-down helper (the official Docker CLI image, pinned by digest; no network, read-only, never builds, never removes volumes). On Podman, **Convert to quadlets** turns a compose project into quadlet files, with notes and refusals shown first. The review still flags what would give a stack power over its machine (privileged containers, devices, the host's network, folders outside the stack's own and the owner's bind roots in `GHOSTSHIP_STACK_BIND_ROOTS`); stack names the machine's own services use (bottleship, caddy, docker, podman, systemd…) and names of other stacks and compose projects are refused; Ghostship checks the files on disk again before running them, and every write and action asks for your two-factor code or a passkey. New settings `GHOSTSHIP_STACKS`, `GHOSTSHIP_COMPOSE_STACKS`, `GHOSTSHIP_STACK_BIND_ROOTS` and `GHOSTSHIP_STACKS_HOST`; new tables `machine_stacks` and `stack_notes`, seat columns on `machines` and the machine's bind roots (migrations 174 to 176). See `docs/GHOSTSHIP.md`, "Stacks".
- **Updates across machines, several containers at once, an update window, and private registries** (Portainer-level container management, C2): **Machines → Updates** lists every container with a newer image waiting on every machine, and why one can't be updated, with **Check now** for each machine. Ghostship uses Podman's own check where there is one (or a small daily timer of its own on Podman 5, never Podman's own auto-update timer) and asks the registry for the rest. Tick containers on the Containers table, a machine's tab or the Updates tab and start, stop, restart or update them together: machines side by side, one container at a time on each, every action in Settings → Activity, and the run goes on if the page is closed. Each machine can have an **update window** (days, start time, hours) and **Update in the window** queues updates for it. With the new allow word `registries`, a machine keeps **registry logins** for private registries, added with the authenticator code; the password stays on the machine, never in Bottleship's database, logs or Activity. New settings `GHOSTSHIP_AUTOUPDATE_FILE`, `GHOSTSHIP_REGISTRY_AUTH` and `GHOSTSHIP_REGISTRY_HOSTS`. New tables `container_updates`, `update_windows` and `queued_updates` (migrations 172 and 173). See `docs/GHOSTSHIP.md`.
- **A page for each container, log search, and images, volumes and networks** (Portainer-level container management, C1): click a container's name anywhere to open its page. **Details** shows its image, command, ports, mounts, networks, environment and labels with secrets hidden (needs the new allow word `inspect`); **Stats** shows live numbers with Pause and graphs over time; **Logs** follows the newest lines, or searches a time window once with the matches marked, and downloads the same choice as a text file with secrets hidden. Open in Dozzle (from the same time) and Open in Grafana (a link template in Settings → Containers) when those apps are set up. A machine's Containers tab now starts with **Containers · Images · Volumes · Networks**: disk use, what each thing is used by, and why Ghostship keeps something (in use, named in a quadlet file, part of a compose stack, protected, built in). With `prune`, unused images and networks can be removed, all at once or one by one; removing unused volumes needs `prune_volumes`, which only the machine itself can allow, and the machine's name typed. Every look at details or logs, every download and every removal goes in Settings → Activity. The old logs page's address opens the Logs tab. See `docs/GHOSTSHIP.md`.
- **Unique visitors** (Stage 5 B): the Visitors page shows one estimate a day of how many different people came, usually within 2%. Only the day's number is kept: no list of visitors, no address and no code, and the key that makes the codes lives only in memory and changes at midnight, so nobody is followed from one day to the next and days can't be added up. A day with part of it not counted (a restart, or the Visit counts switch changed) says "partial"; a small day says "fewer than 5"; today's number is saved at midnight. New table `visits_unique` (migration 162), deleted after 13 months like the other visit totals.
- **Apps under a home-only address get their Caddy block** (#530): when Bottleship's own address is a home name (`bottleship.home`, `.lan`, `.internal`), the apps under such names were skipped when Bottleship wrote its Caddy blocks; they now get theirs. A home-only name is still never offered for publishing (Cloudflare). Hosted websites and other sites' domains still need public names.
- **An app's own icon, from its address** (#512): when the icon library has none, Bottleship asks the app itself for its favicon (it reads the app's home page for the icon it names, or tries `/favicon.ico`), on import and in the icon picker's new **Icon of an app or site** box. Only that one address is asked, so apps on your home network work too. A PNG, WebP, JPEG or an `.ico` with PNG pictures inside, up to 256 KB, is kept as a copy; a GIF or an old bitmap `.ico` is not. The picker says "app or site", never "website". See `docs/IMPORT.md`.
- **Devices say what they are, and what their SSH says** (adapted from Scanopy, see `THIRD-PARTY-NOTICES.md`): a device's page shows **Says it is** (printer, scanner, Chromecast or Google Cast, AirPlay, speaker, HomeKit, Philips Hue, Home Assistant, Matter, ESPHome, computer, Apple device, file sharing, screen sharing, SSH), found over multicast DNS by a Ghostship that sweeps, with only a fixed list of words kept and never text of the device's own. On My diagram a device nobody gave a type to is drawn as a printer, TV, storage or computer from it. **SSH says it runs** shows the one line an SSH server sends first, named by Rapid7 Recog's fingerprints (BSD-2-Clause; for example OpenSSH 8.2p1 on Ubuntu Linux 20.04), or the line as it is when Recog doesn't know it. New column `network_ports.greeting` (migration 164). See `docs/NETWORK.md`.
- **Ghostship's container engine, groundwork** (Portainer-level container management, C1 and C5): a new library inside Ghostship (`ghostship/engine`) reads and changes a machine's containers through the Docker or Podman API and, for quadlets, through systemd. Ghostship can now answer a container's details (secrets hidden before anything leaves the machine), live numbers for one container, a storage list with safe removal, a range of logs and pods. Allow words now fit up to 64 (migration 167).
- **Install guide: `catatonit` with Podman**: rootless Podman needs it to start apps grouped in a pod; the install step now installs it. See `docs/INSTALL.md`.
- **Machine pages wait for pairing** (2026-12-12): Machines, Containers and the Security menu items, their settings links and search results, and the dashboard's machine items stay out of sight until a Ghostship is paired (Containers until a paired machine allows containers, Security until one allows Suricata). The greyed menu items are gone. Settings → Machines shows a "Manage your machines and containers" card while nothing is paired, and Overview shows it once with "Not now". An old bookmark to a hidden page says how to pair. Removing the last paired machine says the pages are hidden and nothing was deleted. Bottleship now keeps each Ghostship's feature words, so a machine with an older Ghostship says "Update Ghostship on this machine to use ..." instead of offering a button that would fail. New column `machines.features` and table `ghostship_card_hidden` (migrations 165 and 166).
- **Network map shows traffic from the start** (#517): the "Show internet traffic" switch is on the first time you open the page (it remembers your choice after that), so the amounts on the links are there without finding the switch.
- **Internet history is a chart** (#517): the network page shows download and upload as two lines over 1 hour, a day, a week or a month (a week or a month averaged, with each point's peak), with the amounts at the left and a readout of the nearest reading when you hover; the up and down status bar stays under it.
- **Network map shows how much each link carries** (#517): with the traffic switch on, a busy cable gets its amount written on it in a size that stays readable however far the map is zoomed out, and hovering a link gives both rates and its share of the line to the world.
- **Network page uses the whole window** (#517): on a wide window the Map tab is two columns, the summary, tabs and filters in a narrow column on the left and the map filling the rest as tall as the window, like the router's own page; a narrower window keeps one column. The history bar's long "good" runs use the quieter blue and the Internet square the new accent.
- **Network page, easier to read** (#517): the map opens with names you can read (about 10 px or more) instead of shrinking a wide network until the names are tiny; drag to see the rest, and the Fit button still shows everything (a phone keeps the whole map to pinch into). A router, switch or access point that no source lists itself now counts as online when a device behind it was seen, so "Gear online" no longer says 0 of 5 beside twelve devices online.
- **Download my data includes your reports** (#518): the file now has the reports you sent (text, state, times, pictures by size) and the answers to them, never the team's notes or anyone else's reports.
- **Machines looks** (#519): on a machine's Overview, the Cyberpunk theme draws the processor ring as the large centre dial with the other three around it (plain rings on a narrow screen).
- **Tables on pages, safer** (#523): a table's line or tag shows nothing while the plugin it came from is switched off, as the plain block already did; and a page full of script tags is read quickly.
- **Root Podman steps** (#520): the setup steps make the polkit rules folder first, so they work on a machine that has none yet.
- **The visitor map's globe is drawn by cobe** (#517): Admin, Map shows a globe you can drag or turn with the arrow keys, with a dot for each country that had five or more visits (bigger dot, more visits), and a Globe or Flat map button. It uses cobe 2.2.0 (MIT), kept inside Bottleship and loaded from it, nothing from the internet. Countries with fewer than 5 visits are not on the globe and say "fewer than 5" in the table. Without a script or WebGL the page is the flat map and the table, as before. The "Turn the globe to" links are gone.
- **Status checks like Uptime Kuma, the last parts** (#521): Add a check opens on Web page; a web page check's address can be changed from its Edit page and its history, alerts, group and tags come with it; the guide describes every part (the form, Test, pause, edit, clone, delete, tick boxes, groups and tags, maintenance times, the pulse line, incidents, the import).
- **Before joining, steps for each app, and a start page** (Wizarr and Organizr): Users → Invites → Welcome guide has a "Before joining" box: a short text about the server, and rules that a new member agrees to with one tick (kept with the version of the rules; changing the rules asks only new members). Each welcome step can be shown to everyone or only to members whose invite gave them one app, and the progress line counts only a member's own steps. People choose a start page (a dashboard or an app they may open) on their Account page, and an admin can set one per group (Users → Groups); it is where they land after signing in or joining when no other address was asked for. A choice they can't open is skipped, and Home stays one click away. New tables `join_rules`, `join_agreements` and `start_pages`, and a column on `welcome_steps` (migrations 154 to 156).
- **Privacy notice, round 2**: Visit counts are a switch in Settings, General (off on a new install; an install that already counted keeps counting). Members are asked **Yes** or **No thanks** before their page views count, on the privacy page and their account page, and every page has a **Privacy** link at the bottom. Each sign-in to an account now keeps its address, device and way in for 30 days and its country for 365 (admins can shorten both, never lengthen), shown on **Your devices and places**. The notice lists what other apps on the server keep, added by itself when an app is found or connected; an admin can add "Members don't use this" with a reason but cannot remove the sentences. New tables `privacy_choices`, `member_places`, `privacy_app_marks` and the switch (migrations 154 to 157).
- **App news on the board**: the board's Add widget picker now offers App news, which shows what any connected app says about itself (all 67 apps, up to six to an item). Pick it, tick the apps, and it appears in place; the "Works with" filter and the "Needs a connection" marker now cover every app. Homarr's general items (stats, graphs, health, UPS, firewall and the rest) import as one App news item holding the connected apps.
- **Eight more apps**: PeaNUT (UPS), llama.cpp, OPNsense, pfSense, Tdarr, PatchMon, Thingport and Umami can be connected and shown on a board, and Homarr items for them (and for Home Assistant, Immich and the DNS blocker's controls) come across as each connected app's news. Homarr items Bottleship has no widget for are no longer turned into note cards: the import lists them as not carried over.
- **Widget picker says what needs a connection**: a widget that reads an app none of whose kinds is connected yet shows "Needs a connection" under its name.
- **Make your own (custom API)**: Settings → Integrations → Make your own turns a form (name, how the key is sent, the path to ask, where a list is, up to six values with their paths) into a normal integration for any app that answers with JSON. It goes through the same review as an uploaded file, uses an app connection for the address and key, and can't post, set headers or name a host. New table `custom_integrations` (migration 151).
- **Dashboard tiles**: an app's picture that can't be loaded (its icon was taken away) shows the app's letter instead of a broken-image box; pictures on dark themes sit on a soft light plate so dark marks (GitHub's) can be seen; a short card shows only whole lines; the weather's first line carries the sky icon; the widget picker can filter by service; Homarr's general stats items import as each connected app's news.
- **Finer board grid** (dashboard overhaul): a new board's Base layout has 20 columns (was 10), so a card can be sized in half steps; a kind's usual size doubles to match, so cards look the same. Existing boards keep their columns (Settings → the board → columns changes them). In edit mode the empty cells are now faint outlines that show a plus on hover; dragging across cells still sizes a new widget.
- **Reports inbox** (#518, part 3): lists for Open, Mine, Waiting, Finished and All with counts, a search (title, text, sender, number; `%` and `_` are plain letters), urgent and New first, a count of reports assigned to you on the menu, a question before a report is deleted, and "Delete finished reports after" (never to start, 90 days or 1 year).
- **Tables on pages** (#523): show a table as a list, cards, a calendar or a chart with `{{block events calendar}}` on a simple page or one `<bottleship-block>` tag in an own HTML page (only tables open to everyone). Each table has copy-ready lines, the AI rule sheet explains the tag, and Events, Goals and Opening hours can be made ready-made.
- **Pictures on reports** (#518, part 6): add up to three pictures to a report. They are drawn again when saved so hidden details are removed, shown only to the sender and admins, never sent out, and deleted with the report.
- **Reports to Forgejo** (#518, part 5): connect a Forgejo repository under Settings → Reports (the Admin only, with two-factor), and send a report as an issue after a preview. Closing the issue closes the report and the other way round. Automatic sending is off by default and refused for a public repository.
- **Reports by email** (#518, part 4): new reports and answers are emailed to admins with a confirmed address, and members can choose email about their own reports. Mail that can't go out is tried again for a day. Settings → Reports has the two switches.
- **Building a dashboard happens on the dashboard.** Press any empty square, or drag across several,
  and choose what goes there: you see it in place before you add it. A card's settings open beside
  it and it changes as you type, every change can be undone until you save, and apps and links are
  added the same way. On a phone: hold a card to drag it, tap it for its settings. Boards now have
  the whole width, with the menu as icons.
- **Machines shows cards** (#519, parts 1 to 3): a card for each machine with rings for processor,
  memory, disk and heat, a strip for when it was busy, what needs attention, and every container as
  a tile. A machine that went quiet is dimmed with its last-heard time, never shown with old
  numbers as if live. The table is still there as **List**. A new **Usage** page shows one machine's
  numbers and graphs in folding groups, with one marker across all graphs.
- **One machine has tabs** (#519, parts 4 to 6): Overview, Containers, Services, Drives, Usage,
  Network and Alerts, each a real link that works without a script. Drives get a verdict in words
  (Healthy, Watch this drive, Failing, Not known) with bad sectors and how many are new this week.
  Usage can show three months from the daily summaries. An empty tab says what is missing and how
  to turn it on. The Machines pages refresh their numbers every 10 seconds, with Pause, and stop
  after ten minutes with nothing touched.
- **Found apps: Scan now and Add now** (#522): the Found list has a Scan now button with when the machines last
  sent their containers, and apps that need no key (like Pi-hole) are added in one click. Apps that need a key
  still open the form.
- **Setup steps for every way of running apps** (#520): the pairing page now asks "How do your apps run?" with
  a way to find out, and has steps for Podman as root (a user of its own, a narrow permission to restart quadlet
  services, and a ready quadlet file), Podman as your own user, and Docker. Quadlet folders are now read, so
  stopped quadlet apps still show.
- **Containers can be a table** (#519/#520): on the all-machines Containers tab, choose Table for one row each
  (container, machine, state with health, image, processor) with columns you can sort; on a phone each row
  becomes a small card. Tiles stay the default.
- **The status page lists previous incidents** (#521): under the checks, each stretch a listed check was down
  in the last 7 days, newest first, with how long (or "still down"). Names only, never addresses.
- **Graphs can be zoomed** (#519): on a machine's Usage tab and on the Usage page, drag across any
  graph to zoom every graph in to that stretch, or pick a From and To by hand (up to a week back, at
  least five minutes). It works without a script through the form. The marker across all graphs now
  also shows on the Usage tab.
- **Machines looks across all machines** (#519, task 7): the Machines page has Machines, Containers and
  Usage. Containers shows every container on every machine with search and filters that work without
  a script. Usage shows the busiest containers (by processor, memory or network, for a day, a week or
  three months), the busiest time of day and which disks are filling up.
- **Map page** (#517, part 1): Admin → Map shows visitors by country on the world map that ships inside Bottleship, with a table of every number. It uses the Visitors page's own totals, so nothing new is kept and nothing is sent anywhere.
- **My diagram on the Network page**: arrange your devices by hand on a canvas, choose how each is
  drawn, and see each one's state live. Drag, use the arrow keys, or type positions. See
  `docs/NETWORK.md`.
- **Visitors page looks like a modern analytics page**: number boxes with up or down against the period before, a bar graph, panels for pages, sources, countries and devices, and click any name to narrow the graph and numbers to it (one filter at a time: Bottleship still never keeps who did what together).
- **App connections finds your apps** (#522): the apps running on your connected machines are listed at the top, with Add (fills the form in) and Hide. Nothing is added or sent without you; manual adding stays.
- **General settings redesigned** (#524, parts 1 and 2): every setting is out in the open with its switch or box beside it, one Save for the page (a bar shows when something isn't saved), no more Change links on this page. Saving writes and logs only what changed.
- **Reports are a conversation** (#518, parts 1 to 3 in part): members open each of their reports, read the replies and answer back; new states (working on it, needs an answer, won't be done); a question kind; admins can add team notes members never see, hand a report to an admin, and mark it urgent. The button says **Report a problem** everywhere.
- **Tables get more** (#523): fields that are a choice from a list, long text, and "must be filled in"; search, sort and filter on a table's rows; and spreadsheets: download any table as CSV, or add rows from a CSV file (all or nothing; a value that looks like a formula is made safe on the way out).
- **Users table: search, sort, pages and a Registered column** (from Organizr's Manage Users). Find people by name or email address, click a heading to sort, choose how many to a page. Works without a script.
- **Welcome guide for new members** (from Wizarr's wizard): an admin writes up to 20 steps (Users, Invites, Edit the welcome guide), and a person who joins with an invite sees them one page at a time, with Back, Next, Skip and an optional button to an app. Works without a script.
- **The network map is drawn like UniFi's topology** (f167): the internet at the top, then the router,
  switches and access points, each device under the one it connects through. Drag, zoom, fold a
  branch. The old list is still under it and is all you see with JavaScript off.
- **Show internet traffic**: how much each device uses, not only which one. Each link is two lanes
  (download blue, upload violet) that grow thicker and move faster with use, with the numbers in
  words, a card for the internet's own rate, and a "Who is using the internet" ranking that lights up
  the path to a device. Updates every five seconds from a UniFi OS console.
- **Network history** (off until you choose days, Settings → Network): a last-24-hours bar under the
  map marks when devices went away or came back; press it to see the map as it was. It stays on your
  server, with a button to forget it all.
- **One command sets everything up** (#513): Bottleship, Caddy and Ghostship, connected to each other,
  on Debian or Ubuntu with Podman or Docker. It shows every change and asks first, puts everything
  back if something fails, and can take it all out again. See `docs/INSTALL.md`.
- **The Proxy page says why it can't reach Caddy** (#513), and says so when a site in your Caddyfile
  already has Bottleship's address. Connecting through Caddy's control file works with Caddy 2.8 too.
- **Bottleship can edit your Caddyfile** (#515), once the file lets it (the setup command does that): add,
  change and remove sites, edit it as text, reformat and organize it. You see each change first, Caddy checks
  it, and you can go back. See `docs/CADDY.md`.
- **Sites already in your Caddy are added by themselves** (#515), for admins only until you choose
  who may open each one.
- **High-risk changes ask for a two-factor code or a passkey every time** (#514), such as going
  online, downloading a backup, installing a plugin or making a Co-Admin.
- **The What's new window closes and stays closed.** After Got it or Esc it came back as a box on the
  page until a reload. It is also bigger, so on a computer its notes fit without scrolling.
- **The Dark Reader extension leaves Bottleship alone.** It turned QR codes dark grey on black so no
  phone could scan them, hid Gothic's painting and made words hard to read. Bottleship has its own
  dark looks, under Settings → Look.
- **An Import page** (#481): Settings → Server → Import brings apps and tabs over from Organizr,
  Homepage or Homarr. Organizr's tabs now go to the menu unless you choose a dashboard. The Users
  page gets the Jellyfin and Plex import buttons.
- **A shorter Users page** (#504): one line a person, Save only on a row you changed, and Email
  address, time limit and Delete in a menu.
- **Importing people asks first.** It shows how many people it would add (and skip, or sign out)
  and waits for your yes, then shows a progress bar.
- **Gothic has a new woodland**, painted in layers: the fog and the flying bats go behind the near
  trees, the moon stays clear of the menu, and the torn edges are quieter. Wraith, a blue colour
  set, replaces Candlelight; anyone using Candlelight goes back to the site's colours.
- **Screen readers hear how it went.** After a form is sent, they start at what needs fixing or at
  the Done message; before, only the page's title was read (#432).
- **Rainbow Vomit's unicorn, Gothic's bats and Punk's ransom-note headings show in Safari**, which
  ran the page's script before the theme's styles had loaded.

### Changed

- **Ghostship's file for rootless Podman now has `SecurityLabelDisable=true`.** On machines with
  SELinux (Fedora, RHEL, Rocky, Alma…) Ghostship couldn't start as given: SELinux kept it from Podman's
  socket and from writing its stacks folder ("can't write (check its owner)" or "Socket not found").
  Ghostship drives your account's Podman, which can already do anything your account can, so SELinux's
  confinement held nothing back there; Portainer is run the same way. Where SELinux is off the line
  changes nothing. If you set Ghostship up with Podman before, add the line under `User=%U:%G` in
  `~/.config/containers/systemd/ghostship.container`, then `systemctl --user daemon-reload` and
  `systemctl --user restart ghostship`. Tried on Fedora 45 (Podman 6.1, SELinux enforcing).
- **Bottleship's own web address may be a home name** (`bottleship.home`, `.lan`, `.internal` and so
  on) on Settings → Proxy. It is saved with a warning instead of being refused, for homes that serve
  it with Caddy's own certificates and only their own DNS (Pi-hole). Websites still need public
  names; the app blocks Bottleship writes for Caddy now follow the same rule as the address (#530).

### Fixed

- **Rainbow Vomit's top bar sparkles** instead of looking like TV static: real four-pointed sparkles,
  some of them twinkling. Its buttons, menu and count badges no longer have specks over their words.

## 0.0.3 (2026-12-09)

### Security

From a security review of 0.0.2 (2026-12-08). **Start 0.0.3 with a fresh data folder**: there is no
upgrade from 0.0.2 data for this release. If you ever forwarded port 8585 on your router, close it
first.

- **A setup code for new installs.** A fresh Bottleship prints a one-time code in its log, and the
  setup page and the first-run restore ask for it, so nobody who can reach the port can claim the
  Admin account. Lost it? `bottleship setup-code`.
- **Never forward port 8585.** A warning on the setup page, in the log and in the install, quadlet
  and FAQ pages, and a notice on the overview when every visitor seems to come from the container's
  gateway address (the Podman 4 default), with the fix (`Network=pasta`, or Podman 5).
- **Nobody can lock an admin out of signing in** (#498). Admins with two-factor are no longer
  stopped by someone else's wrong passwords; passkeys and sign-ins from home skip the account's
  limit. Wrong two-factor codes have their own count: two free, then a wait that doubles with each
  miss, up to an hour, and the third miss emails the owner that their password may be known. A new
  **Strict account limits** switch (Settings → Proxy, Home network tab) makes home count like
  anywhere else, for setups where "home" can't be trusted. On the server, `bottleship unblock` and
  `reset-password` always get an admin back in.
- **Home-screen icons are stricter** (#499): a file named like an icon (`icon-final.png`) no longer
  opens without sign-in, and each app has a switch to turn the icon exception off.
- **serde_json 1.0.157** for three known flaws (#490), in Bottleship and Ghostship.

### What's new

- **Ping checks** on Status, beside TCP and DNS: **Add a check → A machine (ping)**, for a switch, a
  printer or a camera with nothing else to ask. It is up when the machine answers a ping. Bottleship
  uses Linux's ping socket for programs that aren't root, so the container needs no extra rights.
  Docker allows it as it is. **Podman needs one new line** in `bottleship.container`:
  `Sysctl="net.ipv4.ping_group_range=65532 65532"` (in the install guide now). Ubuntu 24.04 also
  needs a one-time setting on the computer itself (in the uptime guide). Where pings aren't
  allowed, the form says so.
- **The Uptime Kuma import brings ping checks over** as ping checks, instead of leaving them out.
- **What's new after an update** (#491). The first time each person opens Bottleship after an
  update, a short "What's new in version 0.0.3" window says what changed; **Got it** (or Esc) closes
  it until the next version. Admins and Co-Admins also see a **For admins** part. Someone who
  skipped versions sees up to three at once. **What's new** in the account menu shows every
  version's notes. It can be switched off for everyone in Settings → General, and by each person on
  their account page. Never shown on the sign-in, invite or setup pages, or on hosted sites. Without
  scripts it is a box at the top of the page.

### Themes

- **Default has a light side again** (#478): light grey, never white, for anyone who picks light or
  whose device is set to light. Dark stays as it was. App and menu colours are made darker on the
  grey where they need it, and Default gets the light/dark button like other two-sided themes.
- **Pirate, redone** (#478): a black-sailed ship under the moon, its flag and skulls, pages on an old
  sea chart, and a Captain's cabin colour set with the cabin's plank wall instead of open sea.
- **Gothic is a moonlit woodland**, painted for Bottleship: fog rolls along the ground, eyes
  open in the dark now and then, bats hanging in the branches fly a loop and come back when the
  pointer comes near, and a colony and a lone bat cross the sky. The moon shows tonight's real
  phase on the painted moon, and a faint veil behind the page keeps words readable. Each colour set
  turns the painting to its own colour. The castles, rose window and crow are gone.
- **Rainbow Vomit** (#478): new butterflies, in clouds at different depths, a new mirror ball, and a
  unicorn in the corner: poke it (or use the keyboard) and it turns queasy; poke it again and it throws
  up a rainbow in the colour set's colours. It never covers the page.
- **Punk** (#478): a flyer wall with circle-As sprayed, stencilled and stuck on, torn flyers, and page
  headings cut out like ransom notes (screen readers still read plain words).
- **Pride** (#478): dancers, a DJ, a march and a town.
- **Autistic Pride, redrawn** (#478): a cosy, quiet room under a neon infinity sign. Only the lamp's
  glow moves, slowly, and not at all with less motion.
- **App names fit their cards** in every theme.
- Gothic's woodland and Rainbow Vomit's unicorn were made by the project's owner. The other new
  pictures are public domain art. All are credited in `THIRD-PARTY-NOTICES.md`.

## 0.0.2 (2026-12-06)

The next alpha. Its theme is Ghostship at parity with Beszel and Scrutiny, together with the import
and icon work that was waiting for the next alpha.

### Ghostship

- **More readings**: swap, network and disk speed, use per container, each processor core, fans and
  batteries.
- **Busy alerts**: processor, memory, load and network, held for 10 minutes so a spike doesn't page you.
- **Alert limits for each machine**: warning and critical levels for disk, temperature, processor,
  memory, load and network; the standard limits when you set none.
- **Alerts for batteries running down**, storage pools and RAID arrays that aren't healthy, and
  network checks that keep failing.
- **Storage pools**: ZFS, btrfs and Linux RAID, read as files with nothing run.
- **Network checks from the machine** (`GHOSTSHIP_CHECKS`: port, web address, DNS), a heartbeat for an
  outside monitor and the count of waiting package updates, all set on the machine itself.
- **Limits** can be set for every machine at once, with the minutes a reading is held.
- **Graphs** for load, temperature, each disk and the busiest containers, over 1 hour, 6 hours, 24
  hours or 7 days.
- **Drive health** that leaves sleeping drives asleep, and eMMC wear.
- **Guides** for Unraid and TrueNAS SCALE (untested on those systems), and for showing a stand-in
  page when a whole machine is down.
- **A machines table** with disk, temperature, load and version, search, filter and sort, and a mark
  on any figure over its limit.

**Not built yet:** ping and certificate-expiry checks, fan alerts, hardware RAID cards, and Unraid's own
array state. The Unraid, TrueNAS SCALE and take-over guides have not been tried on real systems, and
the ARM image is untested until the dev Pi is available.

### What's new

- **Visitors' real addresses behind a Cloudflare tunnel** (#421). Through a tunnel, every visitor
  used to arrive as `cloudflared`'s one address, so one person's wrong passwords locked out everyone
  and "signed in from somewhere new" was blind. Settings → Proxy now notices the tunnel's address
  and offers to use Cloudflare's `CF-Connecting-IP` for visits from that address only. Anyone else
  sending the same line keeps the address Caddy sees, and tunnel visits still never count as at
  home. For your own Caddy blocks: `import bottleship_tunnel` and `{bottleship_visitor}`.
- **Cyberpunk boxes and buttons match the Neighborhood Nerd site**: the same four-step pixel corners, a
  stepped outline on cards, boxes and ghost buttons (brighter on hover), the violet gradient button in
  semibold, and no neon line under the top bar. The circuit-board background is unchanged.
- **Cyberpunk's circuit board is toned like the Neighborhood Nerd site**: the board's lines are fainter,
  the chips are drawn in the same lavender as the lines instead of bright violet, and the glows and the
  running lights along the foot are softer. The art is unchanged, and every colour set follows in its own colours.
- **Cyberpunk's circuit board can be set on the Look page**: how strongly the board lines, chips, glows
  and running lights show, and the chips' colour. The starting numbers are the site's own board, and
  Undo puts the last ones back like any other look choice.
- **Icons when you import apps** (#406): each app from a Homepage, Organizr or list import is matched
  to the icon library by its icon name or its own name, and the table shows the matched icon beside
  a box, ticked by default, to use it. An app's icon settings also take **a picture from a web
  address** (https, PNG or WebP, 256 KB or less, from the internet only), next to search and
  upload. Both follow the "download app icons" switch in General.
- **The import table fits** (#405): on a wide screen it shows every column instead of cutting the
  last ones off.
- **Install and update with `:latest`**: the Bottleship and Ghostship images are published with a
  `latest` tag next to their version tag, and the install guide pulls `latest`.
- **Every page can show your own HTML** (#464). Paste HTML, or upload one file or a zip, in a page's
  editor; it is shown inside the site's menu or full screen, always walled off from Bottleship
  (sandboxed: it can't see who is looking or change anything), with numbered versions and going
  back like subdomains.
- **Files from other sites are blocked unless you allow them** (#464), on pages and subdomains, so
  visitors aren't tracked by companies they never chose. The editor lists what was blocked; allow
  one site at a time after a warning (a stronger one for known trackers), or press **Keep it
  local** to download those files once and keep them with your page. Videos and maps from an
  allowed site wait until the visitor clicks. Subdomains already up keep the sites they used, and
  admins get a notification. The Privacy template lists the sites you allowed by itself
  (`{{outside services}}`).
- **Help for making a page with AI** (#464): **Make this with AI** and **Fix this with AI** give you
  a prompt to copy into any AI (Bottleship never contacts one), a downloaded version carries the
  rules as `AGENTS.md` for coding assistants, the guide is [Making a page with AI](docs/AI-PAGES.md),
  and `/theme.css` gives a page your site's colours and fonts.
- **Ready-made Homes** (#461): the **Sign in** and **Welcome** page templates. Sign in shows
  pictures from the Jellyfin or Plex libraries you tick on Settings → Homepage (fetched once a
  day, served by Bottleship) behind Bottleship's own sign-in box; Welcome holds your site's
  name, what you write about it, your sign-in message and the pages open to everyone. Any page
  can ask for the sign-in box with `<bottleship-sign-in>`.

### Changed

- **Boarding Pass** (#428): the invite that also makes a new member's accounts in apps, and a
  member asking for an app, now have a name. The invite form, the joining page, "Your apps" on the
  account page and Settings → App access say Boarding Pass; the Invites and App access pages keep
  their names.
- **No plugin library address by default** (#427): Bottleship no longer has a built-in address for
  an online plugin library, so it can never contact one unless `BOTTLESHIP_LIBRARY_URL` is set.
  Plugins come with the image (#426); the testers' guide no longer asks for a library address.
- **Gothic: the real moon, in tonight's phase.** The moon is brighter and looks like the real
  one, with its dark seas and bright craters where they are, and shows the moon's real phase each
  night (a crescent when it is a crescent, full when it is full; as seen from the northern half of
  the world). Its glow fades towards new moon.
- **Gothic: the bats are entirely black**, with no light outline.
- **Cyberpunk works in Firefox and LibreWolf.** Its boxes and secondary buttons were painted
  solid purple over their words there (their stepped outline used a Chrome-only feature); the
  outline is now drawn in a way every browser supports. Ultraviolet's menu is a bluer violet, not
  plum.
- **Your own Home is a page** (#464). Home picks a page for each kind of person, and any page can
  show your own HTML full screen, so the separate upload on Settings → Homepage is gone. A Home
  uploaded before moves over by itself as a page called Home, with its versions and the sites it
  used, and the Homepage screen picks it where it picked your own Home.

- **One set of names: Site, Page and Subdomain.** A site is everything at one domain, a page is
  anything read at the site's address, and a subdomain is an app or uploaded HTML on its own
  address. Screens and guides no longer call uploads "websites"; the README has a short Names
  section, and a test keeps the old word from coming back.
- **No Google in what visitors load.** The Email page lists your own server, Proton, Fastmail
  and Zoho first, then iCloud, Outlook and Gmail (sending through Gmail is your choice, and only
  Bottleship's server talks to it). The guides no longer suggest Google as a sign-in
  service, and the roadmap page uses the system's own fonts instead of Google Fonts. A check in CI
  keeps Google fonts, analytics and reCAPTCHA out.
- **The Mail guide explains Proton Mail Bridge's certificate** (#425): choose "Trust this server's own
  certificate", compare the fingerprint Bottleship shows with Bridge's, and what to do if Bridge's
  certificate changes. The option itself is unchanged; it hasn't been tried with Bridge itself yet.
- **Adding a machine is two steps: name it, start the file Bottleship shows.** The pairing code
  is in the quadlet file and the `docker run` command (`GHOSTSHIP_PAIR_CODE`), and Ghostship pairs
  itself on its first start; a restart never pairs again. A refused code is said once in
  Ghostship's log and not sent again. The authenticator QR code isn't part of setup any more:
  `ghostship qr` shows it when you want Bottleship to change what a machine allows (#444,
  options A and B).
- **"Forgot your password?" is counted per account as well as per address**: 5 tries in 15 minutes
  for the same account from one address, and 20 from one address in all. One person's tries no
  longer stop everyone sharing the address (#415, option 3).
- **A server setting for two-factor at home** (`BOTTLESHIP_SECOND_STEP=not-at-home`): from the home
  network, while Bottleship isn't online, an admin signed in with a password alone may use the pages
  that need two-factor. Environment only, ignored once online, logged and shown in Settings. See
  `docs/HARDENING.md` (#412).
- **Caddy sends safety rules with Bottleship's own pages** (HSTS for a year, Permissions-Policy, and
  same-origin opener and resource policies), on by default, with an Off switch on the Proxy page's
  More tab. Not on hosted websites or apps (#417).
- **Real pictures of every theme** (#469): the Look page shows a screenshot of Bottleship in each
  built-in theme and colour set (light and dark where there are both), and the theme in use large
  at the top. `scripts/theme-previews.sh` takes them again; a test fails when one is missing.
- **Report a problem** (#468): everyone signed in can send the admins a problem or a request
  (**Report to Admin**); admins read, reply and close them under **Settings → Reports**, and replies
  reach the person's Alerts and account page. **Report to Dev** opens the project's public tracker
  with only Bottleship's version filled in; admins choose who sees it. The "Something went wrong"
  page offers Report to Admin instead of pointing members at the server's log.
- **Notifications are called Alerts everywhere**, in the menu, pages and guides (`docs/ALERTS.md`),
  and the page moved to `/alerts` (the old address sends bookmarks on). What Suricata flags is now a
  **security alert**, so the two stay apart (#467).
- **Clearer words** (#467): the gate's messages say where to add an address, the members' menu is
  "Apps and pages", Settings has one name, two-factor has one name and short notices, form errors
  say how to fix them, raw server errors are labelled with a sentence on what to check, and long
  explanations on settings pages are folded under "How this works".
- **One Plain theme instead of eight**: Slate, Meadow, Blossom, Lavender, Ember, Tide, Sunshine
  and Cherry are now the colour sets of a single **Plain** theme, each still light or dark as each
  person likes. A site using one of them moves to Plain with that set by itself, so its colours
  don't change. The Themes page drops from 20 themes to 13 (#470).
- **The plugin library comes inside Bottleship** (#426): **Settings → Plugins → See the library**
  lists the plugins built into this version, and Bottleship never contacts another server for
  them. A plugin still does nothing until you get it and agree to what it asks for. The signed
  online library (either of two keys, #427) stays in the code, switched off.
- **The Themes page shows every theme as a full-width bar** with a small picture in its own colours,
  its own Apply button and Details for its colour sets. Themes keep their place whichever is in use,
  and the pictures don't change with the theme in use (#442).
- **Apps every board can show are now on the Dashboards settings page**, under "App integrations": the list,
  then the form to add or change one. There was a settings page of its own for them; there is one page for
  dashboards now. The "Board apps" menu item is gone, and the old address sends you to the new place.
- **Vibrant accent colours on the Look page.** The ready-made colours were pastel (on dark pages) or muddy
  (on light ones) and hard to tell apart. They are now full-strength and clearly different from each
  other, and still reach the 4.5 to 1 contrast the page needs. "Olive" is now "Lime", since the colour
  is no longer olive. Brown and Grey are unchanged.
- **Gothic's bats** cross the sky as a loose swarm, all heading left, each beating its wings in its own time. A
  small bat crosses the moon, and three bats roost under the crow's branch: when the pointer comes near,
  two take off, circle and come back, while the third sleeps on. With less motion, nothing moves.

### Fixed

- **Settings → Look fits a phone screen in Safari**: the theme cards were wider than an
  iPhone's screen.
- **Screen readers** no longer hear "{}" on each passkey's Remove button.
- **Code plugins run on Wasmtime 50.0.4** (#474): 14 security advisories against Wasmtime 49.0.7,
  published on 2026-12-04, are fixed. They let a plugin crash or stall Bottleship, or corrupt its
  memory, in rare cases.
- **Forgot-password blocks can be lifted**: when too many "Forgot your password?" tries stopped an
  address, the blocked list, its unblock button and `bottleship unblock all` now include it. Before,
  only the 15-minute wait could end it.

### Known limits

- **The security has not been independently reviewed yet.**
- Images are for x86 only, so a Raspberry Pi can't use them.
- People sharing one address are stopped together after five wrong tries. Behind a Cloudflare
  tunnel, turn on real visitor addresses (Settings → Proxy), or this covers every visitor.
- "Home network only" has been tried from one phone network, direct and through a Cloudflare
  tunnel. Other networks and proxies have not been tried.
- Touch dragging on a real phone and a real screen reader have not been tried.

**If you installed 0.0.1,** the images moved to `ghcr.io/theneighborhoodnerd/`: see "Updating" in
the [install guide](docs/INSTALL.md#updating-bottleship).

## 0.0.1 (2026-12-03)

The first version for a few testers. **Its security has not been independently
reviewed.** Findings from our own review that are not fixed here are planned for
0.0.2.

### What's new

- **Visitor map, the map look**: the world with each country shaded by its requests from
  GeoMetrikks, its numbers above and the countries' table below (country shapes: Natural Earth,
  public domain).
- **GeoMetrikks** (GilbN's visitor map) as an app connection, and a **Visitor map** board item:
  requests, visitors and countries over the last day, week or month, and the countries with their
  counts, as a list or a table. Countries and counts only, admins only to start. Guide:
  docs/GEOMETRIKKS.md.
- **Access log for GeoMetrikks** (Settings → Proxy → More, off by default, the Admin's): Caddy writes a
  log of visits for GeoMetrikks' map, without queries or headers, and leaving out addresses with a
  secret in their path (heartbeats); saved only if Caddy takes it. Path set by `BOTTLESHIP_CADDY_ACCESS_LOG`.
- **Posters on board items** (widget faces, part 4): Streams and Latest items can show "Cards with
  pictures", each line beside its poster from your Jellyfin or Plex. Bottleship fetches them while
  it reads the app and keeps them in memory only; viewing a board never asks an app for anything.

### Security

- A security audit of the whole project (#390): no critical or high findings. Fixed: usernames can't
  hold invisible characters (a name that looks exactly like someone else's); someone elsewhere can't
  push out a person's passkey sign-in or block their address that way; the Mail test button is the
  Admin's and counts with invite emails; turning two-factor on signs out other browsers; "admin pages
  only from home" covers Machines and Containers; the activity log is tidied hourly; heartbeat
  addresses are checked before the database; page picture names are encoded.
- The check that keeps an app's key off board items now also covers table cells (shown since the
  table look came in); a line showing the key there is dropped.

- **Network side panel** (Network plan, part 4): a device clicked on the map or in the Clients or
  Gear list opens beside the map, with everything its own page has. Without JavaScript the link opens
  that page as before.
- **Network map** (Network plan, part 3): Wi-Fi links are drawn dashed and cables solid, with a
  legend; an access point linked over Wi-Fi (mesh) shows it, as UniFi reports. Offline gear is greyed.
- **OpenDyslexic** among the fonts on Settings → Look, for readers with dyslexia. It ships inside
  Bottleship like the other fonts, so nothing is fetched from elsewhere. Choosing **Geist** there
  now saves too; before, the database refused it.
- **Air quality** (#116): a board item and an app tile for Open-Meteo's air quality at a place you
  connect: the air quality index (European in Europe, US elsewhere, or the one you choose) and what it
  means, the UV index, PM2.5, PM10, ozone, nitrogen dioxide and pollen. Only the place rounded to
  about 10 km is sent. Homarr's Air Quality items come over with the import.
- **Time-limited access** (#315): an invite can give the accounts it makes a number of days, counted
  from when each person joins (no end, 7, 30, 90 or 365 days, or a number from 1 to 3650). When the time
  is up the account is **locked**, never deleted: they can't sign in by any way (password, code,
  passkey, Jellyfin, Plex or another sign-in service), their open sessions end at once, and the apps
  behind the gate close. They are told "Your access has ended. Ask the admin who invited you." only after
  they have proved who they are. Admins never run out of access. The People page lists who is ending
  soon and who has ended, and an admin can give more time, remove the end, lock or unlock, each with the
  usual rank rule and a line in Activity. A member with a confirmed email gets one warning three days
  before. Admins can ask to hear when someone's access ends (the new "someone's access ends" alert).
- **App actions** (#116): an admin with two-factor can pause and resume everything in qBittorrent and
  NZBGet, and turn Pi-hole's blocking off (for 5 or 30 minutes, or until turned on) and on, from a board
  item's **Actions**. Each is asked after confirming it's you, sent once, and written in Activity with how
  it went; the Admin hears of a Co-Admin's. Only Bottleship's own integrations can act, not plugins'.
- **Tables on boards**: Downloads and Streams items have a **Look** setting, a list (as before) or a
  table with a column for each value and a total row. Streams can now also show what Tracearr sees
  playing on all its servers: who, on what, the quality, direct play or transcode, and how far along,
  with the number streaming and the total bitrate. Like Jellyfin's and Plex's, it starts admins only.
- **Home boards** (#116): anyone signed in can make a board their own home (**Make this my home**, under
  the board), and an admin can give a group a board in Settings → Homepage. A person's own choice comes
  first, then their groups', then the choice for their rank; a board they may not see is passed over.
- **App widgets for boards** (#116): downloads (qBittorrent, NZBGet), missing and queued media (Sonarr,
  Radarr, Lidarr), the newest media and what is playing (Jellyfin, Plex for playing), DNS blocking
  (Pi-hole), media requests (Seerr) and indexers (Prowlarr). Each app is asked only for what an item
  shows. Downloads and what is playing start with admins only. Homarr's import makes these items too. Names from Organizr with `&` or quotes in them are
  shown as they were typed.
- **Background pictures for boards** (#116): a PNG, JPEG or WebP up to 8 MB, on the board's settings
  page, seen by whoever may see the board. Cards stay solid enough to read on it. Pictures go into
  backups.

### Changed

- **Machines looks like every other menu item** when no machine with Ghostship is added yet: no
  dimmed icon and no slanted words. Ghostship is optional, so the menu shouldn't hint that something
  is missing. The tooltip still says what the page needs.
- **No more "Take off my menu" buttons** on Dashboards, Status, Network, Machines, Containers and
  Security. They were in the way once the menu was set up. Choose what is in your menu in the menu
  settings; nothing else about the menu changes.
- **Gothic's bats** cross the sky as a loose swarm, all heading left, each beating its wings in its own time. A
  small bat crosses the moon, and three bats roost under the crow's branch: when the pointer comes near,
  two take off, circle and come back, while the third sleeps on. With less motion, nothing moves.
- **Optional features, off by default** (#301): intrusion alerts (Suricata), Prometheus metrics,
  publishing from Git and contact forms each have a switch in **Settings → Optional features**
  (two-factor admins). A new install starts with all four off and hides them; one that already used a
  feature keeps it on. Switching a feature off hides its pages and menu entry, stops it working and keeps
  what it saved. Upload tokens for websites keep working with Git off.
- **No Google or YouTube search.** Search engines start with DuckDuckGo only. Google and YouTube
  engines, including ones added earlier or brought in from Homarr, are taken out on upgrade, and
  Settings and the import refuse them.
- **Importing from Homepage, Homarr or Organizr** (#296): the list has an **Add** column, ticked to
  start with, with **Tick all** and **Untick all**, instead of "Leave out". Addresses are checked
  while the file is read, and the import ends on a page saying what was added and what wasn't.
  An import skips addresses written as shortened or unusual numbers, and names on Bottleship's or
  Caddy's admin port that couldn't be looked up in time.
- A dashboard's editing pages have a **Delete** link (#296), to the same question as Settings →
  Dashboards.

### Fixed

- **The Caddy page says what "Write the file only" needs** (#422): it still asks Caddy's admin address to
  check the file, and the page, the error for a folder Bottleship can't write, and the Caddy guide now
  say so, including that the folder must be writable for the user Bottleship runs as.
- **Forgot-password blocks can be lifted**: when too many "Forgot your password?" tries stopped an
  address, the blocked list, its unblock button and `bottleship unblock all` now include it. Before,
  only the 15-minute wait could end it.
- An import with a slow or half-broken name server no longer runs out of time and stops half done
  (#296): it saves everything together or nothing.

### What's in it

- **Whole Homarr boards** (#261): the import reads Homarr's own database (1.0 and later) and makes its
  boards here, items where they were, without reading its accounts, keys or passwords. See
  [docs/IMPORT.md](docs/IMPORT.md).
- **Search** (#116): Ctrl or Cmd and K (or the top bar's magnifier) finds boards, what is on them, apps,
  pages and, for admins, settings; `!ddg cats` searches with a search engine (Settings → Search engines).
  It finds only what you may open, and works without JavaScript as a page.
- **More for dashboards** (#116): countdowns, a timer with Pomodoro, a notebook written in Markdown
  (admins can tick its boxes on the board), frames that show another page, the weather, news feeds
  together, and a calendar of what comes next from your apps. All are added with **Edit on the
  board**. Frames are off until you switch them on for a board, and only that board's frame
  addresses can load. A copy of an item now keeps who may see the original.
- **Newer base image:** Bottleship's and Ghostship's containers are built on Debian 13 instead of 12
  (image scan of 2026-11-25, #255), with current certificates and time zones.
- **Settings pages, redesigned** (design reviews #201 and #234): every page opens the same way (a
  heading, one or two sentences, the rest under "How this works"), each part is one card, empty
  lists say what to do next, and long choice lists come in groups. Proxy shows its four steps as
  cards marked Done or To do; Look chooses every theme the same way and has a colour picker;
  durations read "1 day"; the Email services are buttons. Checked against WCAG 2.2 AA with
  axe-core on all 35 pages.
- **Co-Admins and the Admin's own accounts** (security review of 2026-11-23): plugins,
  integrations, the watcher machine, Plex, Jellyfin, sign-in services, the proxy (Caddy, edge
  warnings, Pi-hole) and the proxy's key are the Admin's alone; on a machine the Admin added, a Co-Admin can't control
  containers or services, read logs or change what it allows. The Admin is told when a Co-Admin
  changes backups, app connections, metrics tokens or Git publishing. Settings and sign-in pages
  load no custom or plugin CSS.
- **Alerts keep room for what matters:** 10 of each place's 30 alerts an hour are kept for sign-in
  and Co-Admin alerts, so a flood of others (intrusion alerts included) can't crowd them out; one
  machine gets at most half of the intrusion alerts; and an alert that reached nobody gives its
  place back.
- **Logs explain common problems:** on a container's Logs page, a line like "address already in
  use" or "no space left on device" gets a short explanation under it: what it means and what to
  try. Bottleship knows 18 common ones, and a plugin can add more for its apps
  (`log-help/<key>.json`, see [docs/PLUGINS.md](docs/PLUGINS.md)). The same words every time;
  nothing is sent anywhere.
- **Tuwunel** (Matrix, #265): a tile with its accounts and rooms, and accounts for invites, made with a
  one-use registration token so a name someone already has is never touched. Checked with Tuwunel
  2.0.0. See [docs/MEMBERS.md](docs/MEMBERS.md).
- **Nextcloud Calendar:** a tile with the next two weeks of a Nextcloud calendar, repeating events
  included (Nextcloud works them out). Set-up: [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md).
- **EverShop** (plugin library): a tile with an online shop's orders, sales and today's orders.
  Sign-ins that hand out a token can now send it as `Bearer <token>` (`value` in a `login`
  sign-in, see [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md)).

- **More themes and colours:** two new themes, **Disability Pride** (the flag's straight, soft
  stripes) and **Autistic Pride** (the infinity sign in gold, rainbow or red), both calm and still;
  nine more flags in **Pride**; eight plain colour themes, light and dark; more colour sets in the
  other fun themes; and ready-made accent colours. Default's light side is now light grey, not
  white. The accent check now looks at the colour set you picked. Guide:
  [docs/THEMES.md](docs/THEMES.md).

- **A new logo:** the website's ship in a bottle, in the top bar, the browser tab and on a phone's home
  screen. An icon you chose stays. On narrow phones every button in the top bar stays on the screen.
- **A new Default theme:** the website's dashboard look. Dark is near-black with cobalt, violet and magenta;
  light stays light grey. A wide search field, a round account button, menu groups, and on Home a greeting,
  tiles that say whether each service answers, and, for an admin at home, the machine, uptime and activity.
  Geist is a new font choice. The other themes are as they were.
- **Gothic is torn cloth, Cyberpunk a real board** (#260, #267): every edge in Gothic is ragged, from the
  boxes, top bar, menu and page edges to buttons, fields, tabs and pop-ups, with broken thread for the
  dividing lines, in every colour set; the bats beat their wings. Focus rings stay whole and high
  contrast keeps plain boxes. Cyberpunk's background is one large circuit board with many kinds of part
  (chips, coils, connectors, capacitors) joined by routed traces.
- **Fun themes with scenes:** Gothic, Punk, Pirate, Cyberpunk, and the new **Rainbow Vomit** and
  **Pride** each draw a scene behind the pages, use their own typefaces, and come in colour sets
  (Pirate has a dark and a light ship; Pride has a day parade, a night club and 18 flags). The
  admin picks a set on Settings → Look; each person can pick their own on their account page.
  Scenes switch off for high contrast, less motion and forced colours. Guide:
  [docs/THEMES.md](docs/THEMES.md).

- **The admin menu is tidier:** four groups, **Site, Accounts, Server, System**. Pages, Users
  and Sign-in options have tabs; apps on the server are set up from Pages, like subdomains.
  Applying a theme is one step, with **Undo** in case it goes wrong. Some pages have new
  names: **Proxy**, **Email**, **General**, **Visitors** and **Tolkiens** (where program tokens
  live).

- **Sign in with other services:** AuthPortal, Pocket ID, Authentik, Keycloak, Google and any
  other OpenID Connect service; **sign in with Plex** (only people your server is shared with);
  and **passkeys** (a phone, a security key or this computer's fingerprint or face). One person
  can **link** a password, Plex and Jellyfin to the same account; linking is never automatic.
  Guides: [docs/OTHER-LOGINS.md](docs/OTHER-LOGINS.md), [docs/PLEX.md](docs/PLEX.md),
  [docs/PASSKEYS.md](docs/PASSKEYS.md).

- **Cloudflare** (Settings → Cloudflare): off, a **tunnel** (no ports opened on the router), or
  **direct** (Bottleship keeps your domain's address pointed home). Guide:
  [docs/CLOUDFLARE-TUNNEL.md](docs/CLOUDFLARE-TUNNEL.md).

- **Ghostship**, a small optional container for each machine: its readings (CPU, memory, disks,
  temperatures), a **container map** of what runs where, and a **host watch** that notices
  changed system files and failed SSH sign-ins. Guide: [docs/GHOSTSHIP.md](docs/GHOSTSHIP.md).

- **Network map** (Settings → Network): the devices your router, UniFi, Pi-hole and Ghostship can
  see, drawn as a map and a table, with names and makers filled in where they can be found. A
  device's page shows which services answer, and can **wake** it over the network through a
  machine that saw it. Guide: [docs/NETWORK.md](docs/NETWORK.md).

- **Security page:** **Suricata**'s alerts for admins, by device and port. When an app can be
  opened around the sign-in, the warning says whether anything was aimed at that door in the last
  30 days. Guide: [docs/SURICATA.md](docs/SURICATA.md).

- **More than one site** (Settings → Sites): one Bottleship can run several sites, each on its
  own domain with its own pages, look, name and "page not found" page (chosen on Pages). Visitors
  to a second domain see only that site; signing in there goes through your main domain, and
  Settings stays on the main domain. Users → Page access shows one site at a time. Caddy and
  Cloudflare get each site's domain. Guide: [docs/CLOUDFLARE-TUNNEL.md](docs/CLOUDFLARE-TUNNEL.md).

- **Machines watch more:** Ghostship shows graphics cards, **system services** (apps run directly
  by systemd, like Caddy or Plex) and **drive health** from SMART, and you're alerted when a drive
  says it is failing or has sectors it can't read. Settings → Machines now shows the set-up for
  **Podman** first, as a quadlet file, and the Docker command after it. Guide:
  [docs/GHOSTSHIP.md](docs/GHOSTSHIP.md).

- **Watching more:** widgets keep their numbers and draw them over time, and an **alert** can
  fire on any number. Uptime can check a TCP port or a DNS name, wait for **heartbeats** from
  jobs Bottleship can't see, and checks the certificates of the https apps it watches.
  Bottleship's own numbers are at `/metrics` for Prometheus, behind a scrape token. Integrations
  can read Prometheus numbers too.

- **Many more apps:** built-in integrations for Vaultwarden, Immich, Nextcloud, PeerTube, Invoice
  Ninja, NZBGet, qBittorrent, Audiobookshelf, Komga, Stash, Tracearr, Listenarr, Kapowarr,
  Bookshelf, Sportarr, Whisparr, UniFi Network, Grimoire, Logchef, Warpgate, Proxmox, Home
  Assistant, Forgejo and Gitea, Matomo, Ollama, OctoPrint, World Monitor, Glances and Netdata;
  news feed, weather and server health tiles. Bazarr, AdGuard Home and Transmission moved to the
  plugin library (a plugin whose reads send requests asks for that permission, and the install
  page lists each request).
  Tiles for apps that show private activity start admins-only.

- **Accounts in more apps:** an invite can also make the member's account in Immich, Nextcloud,
  Komga, PeerTube, Audiobookshelf, Seerr, Vaultwarden and Matrix, and a **Stalwart mailbox**.
  When a member leaves, their mailbox is locked, not deleted, so their mail is kept.

- **Import** your apps from Homepage, Homarr or Organizr (Settings → Dashboards). Guide:
  [docs/IMPORT.md](docs/IMPORT.md).

- **The plugin library** is signed with a new key, and Bottleship looks for it at
  `https://bottleship.tech/library`.

- **Code plugin logs say plainly why a call stopped:** "it did too much work in one call" or "it
  ran longer than 2 seconds", instead of the runtime's own words.

- **Far fewer disk writes when idle:** Bottleship no longer rewrites a database page every
  second while nothing is happening (measured on a Raspberry Pi 4: about 470 MB a day idle). Kinder
  to SD cards.

- **Fixed: memory grew with every sign-in.** Each password check uses a 19 MB block, and the
  C library kept the freed blocks: on a Raspberry Pi 4, 180 sign-ins took Bottleship from 39 MB to
  over 1 GB, enough to get it stopped on a 1 GB board. The image now tells the library to hand
  them back; the same test stays at about 21 MB.

- **Code plugins:** a plugin may bring a small program, run sealed off in a WebAssembly sandbox
  (no internet or files, 2 seconds and 32 MB per call, only the permissions you approved). It can
  react to events and draw blocks on pages. Unsigned code needs "Allow unsigned code plugins".
  Guide: [docs/PLUGINS.md](docs/PLUGINS.md#code-plugins).

- **The Standard theme is now called Default** (2026-11-18). Only the name changed; sites
  already using it stay on it.

- **Co-Admins and the Admin's tokens:** a Co-Admin may revoke a program token the Admin made, and
  the Admin gets a notification saying who did it (2026-11-18).

- **Free-space checks:** backups and restores check for disk space before writing (keeping 64 MB
  spare), and say plainly when there isn't enough instead of filling the disk.

- **Uptime and a status page:** every app, connection and website is checked each minute (real
  answers, not just an open port), with history, notifications when something goes down, and a
  public or members-only page at `/status` with the names you choose. Guide:
  [docs/UPTIME.md](docs/UPTIME.md).

- **Notifications** (Settings → Notifications): alerts to ntfy, Gotify, Discord or email, with a
  test button: certificates and domains about to run out, an admin signing in from somewhere new,
  many wrong passwords, failed or missing backups. Guide: [docs/ALERTS.md](docs/ALERTS.md).

- **Accounts in apps (onboarding):** an invite can also make the member's Jellyfin account; members
  can ask for one and an admin agrees (Settings → App access); deleting someone removes the app
  accounts Bottleship made. People see what each app is sent before joining. Guide:
  [docs/MEMBERS.md](docs/MEMBERS.md).

- **Bottleship's API:** tokens for programs (Settings → Tokens), each holding only the powers you
  tick (the same as plugins): read or change a collection's rows, read an app connection, and be
  sent events, signed. Guide: [docs/API.md](docs/API.md).

- **Publish from Git:** pushing to a Forgejo, Gitea or GitHub repository can publish a website's
  new version by itself, either from your build job with a **token** (Settings → Tokens: each
  token publishes one website and nothing else, shown once, revocable, logged) or by Bottleship
  fetching the branch when the Git server's webhook says you pushed. Guide:
  [docs/PUBLISHING.md](docs/PUBLISHING.md).

- **Contact forms:** a line that is only `{{contact form}}` on a page draws a form. Messages are
  kept in **Settings → Messages** and emailed to admins with a confirmed address (if email is set
  up). Spam is kept out without Google or any outside service: a hidden box only programs fill,
  a signed ticket in each form (no sending within seconds, or days later), five messages an hour
  and ten a day from one address, and link-heavy messages held apart and not emailed. Past 100
  messages a day, new ones are still kept but held; at most ten emails an hour. Works without
  JavaScript. Behind a proxy Bottleship doesn't know (a Cloudflare Tunnel, say), every visitor
  looks like one address, so the per-address limits apply to everyone together.

- **The official plugin library** (Settings → Plugins → **Check the library**): plugins checked
  and signed by Bottleship's makers, fetched only when you press the button and refused unless
  the signature and file check out. Goals now comes from the library instead of being built in
  (an installed Goals stays). Guide: [docs/PLUGINS.md](docs/PLUGINS.md).

- **Integrations** (Settings → Integrations): how Bottleship reads each app is now a small data
  file, not built-in code. Jellyfin, **Plex**, Pi-hole, Sonarr, Radarr, **Lidarr**, **Prowlarr**
  and **Bazarr** come built in, each with an on/off switch. A plugin can bring its own integration
  (it replaces the built-in one until the plugin is removed). Widgets can now show numbers in
  boxes, bars, and calendar days. Guide: [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md).

- **App connections** (Settings → App connections): set each app up once, its address (now
  `https://` too) and its key, with a **Check it** button. A saved key only ever goes to the
  address it was saved for. Apps with **their own certificate** (Proxmox, TrueNAS, UniFi…):
  Bottleship shows the fingerprint, you confirm it, and only that certificate is trusted.
  Widget tiles now read through connections (existing tiles moved over by themselves).
  **Capabilities:** the "This plugin wants to…" page lists what a plugin may do, in plain
  words, and nothing outside that list is allowed. **Events** (a member joined, an app went
  down, a backup finished…) are delivered to what may hear them. Guide:
  [docs/CONNECTIONS.md](docs/CONNECTIONS.md).

- **Edge security** (Connect to Caddy): Bottleship still refuses visits that don't come
  through your Caddy, and now **tells you**: a notice on the Settings overview and a list on
  Connect to Caddy (a visit straight to its port, your Caddy's key used from outside, a proxy
  in front of Caddy). **Make a new key** for Caddy without locking anyone out. **Daily
  self-tests** check Caddy replaces made-up details, each app behind the sign-in stays shut
  without one, and Caddy still runs Bottleship's settings. Apps now get a **signed**
  `X-Bottleship-User-Signature`, checkable with the public key at
  `/.well-known/bottleship-user-key`. **Pi-hole 6** can send home devices straight to Caddy
  with one button. nginx and Traefik are now "advanced, not supported". Guide:
  [docs/CADDY.md](docs/CADDY.md).

- **Collections** (Settings → Collections): small tables you fill in, like each month's
  donations, shown on pages with a line like `{{block donations}}`, on subdomains with
  placeholders like `{{bs:donations.raised}}`, and to a site's own scripts at
  `/data/donations.json`. They update as soon as you save a row. Choose who can see each one and
  who besides admins can change its rows; every row keeps its last 20 versions. Guide:
  [docs/COLLECTIONS.md](docs/COLLECTIONS.md).
- **Goals**, the first plugin that comes with Bottleship: a progress bar for donations or any
  other goal. Switch it on in Settings → Plugins.
- **Plugins** (Settings → Plugins): add themes, page templates and a look of their own from a
  `.zip` file. Bottleship first shows **"This plugin wants to…"**, built from the plugin's files,
  then installs it when you say so. Switch plugins off and on, or remove them. Plugins are data
  only: nothing in one runs as a program. Theme packages are now added here (each becomes a plugin
  with one theme). If a plugin's look hides the buttons: `/plugins-off` in your browser, or
  `bottleship plugin off all` on the server. Guide: [docs/PLUGINS.md](docs/PLUGINS.md).
- **Five more built-in themes** on Settings → Look: **Harbour** (harbour blue and sea teal,
  round corners, the rounded Nunito typeface; light or dark), **Gothic** (always dark: black and
  deep violet, rose-red links and old gold, the book typeface Literata), **Punk** (hot pink,
  black and safety yellow, square corners; light or dark), **Pirate** (parchment and ink, Literata,
  lantern light on dark screens) and **Cyberpunk** (always dark: neon cyan, yellow and magenta on
  near-black). Every one passes the same readability check as themes you add.
- **Safer sign-in:** five wrong tries now stop an address for a full 15 minutes after the last
  one (slow guessing used to be stopped for only about a minute). New
  `bottleship unblock <username>` for one account. A new password must differ from the one you
  have. Your account page shows your rank (Co-Admin, Power User…).
- **Container health check:** Docker now shows whether Bottleship is healthy
  (`bottleship healthcheck`).
- **Dashboards:** the editor never says a change was saved when it wasn't, keeps a new size when
  you press "Save tile", and undoes a resize that was interrupted.
- **Homepage:** deleting the page, dashboard, subdomain or app someone's Home showed puts their
  Home back to the default (a new page could otherwise take its place).
- **Uploading a subdomain's files** checks there is room on the disk first, and says how much is
  needed and free, so an upload can't fill the disk and stop every other save. A zip whose files
  share bytes (made by hand, never by a zip tool: a tiny upload that unpacks huge) is refused as
  damaged.
- **App gate:** signed-out visitors could reach a real page of a protected PHP or Java app with an
  address dressed up as an icon (`/index.php/favicon.png`). Now refused.

- **"Websites" are now called "Subdomains"** everywhere you read them (the sidebar, Settings,
  Home, maintenance, the activity log and the guides): a subdomain is a separate site with its
  own address, like blog.example.com. **Pages** keep their name. The addresses (`/sites`,
  `/admin/sites`) are unchanged.

- **Make the look yours, without CSS:** Settings → **Look** (was Theme) picks a theme, an
  **accent colour** (checked as you type, so words stay readable), one of three **fonts** that
  come with Bottleship (Atkinson Hyperlegible, Literata, Nunito), **corners** (square, small,
  round) and a **background picture** for the sign-in screen and public pages. **Preview** it
  first; nobody else sees it until you **use** it. Add more themes as **theme packages** (a `.zip`
  with a `theme.json`), checked for readable colours. **High contrast** left the theme list:
  everyone can now turn on **high contrast, larger text or less motion** for themselves on their
  account page. See [How Bottleship looks](docs/THEMES.md).

- **A real homepage:** Bottleship's own address is now **Home**, and **Settings → Homepage**
  says what it shows each kind of person: the sign-in screen (visitors, the default),
  **Bottleship Home** (your name, tagline, a welcome message and tiles for everything the
  person may open), **your own Home** (an HTML page or zip you designed, full screen, with
  undo), a page, a dashboard, or an app or website it opens straight away. Signed-in people
  always have Bottleship Home at `/home`. See [Your homepage](docs/HOMEPAGE.md).
- **Fixed:** signing in (and every other form) was refused in Chromium and Firefox when
  Bottleship was opened at a plain `http://` home address rather than `localhost`.

- **A new layout, like Organizr:** after signing in you land on **Home**, everyone gets one
  **sidebar** of icons (Home, Dashboards, then your pages, websites, apps and links, and
  **Settings** at the bottom for admins). Fold it down to icons, or on a phone slide it in from
  the side. Each person can switch **light, dark or follow my device** from the top bar. All
  admin work is now under **Settings**, grouped with short names and a menu beside every page
  (`/settings` leads there too). New **Branding** page: the name, a **tagline**, a square
  **icon** and an optional wide logo (the name and logo moved here from General). Until you
  choose, Bottleship shows its own logo. New **Sidebar** page: rename items, hide, reorder,
  add links, and give each item an icon: a built-in one, one you upload, or any of thousands of
  app icons from selfh.st (CC BY 4.0), downloaded when you pick one and kept in Bottleship (a
  switch in General turns downloads off). Everything also works with no JavaScript. Browser tab
  titles now read `Page – Name`.
  Links in the sidebar are for admins only until you choose who else sees them. A renamed
  page shows its new name in the sidebar at once, and a deleted one leaves nothing behind. The
  light/dark choice for visitors is a small cookie (listed in the privacy notes), and the button
  is hidden for themes that have one set of colours.

- **A new look:** admins get a **sidebar** with the admin pages in four groups
  (People, Content, Connections, System), and the menu now shows which page you
  are on. Rounded buttons, cards with soft depth and a gentle glow, and fresh
  Standard colours in light and dark. Paper, Midnight and High contrast keep
  their own colours. The admin home lists its pages in the same four groups.
- **Running your site:** an **announcement banner** (with an end date, for
  everyone, signed-in people or groups), a **"back soon" page** for a website,
  an app or the whole site (admins still get in), **private visitor counts**
  (no cookies, nothing personal kept) and a **note when a new Bottleship is out**
  (can be switched off). Apps that are down get Bottleship's "back soon" page
  from Caddy. See [Running your site](docs/RUNNING.md).
- **Invites for a whole club, and a members area:** an invite can now let in
  several people (1 to 50), as a link, a **QR code**, or a short **code to
  type**, and can be emailed when mail is set up. The Invites page shows how
  many have used each invite and who joined. See
  [A members area](docs/MEMBERS.md).
- **Email (optional):** connect a mail service on the new Mail page (presets for
  Fastmail, Gmail, iCloud, Outlook.com, Proton Bridge, Zoho, Stalwart and
  others), and send a test email. Only an admin signed in with two-factor can
  change it. See [Email in Bottleship](docs/MAIL.md).
- **Email addresses on accounts (optional):** set by the person or an admin,
  and confirmed by a link before Bottleship uses them.
- **Sign in with Jellyfin (optional):** connect Jellyfin on the new Jellyfin
  page; people sign in with their Jellyfin password (Jellyfin checks it), and
  get a User account the first time. **Import users from Jellyfin** adds
  everyone at once. No passwords are ever copied. See
  [Signing in with Jellyfin](docs/JELLYFIN.md).
- **Site polish:** a site description and logo (also the browser tab icon) on
  the Settings page, link preview cards for the sign-in page and public pages,
  a description for each page, `robots.txt` and `sitemap.xml` that name only
  pages open to everyone (and the same basics for hosted websites that have
  none), friendly "page not found" pages (Bottleship can show one of your pages),
  **Redirects** for old addresses, a **Privacy** page template, and on the
  account page **Download my data** and **Delete my account**. See
  [Privacy in Bottleship](docs/PRIVACY.md).
- **Forgot your password?:** a reset link by email, or "tell an admin" for
  people with no email address (shown to the Admin and Co-Admins, and emailed
  to them if mail is set up).

- **One container**, for x86. ARM (such as a Raspberry Pi) images come in a later release. See
  [Installing Bottleship](docs/INSTALL.md).
- **First-run setup:** you make the admin account. There is no default
  password.
- **Accounts:** ranks (Admin, Co-Admin, Super User, Power User, User), groups,
  and two-factor with recovery codes.
- **Invite links:** the normal way to add people. They choose their own
  username and password, and join as a User.
- **New passwords:** an admin can give another person a new password, which
  Bottleship makes. `bottleship reset-password` on the server is the way in when nobody can
  sign in as an admin.
- **Guessing limits:** five wrong tries from one address stop it for 15
  minutes. Admins can lift a block.
- **Activity log:** sign-ins, failed sign-ins, and admin changes, kept for a
  number of days you choose.
- **Websites:** upload a zip, keep 5 versions, choose who may see each one.
- **Dashboards** with app tiles and widgets (Jellyfin, Pi-hole and others),
  **pages** from templates, and **themes**.
- **Caddy:** Bottleship writes its part of your Caddy settings. Apps can be put
  behind Bottleship's sign-in (a login gate).
- **Home network or online:** Bottleship starts answering only devices at home.
- **Backups:** locked with a passphrase, daily if you want, and restored on a
  fresh Bottleship in the browser or with `bottleship restore`. See
  [Backing up Bottleship](docs/BACKUPS.md).

### Known limits

- **The security has not been independently reviewed yet.**
- People sharing one address (a household seen from the internet, a phone
  carrier) are stopped together after five wrong tries. Behind a Cloudflare tunnel this
  covers every visitor, because each one is recorded with the address of the machine running
  Caddy, and the "new place" alert can't tell visitors apart. A fix is planned for 0.0.2.
- No update notice during the alpha: the update check asks the project's private server, so
  it finds nothing. You'll be told about new versions; see "Updating" in the
  install guide.
- "Home network only" has been tried from a real phone network (5G), both on a direct route
  and behind a Cloudflare tunnel (see the lockout limit above). Other networks and other proxies
  have not been tried.
- Ghostship on rootless Podman: tried on one machine (dev-box), not yet on a Pi.
- **No ARM image yet:** 0.0.1 is published for x86 only, so a Raspberry Pi can't use it. The
  Pi 4 checks were last run on an earlier build, and the ARM build is put off until 0.0.2. Not tried on a Pi 4 with 2 GB or a
  Pi 5, and the Pi guide hasn't been followed from a blank card.
- Touch dragging on a real phone and a real screen reader have not been
  tried.
