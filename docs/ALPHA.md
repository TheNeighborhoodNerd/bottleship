# Testing Bottleship (the alpha)

Thank you for testing Bottleship while it is young. This page says how to set it up, what to try, and how to tell us when something goes
wrong.

> **This is an alpha.** Things will break. Its security has not been independently reviewed
> yet, so don't put anything in it you couldn't stand to lose or have seen.

## What you need

- A GitHub account, to report problems. Downloading Bottleship needs no account.
- A computer that stays on (a home server, x86: there is no Raspberry Pi image yet).
- **Podman** (recommended) or Docker. Most testers use Podman, so the guides show it first.

## 1. Install Bottleship

Follow [Installing Bottleship](INSTALL.md): part **A** for Podman, **B** for Docker. Then make
the admin account (part 2 of that guide).

**Set up backups straight away** (Settings → Backups): set a backup passphrase, write it down
away from the server, and turn on **Every day**. If an alpha version loses your data, a backup
is how you get it back.

## 2. Add Ghostship to each machine (optional, recommended)

Ghostship is the small companion that shows each machine's readings, its containers and its
drives' health. In Bottleship go to **Settings → Host settings**, add a machine, and follow the page:
it shows the file for Podman and the command for Docker, already filled in with your address and
a pairing code. More in [Ghostship](GHOSTSHIP.md).

## 3. Plugins

The official plugins (Goals, Bazarr, AdGuard Home, EverShop, Transmission) come with Bottleship. Nothing to set
up and no internet needed:

- **From the library.** Go to **Settings → Plugins → See the library**, press **Get** next to a
  plugin, read what it wants to do, then install it. A newer Bottleship brings their fixes: Get
  the newer version the same way.
- **As files.** A plugin someone gives you as a `.zip` still works: upload it in
  **Settings → Plugins**, press **Check the plugin**, read what it wants to do, then install it.

## 4. What to try

Use it the way you'd really use it. Some ideas:

- Put your apps behind it (Settings → Pages → Subdomains) and sign in to them through it.
- Invite someone else in your home, and try signing in from a phone.
- Connect Jellyfin or Plex, and try "sign in with" them.
- Switch on Cloudflare if you use it, or use your own domain with Caddy.
- Try a theme or two (Settings → Appearance).
- Add your other machines with Ghostship.
- Make a backup, and restore it on a fresh Bottleship.

## 5. When something goes wrong

**Security problems** (anything that lets someone in who shouldn't be, or shows what they
shouldn't see): [report it privately](https://github.com/TheNeighborhoodNerd/bottleship/security/advisories/new)
or email `x@theneighborhoodnerd.net`, not in an issue. See
[SECURITY.md](../SECURITY.md).

**Anything else**: [open an issue on GitHub](https://github.com/TheNeighborhoodNerd/bottleship/issues/new/choose) and pick
**Alpha problem**. It asks for:

- what you did, what you expected, and what happened instead;
- the version: `podman exec bottleship bottleship version` (or `docker exec …`);
- how you run it (Podman or Docker, and on what machine);
- Bottleship's log from around that time: `journalctl --user -u bottleship --since "1 hour ago"`
  with Podman, or `docker logs bottleship --since 1h` with Docker. Look through it before you
  paste it, and cut out anything private, such as your domain or people's names.

A screenshot helps a lot. If you're not sure whether it's a problem, report it anyway: confusing
is a problem too.

## 6. Updating

Bottleship tells admins when a [new release](https://github.com/TheNeighborhoodNerd/bottleship/releases) is out. Follow
[Updating Bottleship](INSTALL.md#updating-bottleship). Make a backup first.

## Known limits

What isn't finished yet is listed in [CHANGELOG.md](../CHANGELOG.md) under the version you run.
