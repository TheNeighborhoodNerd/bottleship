# Advanced server settings

Settings that change how strict Bottleship is. They are environment settings on the container, not
pages in Settings, on purpose: changing one takes someone who can edit the server's files, and a
taken-over admin session can't change them. Each needs a restart.

## Two-factor on the home network (`BOTTLESHIP_SECOND_STEP`)

Pages that hold keys or can act on other systems (machines and their containers, app connections,
mail, sign-in sources, plugins, backups, Caddy, Cloudflare, Wake-on-LAN) need an admin who signed in
with two-factor (or a passkey). An admin who signed in with a password alone sees them locked.

- `required` (the default): as above, always.
- `not-at-home`: an admin signed in with a password alone may open those pages too, but only from
  the home network (the same check as "home network only", including `BOTTLESHIP_HOME_NETWORKS`),
  and only while Bottleship is **not online**. It is judged on every visit: the same sign-in on a
  laptop that leaves home is locked again at once.

With Podman, under `[Container]` in `bottleship.container`:

```ini
Environment=BOTTLESHIP_SECOND_STEP=not-at-home
```

With Docker, under `environment:` in `compose.yaml`. Any other value stops Bottleship at start with
a message, rather than guessing.

**What it can't do.** It never applies once Bottleship is online (Caddy or Cloudflare connected).
Going online still needs every admin to have two-factor or a passkey, and an admin can't remove
theirs while it is online. Accounts that have two-factor are still asked for the code; this only
changes what a password-only admin may open.

**The cost.** Anyone on your home network who learns an admin's password can then restart services
and read logs on every paired machine, and a machine whose Ghostship has the container socket can
be told to do nearly anything. Keep the default unless you trust everyone and every device at home.

**Never silent.** Bottleship prints a line at every start while it is `not-at-home`, the activity log
records each change between starts, and Settings shows a notice to admins.
