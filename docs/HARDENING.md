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

## Sign-in limits, and the lockouts that are left (#498)

Wrong guesses are counted on the server, so clearing cookies doesn't reset them.

| What is counted | Limit | What it stops |
|---|---|---|
| Wrong passwords, codes and passkey answers from one address | 5 in 15 minutes (an IPv6 home counts as one) | That address, for every account |
| Wrong passwords for one account, from any address | 50 an hour (500 an hour from home) | Password sign-in to an account **without two-factor** |
| Wrong two-factor codes (recovery codes too) for one account | 2 free, then a wait that doubles with each miss: 30 seconds, 1 minute, 2 minutes… up to an hour | Signing in with a code for that account, **silently** (see below) |

What a stranger who knows an admin's username can and can't do:

- **Passkeys are never stopped by the account counts.** Only the address limit applies, and a wrong
  passkey answer counts against the address, never against the account.
- **From home the password limit is ten times higher** (500 an hour instead of 50, the same "at home"
  test the login gate uses). The address limit still applies. If Bottleship ever can't tell home from
  outside (see "masked addresses" below), home is treated as outside. Names that don't exist get the
  same limit, so someone at home can't use it to find out which names are real.
  "Home" is only as good as the home network check: a tunnel or a proxy set up wrongly can make
  every visitor look like they are at home. If you're unsure, turn on **Strict account limits**
  (Settings → Proxy, Home network tab; off by default): then home counts like anywhere else, and
  only passkeys skip the account's limit.
- **An account with two-factor is not locked out by wrong passwords.** Over the password limit,
  sign-in still goes on to the code step, whether or not the password was right, and fails there
  with the same message, so the limit can't be used to check a password. Only someone who already
  has the right password reaches the code step. The first two wrong codes cost nothing, so a slip of
  the finger can be put right at once. After that each wrong code doubles the wait before the next
  one is looked at (30 seconds, then 1 minute, 2 minutes and so on, up to an hour); a right code
  clears the count, and so does a day with no wrong codes. The third wrong code in a row is logged
  ("Too many wrong codes" in the activity page) and emails the account's confirmed address, once
  for that run of misses, so a guesser can't flood the inbox. The sign-in page never shows the wait:
  while it lasts, every code for that account (the right one too) gets the same "wrong code" answer
  as any wrong code, and so does a made-up sign-in. That silence is on purpose: a visible stop would
  tell a stranger testing passwords that the one they just tried was right. Passkeys, and the server's `bottleship unblock <username>`,
  still work; so does changing the password, which clears the wrong-code count (as does
  `bottleship reset-password`).
- **The server always gets you back in.** `bottleship reset-password`, `reset-two-factor` and
  `unblock`, run on the server, are never stopped by any limit, wait or setting.
- **Your own security actions don't use the account's count.** While you are signed in, changing the
  password or email, removing two-factor, confirming with a passkey, linking an app or confirming a
  code app are limited only by the address limit, never by the account's wrong-password count, which a
  stranger can fill from anywhere.

**Lockouts that remain.** They are short, and each has a way back:

- **Masked addresses.** If Bottleship sees every visitor as the same address (rootless Podman's port
  forwarding does this, and so do some routers), the 5-tries limit is shared by everyone: five wrong
  passwords from anywhere stop everyone, 15 minutes at a time. The fix is for Bottleship to see real
  addresses (see the Caddy guide).
- **A shared public address away from home** (a café, an office, a phone network): five wrong tries
  by anyone on it stop the others on it for 15 minutes.
- **An account without two-factor** can be stopped from outside for an hour by many wrong passwords
  spread over many addresses. Passkeys and home still work. Turn two-factor on to take this away.
- **Masked-address detection needs visits.** Bottleship notices that every visitor looks like one
  gateway address only after 5 direct visits since it started, so after each restart it takes 5 visits
  before it notices. Until then, "at home" is trusted as usual.
- **What a stranger can learn from the limit.** Past 50 wrong passwords an hour for a name, an
  unknown name is answered "this name is blocked", while a real account with two-factor goes on to
  the code step. So someone who has sent 50 or more tries an hour at a name can tell that it is a real
  account with two-factor. It costs 50 tries an hour per name and learns nothing else (not the
  password, not who the person is). From home neither kind is blocked until 500 tries an hour, so
  home can't tell them apart.

**The way back, always:** sign in with a passkey, or run `bottleship reset-password <username>` or
`bottleship unblock <address|username>` on the server (see [Installing Bottleship](INSTALL.md)).
If the way in is a passkey, changing the password afterwards also clears the account's wrong-code
count.

## Looking after the admin account

- **Two ways through the second step.** Bottleship shows a notice when an admin has only one (one
  passkey and no codes, or a code app and no unused recovery codes). Add a second passkey and keep
  it somewhere safe, so losing one doesn't lock you out.
- **Keep recovery codes offline.** Print them or keep them in a password manager, not on the phone
  that holds the code app.
- **Resetting two-factor is a server command**, `bottleship reset-two-factor <username>`, never a
  page. It is written to the activity log, and the account's confirmed email address, if it has one,
  is told.
- **Every sign-in kind asks for the second step.** An admin who signs in through Plex, Jellyfin or
  another login (OIDC) is asked for the code or passkey like any other.
- **Use a member account every day.** Keep the admin account for admin work, and make yourself a
  member account (Settings → Users) for everyday use. It isn't forced.
- **Admin pages from home only.** Once Bottleship is online, Settings → Proxy can open the admin pages
  from the home network only. When you are away, reach them through WireGuard or Tailscale. Bottleship
  suggests it while it is off.
- **Failed second steps.** Settings → Activity can show only the failed second-step events (wrong
  codes, refused passkeys, a reached code limit).
