# Containers in Bottleship (compared with Portainer)

Docker or Podman runs your containers. Bottleship manages them through **Ghostship**, the small
agent on each machine. It does most of what Portainer does for a single machine; what it leaves out is
listed further down. Three differences matter:

1. **Each machine decides.** Every action has its own word in the machine's `GHOSTSHIP_ALLOW`
   (see [GHOSTSHIP.md](GHOSTSHIP.md)). A machine that doesn't list `console` never opens a
   console, whatever Bottleship asks. Portainer's agent does whatever the server asks.
2. **Podman first.** On a machine with quadlets, new containers are written as quadlet files
   (through Stacks) and run by systemd, so they survive reboots and updates the Podman way. A
   quadlet container is changed in its file, never behind systemd's back. Docker gets plain engine
   containers and compose stacks.
3. **Nothing is kept that doesn't need to be.** File texts, templates of your own, images and
   hidden values are read for the page that shows them and never stored in Bottleship's database.
   Registry passwords stay on the machine.

## Side by side

| Portainer | Bottleship | Allow word |
|---|---|---|
| Container list, start, stop, restart | Hosts → a host → Containers | `containers`, `start`, `stop`, `restart` |
| Kill, pause, resume, remove, rename | the container's Details tab | `kill`, `pause`, `remove`, `rename` |
| Quick actions (logs, inspect, stats, console) | quick links on each container card | `logs`, `stats`, `console` |
| Add container, duplicate/edit, recreate | **Add container** on the Containers tab; **Edit**, **Duplicate**, **Recreate** on a container. Edit needs a Ghostship that keeps the settings the form doesn't show; Duplicate is off for now | `create` |
| Restart policy, connect/disconnect networks | the container's Details tab | `reconfigure` |
| Inspect | the container's Inspect tab, with secret values hidden at every depth | `inspect` |
| Processes (top) | the container's Stats tab | `processes` |
| Console and attach | **Console** on the container (two-step, logged, closes after 15 minutes idle) | `console` (on the machine only) |
| Showing an environment value | **Show** beside a hidden value (one at a time, logged) | `console` |
| Images: pull, search, tag, export, import | Containers → Images: **Download**, **Search Docker Hub**, **More** (another name, download as `.tar`), **Upload a .tar** | `images` |
| Commit a container to an image | **Save as image** on the container's Details tab | `images` |
| Volumes and networks: add, remove | Containers → Volumes / Networks: **Add volume**, **Add network**, remove unused | `storage_create`, `prune`, `prune_volumes` |
| Events | Containers → Events (the last hour, then live) | `events` |
| Log viewer, several logs, merged stack logs | Containers → Logs: up to four logs two by two, **Read all** for a stack, search, time range, levels, download, a Display menu (looks kept in this browser, hide matching lines, one stream, keys D/C/I) (two-step, each reading in the activity log, nothing kept) | `logs` |
| Host / engine details | Containers → Engine | `containers` |
| Stacks (compose) | Stacks: quadlet and compose, with a review of every change before it is written | `stack_read`, `stack_write`, `stack_powers` |
| Stack to another environment | **Copy to another host** on a stack | `stack_read` there, `stack_write` on the other |
| App templates | Templates, plus **your own** kept on a machine, made by hand or with **Save as template** | `stack_write` |
| Git-backed stacks, webhooks | Stacks from Git (the first version waits for your approval) | `stack_write` |
| Registries | a machine's registry logins (kept on the machine) | `registries` |
| Pods (Podman) | the Pods section on the Containers tab | `pods` |

## When a container is made again

Edit, **Update**, updating several, the update window and **Recreate** put a new container in place
of the old one, with its settings. A quadlet is made again by systemd from its file.

A few settings can't be kept. Then nothing is stopped, and the reason names the setting. If something
is still missing once the new container is made, the old one is put back. What can't be kept:

- **Edit, on Docker or Podman:** a setting the engine reports that this version of Bottleship
  doesn't know.
- **Podman:** secrets, a time zone (`--tz`), a umask of its own, a start-up health check, an action
  for a failing health check, control group settings, and other options it names.
- **Podman:** process limits (`--ulimit`) on rootless Podman; a graphics card given by name on
  Podman older than 5.4; a container others require (`--requires`), until those are updated; a
  health check of the container's own written as a list of words with spaces in them; a user mapping
  other than keep-id (and keep-id for a user number above about 65,000).
- **Podman pods:** Edit refuses a pod's member. Update and Recreate take it out of the pod and say
  so, but refuse where the pod has limits of its own or shares something the container would lose.
- **Docker before 25:** a MAC address of the container's own.

Change such a container where it was made.

On Docker, a MAC address set on a second or further network isn't kept.

Podman doesn't tell the sysctls, fixed addresses and device settings of a container made over its
interface (docker compose on the Podman socket, or Add container in an older Ghostship). An update
can't carry those over; Bottleship says so when it's done. Set them again if the container had any.

At **Edit**, a label whose value is hidden keeps the other labels of the same program (such as
`homepage.`) as they are: to change one of those, type the hidden value again too, or allow
`console` on the machine. Other labels can be changed as usual.

On Podman, a container made with `--requires` is made again without it by Edit, **Update**, the
update window and Recreate, so Podman no longer starts what it needs first. The result and the log
say so.

## What Bottleship leaves out, and why

- **Building images from source.** Bottleship never builds images; use your own CI or registry.
- **Swarm, Kubernetes, Azure, Edge agents and jobs.** Bottleship manages single machines through
  Ghostship.
- **Portainer's users, teams and ownership.** Bottleship's own ranks do this: only Admins act on
  containers, and a Co-Admin only on the machines they own.
- **Template lists fetched from the internet.** Templates are built in or your own, never fetched.
- **Checkpoint and restore, "pull all images", toolbox badges.** Fragile or rootful only.

## Safety in short

- Everything that changes a container asks you to confirm it's you, and is in the activity log.
- The console needs the machine's own `console` word (Bottleship can't turn it on), two-step, and
  closes when you go idle, after an hour, or when you sign out. Keystrokes are never logged.
- A new container asking for more power (privileged, devices, host network, folders outside the
  stack folders) shows what it would be able to do first, and needs `stack_powers`.
- Uploading an image file is capped at 8 GiB and checked before any of it is sent.
