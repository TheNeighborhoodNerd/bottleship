# Installing Bottleship

This guide helps you set up Bottleship on your home server.

> **Bottleship is in alpha.** Its security has not been
> independently reviewed yet, so don't use it to protect anything important.

## What you need

- A computer that stays on: a home server (x86). The images are for x86 only. A
  Raspberry Pi 4 or 5 needs a 64-bit ARM image, which comes in a later release (a 32-bit
  system won't work). On a Pi, read [PI.md](PI.md) first.
- **Podman** (recommended) or **Docker**. Pick one; the guide shows both.
  - **Podman** runs Bottleship as your own account, with no root service, and starts it
    with your server like any other service. On Debian 13, Ubuntu 24.04 or newer:
    `sudo apt install podman catatonit` (Podman 4.4 or newer; `podman --version` says which).
    `catatonit` lets rootless Podman start pods; without it, apps grouped in a pod don't start.
  - **Docker**, with Docker Compose. On Debian or Ubuntu:
    `sudo apt install docker.io docker-compose` (on Ubuntu, `docker-compose-v2` in place of `docker-compose`; then `docker compose version` should answer).
    Docker only lets its own group in, so either put `sudo` in front of each `docker`
    command in this guide, or let your account use Docker once with
    `sudo usermod -aG docker $USER` and then sign out and in again. Anyone in that group
    can take over the whole server, which is why Podman comes first.
- A little disk space. Bottleship itself is small. Your subdomains and backups take
  the rest.

## The quick way: one command

With Podman or Docker installed, on Debian 12 or Ubuntu 24.04 (or newer), as your own account:

```sh
podman run --rm ghcr.io/theneighborhoodnerd/bottleship:latest setup-script > setup.sh
sh setup.sh
```

(With Docker, start the first line with `docker`.) It installs Bottleship, installs and connects
Caddy if you don't have it, and offers to set up Ghostship. If the machine has other disks, it offers to
let Ghostship show those too, read-only. If you already run
[Traefik 3 in a container](TRAEFIK.md), it uses that instead of Caddy. It shows every change first and asks
once. `sh setup.sh plan` only shows what it would do, and `sh setup.sh undo` takes it all out.
Nothing is on the internet until you press **Go online** yourself.

Then carry on at [2. Make the admin account](#2-make-the-admin-account). To do it all by hand
instead, start here:

## 1. Start Bottleship

The images are public, so there is nothing to sign in to. Follow **A** (Podman) or
**B** (Docker).

### A. With Podman (recommended)

> [!WARNING]
> **Never forward port 8585 on your router.** Until you finish "Go online" with Caddy, Bottleship must only be reachable from your home network. Forwarding the port puts the setup page, and your Admin account, on the internet.

Make the folder Podman reads services from, and put a file called `bottleship.container`
in it:

```sh
mkdir -p ~/.config/containers/systemd
nano ~/.config/containers/systemd/bottleship.container
```

```ini
[Unit]
Description=Bottleship

[Container]
Image=ghcr.io/theneighborhoodnerd/bottleship:latest
ContainerName=bottleship
PublishPort=8585:8585
# Everything Bottleship remembers lives here. Keep it on a local disk.
Volume=bottleship-data:/data
# These lines lock the container down. Leave them as they are.
ReadOnly=true
DropCapability=ALL
NoNewPrivileges=true
# Bottleship's files on this computer (like backups on another disk) belong to you.
UserNS=keep-id:uid=65532,gid=65532
# Lets Status send pings (ping checks). Podman allows only root by default.
Sysctl="net.ipv4.ping_group_range=65532 65532"

[Service]
Restart=always

[Install]
WantedBy=default.target
```

Then start it, and let it keep running when you're signed out (the second line, once):

```sh
systemctl --user daemon-reload && systemctl --user start bottleship
sudo loginctl enable-linger $USER
```

`systemctl --user status bottleship` says whether it's running, and
`journalctl --user -u bottleship` shows its log.

**On Ubuntu 24.04, for ping checks:** Ubuntu doesn't let your account send pings, so every ping check
would show down. [The uptime guide](UPTIME.md) has a one-time fix.

### B. With Docker

Make a folder for Bottleship, and put a file called `compose.yaml` in it:

```yaml
services:
  bottleship:
    image: ghcr.io/theneighborhoodnerd/bottleship:latest
    container_name: bottleship
    restart: unless-stopped
    ports:
      - "8585:8585"
    volumes:
      # Everything Bottleship remembers lives here. Keep it on a local disk.
      - bottleship-data:/data
    # These lines lock the container down. Leave them as they are.
    read_only: true
    cap_drop:
      - ALL
    security_opt:
      - no-new-privileges:true

volumes:
  bottleship-data:
```

Then, in that folder:

```sh
docker compose up -d
```

### Then

> [!WARNING]
> **Never forward port 8585 on your router.** Until you finish "Go online" with Caddy, Bottleship must only be reachable from your home network. Forwarding the port puts the setup page, and your Admin account, on the internet.

Open `http://your-server:8585` in a browser. Use your server's name or
address in place of `your-server` (for example `http://homeserver:8585` or
`http://192.168.1.10:8585`).

At home the address starts with `http://`, not `https://`, so some browsers warn before opening
it. LibreWolf's HTTPS-Only Mode does this at every such address: press **Continue to HTTP Site**.
(To stop the warning for Bottleship only, add its address as an exception under Settings →
Privacy & Security → HTTPS-Only Mode → Manage Exceptions.) The connection stays inside your home
network. Once Bottleship is online through Caddy, it uses `https://`.

## 2. Make the admin account

The first time, Bottleship asks you to make the **admin** account. That's you.
There is no default password. Do this as soon as Bottleship has started.

To stop a stranger who can reach the port from doing it first, Bottleship asks for a
**setup code**. It makes a new one every time it starts, and prints it in its log, in a framed
block that starts with "SET UP BOTTLESHIP". Find it with:

- Docker: `docker logs bottleship`
- Podman: `podman logs bottleship`
- a quadlet (Podman as a service): `journalctl --user -u bottleship`

Type the code on the setup page (capitals, spaces and dashes don't matter). If you restart
Bottleship before you finish, use the code in the newest lines of the log: the old one stops
working. If you can't find it, run `bottleship setup-code` inside the container (for example
`podman exec bottleship bottleship setup-code`) for a new one. The code is used up when the
admin account is made, and Bottleship never shows it on a page.

Then go to **Your account** and press **Set up two-factor**. This asks for a code
from an app on your phone each time you sign in. You need it before Bottleship can
go online, and for changing backups. Print the recovery codes it shows, or keep them in a
password manager. Add a passkey as well, and keep a second one somewhere safe, so losing one
way in doesn't lock you out.

**Use a member account every day.** Make yourself a second account with the **User** rank
(Settings → Users) and use it for everyday things. Sign in as the admin only to change settings.
Bottleship doesn't force this.

## 3. Home network, or online

Bottleship starts in **home-network mode**: only devices at home can open it.

To reach Bottleship from outside your home, connect it to Caddy (a free program
that gives your server a web address and a secure connection). See
[Connecting to Caddy](CADDY.md). Once it is online, turn on **Admin pages from home only**
(Settings → Proxy) and reach the admin pages from away through WireGuard or Tailscale.

## 4. Set up backups

Do this before you put anything you care about in Bottleship.

Go to **Settings → Backups**, set a **backup passphrase**, and turn on
**Every day**. Write the passphrase down and keep it away from the server.
See [Backing up Bottleship](BACKUPS.md).

## 5. Add people

Go to **Settings → Users → Invites**. Pick how long the invite works (1 day, unless you
choose longer, up to 7 days), how many people can use it (1, unless you choose
more, for a club), and any groups. Send the link, show the QR code for a phone to
scan, or tell them the short code to type on the sign-in page. They choose their
own username and password. See [A members area](MEMBERS.md).

Everyone joins as a **User**. Change their rank afterwards on the Users page
if they need more.

## 6. Email (optional)

Bottleship works without email. To let people reset their own password by email,
connect a mail service on **Settings → Email**, and ask people to add and
confirm their address on their account page. See [Email in Bottleship](MAIL.md).

## 7. Jellyfin (optional)

To let people sign in with their Jellyfin username and password, and to import
Jellyfin's users all at once, connect Jellyfin on **Settings → Sign-in options → Jellyfin**. See
[Signing in with Jellyfin](JELLYFIN.md).

## 8. Plex (optional)

To let the people your Plex server is shared with sign in with their Plex
account, and to import them all at once, connect Plex on **Settings → Sign-in options → Plex**.
See [Signing in with Plex](PLEX.md).

## 9. Other logins (optional)

To let people sign in with a sign-in service such as AuthPortal, Pocket ID,
Authentik or Keycloak, add it on **Settings → Sign-in options**. People can also
link several ways to sign in (password, Jellyfin, Plex, these services) to one
account. See [Other logins and linked accounts](OTHER-LOGINS.md).

## 10. How it looks (optional)

On **Settings → Appearance** choose a theme, an accent colour, a font, the corners and
a background picture for the sign-in screen, and preview them before anyone else
sees them. Each person can also turn on high contrast, larger text or less motion
for themselves on their account page. See [How Bottleship looks](THEMES.md).

## 11. Site basics and privacy (optional)

On the **Branding** tab of **Settings → Appearance** you can change the name and the tagline, and choose
a square icon (PNG, WebP or ICO, up to 1 MB) for the browser tab, the top bar
and phone home screens. A wide logo (PNG, JPEG, GIF or WebP, up to 1 MB) is
optional and takes the place of the icon and name. Until you choose, Bottleship
shows its own logo. On **Settings → General** you can write a short
description of your site; it shows in link previews when someone shares your
sign-in page or a public page. Pages have a description box too. Once Bottleship is online, `/robots.txt` and `/sitemap.xml` list
only pages open to everyone. **Settings → Redirects** sends old addresses to
new ones. **Pages → New page → Privacy** starts a privacy page; see
[Privacy in Bottleship](PRIVACY.md) for the cookies and how people download or delete
their own data.

## 12. Your home network (optional)

To see the devices on your home network as a map, and get an alert when a new one joins, connect
your OpenWrt router or UniFi controller on **Settings → Apps**, then open **Settings →
Network**. See [The network map](NETWORK.md) (it shows how to give Bottleship a read-only user).

## Updating Bottleship

1. **Make a backup first** (Settings → Backups → Make and download a backup).
2. Pull the new image and restart:

   ```sh
   # Podman
   podman pull ghcr.io/theneighborhoodnerd/bottleship:latest
   systemctl --user daemon-reload && systemctl --user restart bottleship
   # Docker, in Bottleship's folder
   docker compose pull
   docker compose up -d
   ```

Bottleship updates its database by itself when it starts.

To go back, put the old version number on the `Image=` line (Podman) or the `image:` line
(Docker) instead of `latest`, and run the same commands. Then restore the backup you made in
step 1 (see [Backing up Bottleship](BACKUPS.md)). Each release's version tag stays available, from 0.0.2 on.

**Installed 0.0.1 as a tester?** The images moved. On the `Image=` or `image:` line, change
everything before `bottleship` (or `ghostship`) to `ghcr.io/theneighborhoodnerd/`, for Bottleship and each
Ghostship, then update as above.

## Forgotten passwords

- **Someone forgot theirs, and has a confirmed email address (and you did
  step 6):** they use
  **Forgot your password?** on the sign-in page, and get a link.
- **Someone forgot theirs, with no email address:** the same page has **Tell an
  admin**. Or an admin goes to **Users**, picks **Make a new
  password** on their row, and gives them the password Bottleship shows. They
  choose their own when they sign in with it.
- **Nobody can sign in as an admin** (for example, you're the only admin and
  you forgot yours): run this on the server.

  ```sh
  podman exec bottleship bottleship reset-password <your username>
  # or, with Docker, in Bottleship's folder:
  docker compose exec bottleship bottleship reset-password <your username>
  ```

  Bottleship prints a new password once. Two-factor stays on.

## Locked out in other ways

These commands run on the server too:

- `bottleship reset-two-factor <username>`: for a lost phone with no recovery codes.
- `bottleship unblock all`: after five wrong tries stopped your address from signing in, or too
  many wrong invite codes or taken usernames stopped it from joining with an invite, or too many
  "Forgot your password?" tries stopped it from asking for a reset link.
- `bottleship unblock <username>`: after many wrong tries at one account, from several addresses,
  stopped it from signing in (a password from outside, or too many wrong two-factor codes).
  Passkeys and sign-ins from home are never stopped by these, so try one first.
- `bottleship offline`: back to home-network mode, if going online broke something.
- `bottleship theme reset`: if a theme hides the way to fix it.

Put `podman exec bottleship` (Podman) or `docker compose exec bottleship` (Docker) in front of each one, as in the example above.

## Getting help

- To report a **security problem**, follow [SECURITY.md](../SECURITY.md). Please
  don't open a public issue for it.
- For anything else, [open an issue on GitHub](https://github.com/TheNeighborhoodNerd/bottleship/issues/new/choose). See
  [Testing Bottleship](ALPHA.md) for how to report a problem.

## Never forward the port

> [!WARNING]
> **Never forward port 8585 on your router.** Until you finish "Go online" with Caddy, Bottleship must only be reachable from your home network. Forwarding the port puts the setup page, and your Admin account, on the internet.

Bottleship's own port (8585) is for your home network. It has no HTTPS of its own, and until you
go online through Caddy it relies on "home-network mode", which only answers visitors that look
like they are at home. That is a safety net, not a firewall:

- A forwarded port puts the setup page, the sign-in page and everything else on the internet,
  where bots scan every address all day.
- On some setups every visitor, from outside as well as from home, looks like it comes from the
  container's gateway address (for example `10.0.2.100`). Then home-network mode can't tell your
  home from the internet. Bottleship's overview page warns you when it sees this.
- At a plain address like `http://192.168.1.10:8585`, a browser sends Bottleship's sign-in
  cookie to every other app on that same address, whatever its port. An app you don't trust on
  the same server could then act as you in Bottleship. If you run such apps, open Bottleship by
  a name of its own (for example `bottleship.home.arpa` on your home router's DNS), or go online
  through Caddy, where the cookie is kept to Bottleship's own address.
- Podman 4 does this by default for rootless containers. Add `Network=pasta` to the quadlet's
  `[Container]` section (with `podman run`, add `--network=pasta`), or move to Podman 5, which
  uses pasta already. Then Bottleship sees each visitor's real address.

To reach Bottleship from outside, follow the [Caddy guide](CADDY.md): Caddy faces the internet
and Bottleship stays behind it.
