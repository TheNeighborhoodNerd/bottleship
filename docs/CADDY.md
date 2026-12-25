# Connecting Bottleship to Caddy

Caddy is the program that puts your apps on the internet with https. Bottleship can
add itself to your Caddy so you can use Bottleship from anywhere, at your own web
address (for example `https://example.com`).

## How it works

- You add **one line** to your Caddyfile:

  ```
  import /etc/caddy/bottleship/*.caddy
  ```

- Bottleship writes one readable file, `bottleship.caddy`, into that folder, and asks Caddy
  to reload. Caddy checks the whole new configuration before using it. If Caddy
  says no, Bottleship puts its old file back, and Caddy carries on exactly as before.
- Caddy doesn't need Bottleship to run. If Bottleship is stopped, Caddy and your other
  apps keep working; only Bottleship's own address shows an error. (One exception:
  see "If Bottleship's file goes missing" under Things to know.)
- Bottleship only changes your Caddyfile when you ask it to, and only if it may write to it: see
  [Editing your Caddyfile](#editing-your-caddyfile).
- The sites it finds in your Caddy are added to Bottleship's subdomains by themselves, for admins
  only until you choose who may open each one. This changes nothing in Caddy. One you remove isn't
  added again. Switch it off on the Proxy page, under Other apps and proxies.
- When you put an app behind Bottleship's sign-in (the login gate), that app
  **will** depend on Bottleship: while Bottleship is stopped or broken, nobody can open
  that app. This is on purpose: locked is safer than open.
- The login gate is one sign-in, with passkeys, for every app behind it. An app behind it should not
  keep a second sign-in of its own that skips the gate: turn off that app's own login where it
  allows that. An admin who signs in through Plex, Jellyfin or another login is still asked for
  two-factor.

## The quick way: one command

On the server, as your own account (not root):

```sh
podman exec bottleship bottleship setup-script > setup.sh    # rootful: sudo podman, Docker: docker
sh setup.sh
```

It connects Bottleship to your Caddy (or installs Caddy first), and offers to set up
[Ghostship](GHOSTSHIP.md). It shows every change and asks before it makes any. If something goes
wrong, or you press Ctrl-C, it puts everything back. Your other sites stay up: Caddy isn't
restarted, and it tests the new Caddyfile before it uses it. `sh setup.sh plan` only shows what it
would do, and `sh setup.sh undo` takes it all out later.

What is left for you: your account with two-factor, your router (ports 80 and 443 to this server,
never 8585), and **Go online** on Settings → Proxy.

It needs Debian 12 or Ubuntu 24.04 (or newer), and Caddy 2.8 or newer as a normal service. Anything
else, such as Caddy in a container, it says so, changes nothing, and shows the lines to add
yourself. To let Bottleship and Caddy talk, it makes one folder, `/opt/bottleship/caddy`: Bottleship
writes its file there, and Caddy's control file is in `admin/`, which only those two can open.

If a Traefik in a container has ports 80 and 443 and no Caddy service runs, it connects Bottleship to that Traefik
instead: see [Using the Traefik you already have](TRAEFIK.md).

## Steps, by hand

All of this is on **Settings → Proxy**. You must be signed in with
two-factor to change anything there.

1. Add the import line to your Caddyfile and reload Caddy once yourself.
2. Type Bottleship's web address (your domain, like `example.com`). It must point to
   this server, and ports 80 and 443 must reach Caddy, so Caddy can get a
   certificate.
3. Press **Send to Caddy**. Then open your web address from any device: it
   should say "Bottleship is connected to Caddy but is not online yet". (If your
   Caddy can't reload, use **Write the file only** and restart Caddy
   yourself; see Things to know. That button still asks Caddy's admin address to
   check the file, so Bottleship must be able to reach it.)
4. Press **Go online**. From then on Bottleship answers only through Caddy, over
   https, at its web address. Sign in there again with your two-factor code.

## Editing your Caddyfile

Bottleship can change your Caddyfile for you: add and remove sites, change their
addresses and where they go, put one behind its sign-in, edit the file as text, reformat it, and organize it. It is on, but Bottleship also needs to be allowed to write to the file. To switch it off, set
`BOTTLESHIP_CADDYFILE_EDIT=off` where Bottleship is started. No page can switch it back on.

The [setup command](#the-quick-way-one-command) lets it, by making Bottleship the owner of the
Caddyfile (if root owned it). The risk: someone who broke into Bottleship's container could change
the Caddyfile without your password or code. By hand:

1. Let Bottleship write to the file.
   - Docker: take `:ro` off the end of the Caddyfile's line in your compose file, then
     `sudo chown 65532 Caddyfile`.
   - Rootless Podman: take `:ro` off the end of the Caddyfile's line in the quadlet, then
     `podman unshare chown 65532 Caddyfile`.
   - Podman as root: take `:ro` off the end of the line with the Caddyfile, or with its folder, in
     `/etc/containers/systemd/bottleship.container`. Then make Bottleship's user the file's owner,
     and leave Caddy's group able to read it:

     ```sh
     sudo chown 65532:caddy /etc/caddy/Caddyfile
     sudo chmod u+w,g+r /etc/caddy/Caddyfile
     sudo systemctl daemon-reload
     ```

     `u+w,g+r` adds only what is needed: it never opens the file to other accounts on the
     server, as `chmod 644` would for a file that was `640`. The `caddy` group is there when
     Caddy runs as a normal service on the machine. When Caddy runs in a container there is no
     such group: change only the owner (`sudo chown 65532 /etc/caddy/Caddyfile`) and check that
     Caddy can still read the file. If the quadlet has a `User=` line, use its number instead
     of 65532.
   - No container: make the user Bottleship runs as the file's owner.

   Only the file has to be writable, not the folder it is in: Bottleship writes over the file where
   it is, so its owner and mode stay as they are. Caddy must still be able to read it.
2. Restart Bottleship. Then open **Settings → Proxy → Other apps and proxies → Edit your Caddyfile**.

If that page says Bottleship isn't allowed to write to your Caddyfile, at least one of the two is missing.
`Permission denied (os error 13)` is about the file's owner or mode, `Read-only file system (os error 30)`
about `:ro`; fix both, since only the first one found is shown. Until then nothing is broken: your
Caddyfile is unchanged, and Caddy works as before.

What keeps it safe:

- Only the Admin can do it, with their password to see the file, and a two-factor code (or passkey) for every save.
- You see every change before it is saved, and Caddy has to accept the file first.
- Reformat and Organize are refused unless Caddy works exactly the same afterwards. Comments stay.
- The old file is kept, the last 20 times. If Caddy can't use the new one, the old one goes back by
  itself.
- If the file changed since you looked, nothing is saved.
- A change to how Bottleship reaches Caddy (the `admin` setting) is refused, since Bottleship
  couldn't undo it.

Files your Caddyfile imports are left alone. Earlier versions are in Bottleship's database and its
backups, along with any passwords your Caddyfile holds.

## The way back

- On the Proxy page: **Go back to home network**.
- If you can't reach Bottleship at all (Caddy, the domain or a certificate broke),
  run this on the server:

  ```
  bottleship offline
  ```

  or, if Bottleship runs in a container, `docker exec <container> bottleship offline`.
  Bottleship then answers only devices at home, at its local address, as before.

## Putting apps behind Bottleship's sign-in

On **Settings → Pages → Subdomains**. Before Caddy lets anyone into an app, it asks Bottleship
whether that person may open it. One sign-in to Bottleship opens every app they're
allowed. Anyone else lands on Bottleship's sign-in, never on the app's own login,
so someone guessing `sonarr.example.com` learns nothing about Sonarr.

- **An app Bottleship writes for you:** fill in where Caddy reaches it (like
  `localhost:8989`), and Bottleship adds the app's whole block to its file the next
  time you send to Caddy.
- **An app already in your Caddyfile:** leave that box empty, and add one
  line inside the app's block yourself:

  ```
  sonarr.example.com {
  	import bottleship_gate
  	reverse_proxy localhost:8989
  }
  ```

  The Proxy page lists every app in your Caddyfile and marks the
  ones without this line. Add `import bottleship_down` too, to show Bottleship's "Back
  soon" page when the app doesn't answer (see [Running your site](RUNNING.md)).
- **Who may open it:** the same choices as subdomains and dashboards (admins,
  a rank and above, anyone signed in, chosen groups), plus "home network
  only".
- **Phone apps** (nzb360, LunaSea and the like) can't sign in to Bottleship. Give
  Bottleship the app's own API key (in Sonarr: Settings, General, API Key) on the
  app's settings. A request carrying that exact key goes straight to the app;
  anything else still needs Bottleship's sign-in. Bottleship keeps only a fingerprint of
  the key. When you change the key in the app, paste the new one into Bottleship.
  The key counts in the `X-Api-Key` header, which phone apps send. A key in the web
  address (`?apikey=`, for RSS readers, some widgets and Sonarr's feed links) counts
  only if you tick "Also take the key in the web address" for that app: such keys end
  up in logs and browser history. Bottleship's own Caddy blocks keep no access log
  unless you switch on the access log for GeoMetrikks (More tab), which never writes
  the part after `?` or any header.
  If you add one to your Caddyfile, hide the key with
  `log { format filter { request>uri query { replace apikey REDACTED replace api_key REDACTED } } }`.
- **Open to everyone:** possible, after a warning. Only the app's own login
  protects it then, and the Apps list marks it.

### How a sign-in reaches each app

Each app gets its own pass, kept by the browser for that app's address
only. The first time someone opens an app, their browser makes a quick trip
to Bottleship's address and back, and comes back with that app's pass. Apps
outside Bottleship's sign-in (Jellyfin, Plex, anything else on your domain) never
receive any of Bottleship's passes, so a leaky or compromised app can't collect
them. Signing out of Bottleship closes every app at once.

For this, Bottleship answers one address on each app itself, `/.bottleship/pass`; the
`bottleship_gate` lines handle that. **After updating Bottleship, send to Caddy again**
(the Proxy page says when its file is out of date), and copy the
nginx or Traefik settings again.

**Sites with `handle` or `route` blocks, up to 0.0.4:** Caddy ran those blocks before the
sign-in, so what is inside them was open to anyone with the address, with
`import bottleship_gate` above them or not. A site with just the gate line and a
`reverse_proxy` was never affected. From 0.0.5 the sign-in always comes first. It takes effect
once you press **Send to Caddy** after updating.

### Why apps should be behind it

Many apps have weak logins of their own, or none (several *arr apps don't
ask for one on a home network), so Bottleship's sign-in is what keeps them
private. Pages are fine to open to everyone; apps usually aren't.

Media servers with their own accounts and phone or TV apps (Jellyfin, Plex)
are the usual exception: leave them **outside** Bottleship's sign-in, protected by
their own logins. Their TV and phone apps could never sign in to Bottleship.

### Who's visiting, for the app

When Bottleship lets someone into an app, it tells the app their Bottleship username in a
header called `X-Bottleship-User`, for apps that can sign people in that way.
Usernames may be in any language. Headers only carry plain English letters,
so other letters are sent encoded: **Sören** arrives as `S%C3%B6ren`, and a
`%` in a name as `%25`. Apps that read the header should decode it.

### Checking the name is really from Bottleship

Caddy removes any `X-Bottleship-User` a visitor sends, but an app whose own port
is open on your home network can be sent anything by anyone who reaches that
port. So next to the name, Bottleship sends **`X-Bottleship-User-Signature`**:

```
v1 t=1795000000 h=sonarr.example.com s=<signature>
```

It is an Ed25519 signature, good for 60 seconds and for that one app's address,
over these four lines joined with a newline: `bottleship-user v1`, the time
(`t`), the address (`h`, lower case) and the `X-Bottleship-User` value exactly
as sent. The signature is URL-safe base64 without padding. Bottleship's public
key is at `https://<your domain>/.well-known/bottleship-user-key`, one line:
`ed25519 <key>` (the same kind of base64). Nothing secret is needed to check it.

With nothing but `openssl` (the key and signature decoded from base64 first):

```sh
# key.der = 302a300506032b6570032100 (hex) followed by the 32 key bytes
printf 'bottleship-user v1\n%s\n%s\n%s' "$t" "$h" "$user" > msg
openssl pkeyutl -verify -pubin -keyform DER -inkey key.der -rawin -in msg -sigfile sig
```

An app should accept the name only if the signature checks out, `h` is its own
address and `t` is within a minute of now. (Checked 2026-11-18 against the real
Caddy on the test server, `edge_live_test.py`.)

## Home network only, once online

Once online, Bottleship learns each visitor's address from your proxy. Some set-ups
make every visitor look like they're at home (rootless Podman, Docker's
userland proxy, some routers), and "home network only" would then open to
the whole internet. So Bottleship doesn't take your proxy's word for it until you
**check from outside**: on the Proxy page, press "Check from outside",
then open the link (or scan the code) on your phone with Wi-Fi off. If Bottleship
sees an outside address, home-only apps, dashboards and admin pages work.
Until then, they stay shut to visits through your proxy.

Bottleship keeps watching: if your proxy ever reports its own address as a
visitor's, it stops trusting it and says so on the Proxy page, which also
lists the last addresses it saw. After changing your proxy or network,
press "Forget the check" and run it again.

## Requests that try to get around Caddy

Once online, Bottleship only answers visits that come through your Caddy with its
secret key, and refuses everything else. **It now also tells you** (step 28):
the Settings overview shows a notice, and the Proxy page lists every kind of
refused request with its address, when it was first and last seen, and how many
times. The kinds:

- **Without going through your Caddy:** something reached Bottleship's own port
  directly (another proxy, a tunnel, a forwarded router port).
- **Your Caddy's key from outside your home network:** someone has the key. Make
  a new one (below).
- **The key without the rest of what Bottleship's settings send:** Caddy's
  settings were changed by hand. Send them again.
- **Through another proxy before your Caddy** (a Cloudflare tunnel, nginx on
  another machine). Those visits never count as home. If it's on purpose, tick
  "A proxy stands in front of my Caddy on purpose" and the warnings stop.
- In home-network mode: a proxy, the internet, or a public web address reaching
  Bottleship directly.

They are counted in memory and saved once a minute (the 50 most recent). Mark
them seen; they come back if it happens again. Nothing that was refused got in.

### Making a new key

**Settings → Proxy → Caddy's secret key → Make a new key and send it to Caddy.**
Caddy gets the new key at once and the old one keeps working for 2 minutes, so
nobody is locked out mid-reload. With **write the file only**, the old key works
for an hour while you restart Caddy. If Caddy refuses the new settings, the old
key stays. Copy the nginx or Traefik settings again afterwards if you use them.

### Self-tests

Once a day while online, after settings are sent to Caddy, and when you press
**Check now**, Bottleship tries the tricks a stranger might and lists each result:

1. a request to your domain with a made-up visitor address, key and http, which
   Caddy must replace with its own;
2. each app behind the sign-in (except those open to everyone), asked with no
   sign-in, which must send the visitor to Bottleship's sign-in;
3. Bottleship and each subdomain, which must answer over https with a good
   certificate;
4. the settings Caddy is running (through its admin API), which must still hold
   Bottleship's current key and the line that strips a visitor's signature header.

A failure also shows on the Settings overview. These start on your server, so
they may never leave the house: they prove Caddy's side, not how the internet
sees you. The check from outside (above) stays the proof for home.

Caddy's admin API doesn't say which version Caddy is, so Bottleship can't check
it yet; run `caddy version` (the Bottleship agent will read it later).

### Pi-hole: home devices straight to Caddy

At home, your web address usually leads out to the internet and back in through
your router, and Caddy may then see the router instead of each device. If you run
**Pi-hole 6**, the Proxy page can fix that: give Pi-hole's address, an app
password, and Caddy's home address (Bottleship suggests one), then **Send to
Pi-hole**. Bottleship adds a local record for each name it serves (its domain,
each subdomain, each app), pointing at Caddy's home address. Names Pi-hole already
sends somewhere else are left alone and listed. **Remove** takes away only the
records Bottleship added. The page says when subdomains changed since.

Make the app password in Pi-hole under **Settings → Web interface / API**, and
switch on **app_sudo** there, or Pi-hole won't let it change records (Bottleship
says so). The password is sealed with Bottleship's key file and never shown again.
Tested 2026-11-18 with Pi-hole 6.6.

## Using Traefik instead

Bottleship can work with the **Traefik 3** you already have: it writes and checks one settings file of its own.
See [Using the Traefik you already have](TRAEFIK.md).

## Using nginx, Nginx Proxy Manager or Traefik 2 instead (not supported)

**Bottleship supports and checks Caddy, and Traefik 3 through its own file.** The settings for the
others are kept for people who know their proxy well, under "Advanced: other
proxies (not supported)": the self-tests and checks above don't cover them.

For these, **Settings → Proxy → Show the settings for nginx and Traefik** gives text to copy into your proxy, made
from your domain, subdomains and apps. It holds Bottleship's key, so only an admin
signed in with two-factor can see it, and you should keep it private. Copy
it again after adding subdomains or apps. Then go online as usual: Bottleship knows
your proxy works once a visit arrives through it.

The nginx text sets no upload size limit for Bottleship and your subdomains
(`client_max_body_size 0;`), as Caddy has none; Bottleship applies its own limits.
Your apps keep nginx's default (1 MB), so raise it there if an app needs
bigger uploads.

Apps never see their Bottleship pass, with any of the three. Traefik settings
copied before version 0.0.6 still let each app see its own pass (it opens only
that app): copy them again, or add `Cookie` to `authResponseHeaders`.

## Settings for where things are

These are set where Bottleship is started (environment variables), not in the
browser, so a web page can never choose which files Bottleship writes.

| Setting | What it is | Default |
|---|---|---|
| `BOTTLESHIP_CADDY_DIR` | Bottleship's folder. Mount it at the same path for Caddy. | `/etc/caddy/bottleship` |
| `BOTTLESHIP_CADDYFILE` | Your Caddyfile. | `/etc/caddy/Caddyfile` |
| `BOTTLESHIP_CADDYFILE_EDIT` | Whether the Admin may [edit your Caddyfile](#editing-your-caddyfile) from Bottleship: `on` or `off`. | `on` |
| `BOTTLESHIP_CADDY_ADMIN` | Caddy's admin address. | `http://localhost:2019` |
| `BOTTLESHIP_CADDY_UPSTREAM` | Where Caddy reaches Bottleship. | `localhost:<BOTTLESHIP_PORT>` |
| `BOTTLESHIP_TRAEFIK_DIR` | The folder [Traefik](TRAEFIK.md) reads settings files from. | not set: Traefik is left alone |

### Caddy installed on the server (a system service)

Run Bottleship with access to the folder and the Caddyfile. The folder must be
readable by Caddy (user `caddy`) and writable by Bottleship:

```
sudo mkdir -p /etc/caddy/bottleship
sudo chown <bottleship-user>:caddy /etc/caddy/bottleship
```

Caddy's admin API is on `localhost:2019` by default. A Bottleship container can't
reach the server's `localhost`, so either run Bottleship with `network_mode: host`,
or use a socket file (next section).

### Caddy in a container

Give Caddy's admin API a socket file in a folder both containers mount. Add to
the global options at the top of your Caddyfile:

```
{
	admin unix//run/caddy/admin.sock|0666
}
```

Then, in compose:

```yaml
services:
  caddy:
    image: caddy:2
    ports: ["80:80", "443:443"]
    volumes:
      - ./Caddyfile:/etc/caddy/Caddyfile
      - ./bottleship-folder:/etc/caddy/bottleship:ro
      - caddy-admin:/run/caddy
      - caddy-data:/data
  bottleship:
    image: bottleship
    read_only: true
    cap_drop: [ALL]
    security_opt: ["no-new-privileges:true"]
    ports: ["8585:8585"]          # for using Bottleship at home
    environment:
      BOTTLESHIP_CADDY_ADMIN: unix:/run/caddy/admin.sock
      BOTTLESHIP_CADDY_UPSTREAM: bottleship:8585
    volumes:
      - bottleship-data:/data
      - ./Caddyfile:/etc/caddy/Caddyfile:ro
      - ./bottleship-folder:/etc/caddy/bottleship
      - caddy-admin:/run/caddy
volumes:
  caddy-admin:
  caddy-data:
  bottleship-data:
```

Bottleship's container runs as user 65532, so `./bottleship-folder` must be writable by
that user: `sudo chown 65532 bottleship-folder`. The Caddyfile is read-only (`:ro`) here; to change
it from Bottleship, see [Editing your Caddyfile](#editing-your-caddyfile). If the folder is not writable, the Proxy page shows only
`Permission denied (os error 13)`: the folder must be owned by, or writable for, the user
Bottleship runs as.

## Caddy with the Cloudflare plugin (certificates by DNS)

A Caddy built with the [Cloudflare DNS module](https://github.com/caddy-dns/cloudflare) gets its
certificates by a **DNS challenge**: it proves the name is yours by adding a short-lived record to
your Cloudflare zone, so it needs **no open ports and no visit from the internet**. That suits a
home server behind a router, behind a Cloudflare Tunnel, or one that serves a wildcard name
(`*.example.com`) for Bottleship's subdomains. Bottleship works with it as with any other Caddy:
it only adds its own file, and Caddy's certificate settings stay yours.

**The token stays with Caddy.** Bottleship never sees, stores or writes it. You put its name in your
Caddyfile and its value in Caddy's environment:

1. **Make a token** in Cloudflare (My Profile → API Tokens → Create Token → Custom) with only
   **Zone · DNS · Edit** and **Zone · Zone · Read**, limited to the one zone (the plugin's own
   requirements). It is a different token from the one on Bottleship's Settings → Cloudflare page.
2. **Get a Caddy with the plugin.** Download one at caddyserver.com/download (pick
   `caddy-dns/cloudflare`), or build it: `xcaddy build --with github.com/caddy-dns/cloudflare`.
   `caddy list-modules` should show `dns.providers.cloudflare`. Bottleship needs Caddy 2.8 or newer.
3. **Give Caddy the token as a variable**, not in the Caddyfile. For a system service, make
   `/etc/caddy/cloudflare.env` with one line, `CLOUDFLARE_API_TOKEN=…`, then
   `sudo chown root:root /etc/caddy/cloudflare.env && sudo chmod 600 /etc/caddy/cloudflare.env`.
   Then `sudo systemctl edit caddy` and add:

   ```
   [Service]
   EnvironmentFile=/etc/caddy/cloudflare.env
   ```

   (systemd reads the file as root before Caddy starts, so Caddy's own user can't read the file.)
4. **Tell Caddy to use it for every site**, in the global options at the top of your Caddyfile,
   beside the lines the other sections ask for:

   ```
   {
   	acme_dns cloudflare {env.CLOUDFLARE_API_TOKEN}
   }
   ```

   Bottleship's own file needs nothing more: its site block gets its certificate the same way as
   your other sites. Then follow **Steps** above as usual and restart Caddy once
   (`sudo systemctl restart caddy`) so it picks up the variable; a reload doesn't.

Behind a Cloudflare Tunnel, this is the clean way to give the hop from `cloudflared` to Caddy a
real certificate: set the tunnel's hostname to `https://caddy:443` with **Origin Server Name** as
your domain, and leave **No TLS Verify** off. See [CLOUDFLARE-TUNNEL.md](CLOUDFLARE-TUNNEL.md).

Bottleship's Proxy page reads a Caddyfile that has these lines (the global options, the
`{env.…}` placeholder and a `tls { dns cloudflare … }` block inside a site) without any trouble;
a test covers it.

Not yet tested end to end with a real Cloudflare account: the token's two permissions, the restart
and a real certificate are written from the module's own documentation. The test is part of #394.

## Things to know

- **A home name for Bottleship's own address.** On Settings → Proxy you may type a name that
  only works at home, such as `bottleship.home` or `bottleship.lan`. Bottleship saves it and
  warns, because Caddy can't get a certificate for it from the internet. Give Caddy its own
  (for example `local_certs` in its global options, which makes every site's certificate come
  from Caddy's own authority, so each device has to trust that authority once), point only your
  home DNS at the name (Pi-hole), and never forward it from your router. Hosted websites, and
  the app blocks Bottleship writes for Caddy, still need public names; an app already in your
  Caddyfile can have any name. The daily self-test that checks for a "good certificate" will
  complain about a certificate from Caddy's own authority: that is expected.

- **`bottleship.caddy` holds Bottleship's proxy key.** Anyone who can read it on the
  machine could pretend to be Caddy. Bottleship writes it so others can read it
  (`644`), because Caddy usually runs as its own user. To keep it from other users, put
  Caddy's user in the file's group and run `chmod 640 bottleship.caddy` once: Bottleship
  keeps that mode every time it writes the file (decided by Claude, 2026-11-21, #142).

- **Imports with short paths.** When Bottleship asks Caddy to reload, Caddy reads
  your Caddyfile's imports from its own working folder. Write imports as full
  paths (`/etc/caddy/sites/*.caddy`); the page warns about short ones.
- **Unsaved edits.** Sending to Caddy reloads your whole Caddyfile, the same
  as `systemctl reload caddy`. If you have half-finished edits in it, they are
  loaded too (or Caddy refuses, and nothing changes).
- **The security plugin's local user file** (caddy-security with
  `local identity store`) can't reload while Caddy runs: Caddy's own
  `systemctl reload caddy` fails too. Bottleship reports Caddy's words and changes
  nothing. Use **Write the file only** in step 3 instead: Bottleship writes its file,
  has Caddy check it without loading it (so Caddy's admin address must answer; if it can't be
  reached, nothing is written), and you restart Caddy yourself
  (`sudo systemctl restart caddy`, or restart its container). Then open your
  web address once and go online. Tested 2026-11-13 with Caddy 2.11.9.
- **Cloudflare in front of Caddy.** Visits through it never count as home (see
  "Requests that try to get around Caddy"). Bottleship takes each visitor's address from
  Caddy's `{client_ip}`. If Cloudflare's proxy (the orange cloud) is in front,
  tell Caddy to trust it and where Cloudflare puts the visitor's address, or
  every visitor looks like Cloudflare. In Caddy's global `servers` options:
  `trusted_proxies static <Cloudflare's address ranges>` and
  `client_ip_headers CF-Connecting-IP`. (Not tested yet with a real
  Cloudflare proxy.) For a Cloudflare **Tunnel**, see
  [CLOUDFLARE-TUNNEL.md](CLOUDFLARE-TUNNEL.md).
- **If Bottleship's file goes missing.** An app in your own Caddyfile with
  `import bottleship_gate` uses a piece defined in Bottleship's file. If that file is
  deleted (for example after starting Bottleship from scratch), Caddy refuses your
  whole Caddyfile until Bottleship has sent its file again. Apps whose block Bottleship
  writes aren't affected.
- **The key in `bottleship.caddy`.** Bottleship's file holds a random key that proves a
  request came through your Caddy. Bottleship only believes it from the home
  network or the server itself, never from the internet. Anyone who can read
  `/etc/caddy` can already change your Caddy, so the file needs no extra lock;
  just don't post it anywhere.

## Extra lines for Bottleship's own address

Some things must answer on the same web address as Bottleship. The usual one is Matrix: other
servers look for `https://your-address/.well-known/matrix/server`, and a second block for the
same address in your Caddyfile would clash with Bottleship's. On **Settings → Proxy → More**, the
**Extra lines for Bottleship's own address** box takes lines that go first inside Bottleship's
block, word for word. For Matrix:

```caddy
handle /.well-known/matrix/* {
	header Access-Control-Allow-Origin *
	respond /.well-known/matrix/server `{"m.server": "matrix.example.com:443"}` 200
}
```

- The Admin's alone, with a two-factor code (or passkey) for every save.
- Caddy has to accept the lines first. If it refuses, the old lines and the old file stay, and what
  you typed stays in the box with Caddy's words.
- Lines that don't close their braces or quotes, or that would end Bottleship's block early and
  start another, are refused before Caddy is asked. So is any line naming an `X-Bottleship-`
  header (Bottleship trusts those only from its own block), a character that isn't text, or more
  than 4,096 characters.
- The lines are kept in Bottleship's settings and written to its Caddy file, so don't put anything
  in them you wouldn't put in your Caddyfile. The activity list says they changed, never what they
  said.
- Empty the box to take them away.
- They are for Bottleship's own address only. Your other sites are changed in your Caddyfile (see
  "Editing your Caddyfile").

## Safety rules for browsers

Caddy sends a few safety rules (headers) with Bottleship's own pages and its other sites, on by
default (#417). They tell the visitor's browser:

- `Strict-Transport-Security: max-age=31536000`: always use https here, for a year. Without
  `includeSubDomains` and never `preload`, because your other apps on subdomains may not all be on
  https, and a wrong one is very hard to undo.
- `Permissions-Policy`: no camera, microphone, location, payments or USB on these pages.
- `Cross-Origin-Opener-Policy` and `Cross-Origin-Resource-Policy` `same-origin`: other sites can't
  open Bottleship's pages as their pop-up or embed its files.

Each is set only where Bottleship's own answer hasn't set it already (`?` in Caddy's `header`). The
subdomains Bottleship hosts and the apps behind its sign-in don't get them: they may embed things these
would break. On the **More** tab, **Safety rules for browsers** switches them off (the Admin only),
for when something stops working. Browsers keep "always use https" for a year even after it is off.

## The access log for GeoMetrikks

On the **More** tab, **Access log for GeoMetrikks** has your Caddy write a log of visits to
Bottleship, its other sites, the subdomains it hosts and the apps behind its sign-in, for
[GeoMetrikks](GEOMETRIKKS.md) to read. It is off until you switch it on, and only the Admin can.

- Caddy writes it at `/var/log/caddy/bottleship-access.log` inside Caddy's container (change it with
  `BOTTLESHIP_CADDY_ACCESS_LOG` on Bottleship: a file under `/var/log/` ending in `.log`). Mount that
  folder into GeoMetrikks read-only. Caddy keeps three old files of 10 MB each.
- Each line has the visitor's address, the site and page without anything after `?`, the time and
  the answer. No header is written (cookies, keys, browser, referrer). Left out entirely: Caddy's
  calls to Bottleship (`/.bottleship/…`), heartbeat addresses (their secret is in the path), Git
  webhooks and `/metrics`.
- Apps behind the sign-in that put a secret in the page's path (a Nextcloud share link
  `/s/<token>`, an Immich share) have it logged: cutting the part after `?` doesn't help there.
- Needs Caddy 2.8 or newer (`log_skip`). If a proxy such as Cloudflare stands in front of Caddy, set
  Caddy's `trusted_proxies` so the log has the visitor's address, not the proxy's. The tunnel switch
  on Settings → Proxy (#421) doesn't change this log: it only changes what Bottleship is told.
- The file is readable by everyone in Caddy's container (mode 0644), so GeoMetrikks can read it
  through a read-only mount.
- Your own sites in your Caddyfile can join with `import bottleship_log` in their blocks. While the
  switch is off, that line does nothing.
- Saving sends to Caddy at once (or, with **Save, and I'll restart Caddy**, only writes it, for
  Caddy builds that can't reload). If Caddy refuses (for example it can't write to that folder),
  nothing changes and Caddy's own words are shown.
- Traefik and nginx write their own logs; GeoMetrikks' guide says how to point it at them.
- Say so on your Privacy page: the template has a "Visitor map" paragraph for it.
