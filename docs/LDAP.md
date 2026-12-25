# Apps that sign in with LDAP (lldap beside Bottleship)

Most apps sit behind Bottleship's sign-in (see [CADDY.md](CADDY.md#putting-apps-behind-bottleships-sign-in)):
one sign-in to Bottleship opens every app you're allowed. That works in a **browser**.

Some apps are also used **outside a browser**: Jellyfin's TV and phone apps, Nextcloud's desktop
app, a Gitea or Forgejo `git push`. Those ask for a user name and password themselves, so they
can't go through Bottleship's sign-in. Many of them can check that password against an **LDAP
directory** instead, so your household has one password for all of them instead of one per app.

Bottleship doesn't have an LDAP directory of its own yet. This guide sets up **lldap**, a small,
well-kept LDAP server with a simple web page, beside Bottleship.

## What you get, and what you don't

- **One list of people for the LDAP apps.** Add someone to lldap once, and every app connected
  to it lets them in with the same name and password.
- **It's a separate list from Bottleship's.** Bottleship's accounts and lldap's aren't linked: a
  person who uses both has two passwords, unless they choose the same one. Use the same user
  names in both to keep things simple.
- **Only for apps that need it.** An app that's only ever used in a browser is simpler behind
  Bottleship's sign-in, with no LDAP at all.

## 1. Start lldap

Make a folder of its own for it, apart from Bottleship's (so updating Bottleship never touches
lldap), and put this in it as `compose.yaml`:

```yaml
name: lldap
services:
  lldap:
    image: lldap/lldap:v0.6.3-alpine
    restart: unless-stopped
    ports:
      # lldap's web page, for this server only: Caddy puts it behind Bottleship's sign-in.
      - "127.0.0.1:17170:17170"
      # LDAP itself (3890) is NOT published: apps reach it over the ldap network below.
    volumes:
      - lldap-data:/data
    environment:
      - TZ=UTC
      - LLDAP_LDAP_BASE_DN=dc=home,dc=lan
      - LLDAP_JWT_SECRET=paste-the-first-secret-here
      - LLDAP_KEY_SEED=paste-the-second-secret-here
      - LLDAP_LDAP_USER_PASS=paste-the-admin-password-here
    networks:
      - ldap

volumes:
  lldap-data:

networks:
  ldap:
    name: ldap
```

Make the two secrets and the admin password, each a long random line:

```sh
openssl rand -hex 32
```

Run it three times and paste one result into each of the three lines. (Hex has no `$`, which
Compose would otherwise try to read as a variable.) Keep the admin password somewhere safe,
like a password manager. Then, in that folder:

```sh
chmod 600 compose.yaml
docker compose up -d
```

`chmod 600` keeps the secrets in the file readable by you alone. lldap reads the admin password
**only the first time it starts**, when it makes the admin account: to change it later, use
lldap's page (editing the file does nothing).

`dc=home,dc=lan` is the name of your directory. Any `dc=…` name works; just use the same one
everywhere below. **Don't change it later**: every app's settings include it.

## 2. Put its web page behind Bottleship

lldap's page can add people and change passwords, so only admins should reach it. In
**Settings → Pages → Subdomains**, add it like any other app: give it its own address (for example
`ldap.example.com`), fill in where Caddy reaches it as `localhost:17170`, and under **Who may
open it** choose **admins** (and "home network only" if you never manage it from outside). Send
to Caddy, open the address, and sign in to lldap as `admin` with the admin password from step 1.

If **Caddy runs in a container** ([CADDY.md](CADDY.md)), its `localhost` is its own container: put
the Caddy container on the `ldap` network too (as in step 4), and use `lldap:17170` instead.

Apps you put on the `ldap` network in step 4 can reach this page directly too, without
Bottleship's sign-in. It still asks for lldap's admin password, which is why that password
must be long and kept only by you.

## 3. Add people and groups

On lldap's page:

1. **Add each person** who should use the LDAP apps, with the same user name they have in
   Bottleship.
2. **Make a group per app**, for example `jellyfin_users`, and put people in it. An app then lets
   in only that group. For the app's own admins, make a second group, for example
   `jellyfin_admins`, and put them in **both** groups. Don't use lldap's `lldap_admin` group for
   this: its members can add people and reset anyone's password.
3. **Make one reading account per app**, for example `jellyfin_bind`, with a long random password
   (`openssl rand -hex 32` again), and put it in lldap's group **`lldap_strict_readonly`**. The
   app uses it to look people up. Never give an app the admin account.

lldap names each person like this, which the app settings below need:

```
cn=sam,ou=people,dc=home,dc=lan
```

and each group:

```
cn=jellyfin_users,ou=groups,dc=home,dc=lan
```

## 4. Connect an app

This step is for an app **in Docker on its own network** (the usual setup). The app must be on
the `ldap` network to reach lldap. In the app's own `compose.yaml`:

```yaml
services:
  jellyfin:
    # ...as it is now...
    networks:
      - default
      - ldap

networks:
  ldap:
    external: true
```

Start lldap first (the `ldap` network is made with it). Then, in the app's LDAP settings, the
server is **`lldap`**, port **`3890`**, and no TLS. That traffic never leaves the server: it stays
on the `ldap` network.

An app with `network_mode: host` (Jellyfin often runs that way, for finding devices), or
installed outside Docker, can't join the `ldap` network. Treat it like an app on another machine
(below): LDAPS, never plain 3890 on your network.

### Jellyfin

Install the **LDAP Authentication** plugin (Dashboard → Plugins → Catalog), restart Jellyfin,
and open the plugin's settings:

| Setting | Value |
|---|---|
| LDAP Server | `lldap` |
| LDAP Port | `3890` |
| Secure LDAP / StartTLS | off |
| LDAP Bind User | `cn=jellyfin_bind,ou=people,dc=home,dc=lan` |
| LDAP Bind User Password | the reading account's password |
| LDAP Base DN for searches | `ou=people,dc=home,dc=lan` |
| LDAP Search Filter | `(memberof=cn=jellyfin_users,ou=groups,dc=home,dc=lan)` |
| LDAP Search Attributes | `uid, mail` |
| LDAP Uid Attribute | `uid` |
| LDAP Username Attribute | `uid` |
| LDAP Admin Base DN | `ou=people,dc=home,dc=lan` |
| LDAP Admin Filter | `(memberof=cn=jellyfin_admins,ou=groups,dc=home,dc=lan)` |

Press **Save and Test LDAP Server Settings** first; it should find the people in the group.

If you also [sign in to Bottleship with Jellyfin](JELLYFIN.md), that sign-in now uses the lldap
password too, since Jellyfin checks it there.

### Other apps

lldap keeps tested settings for many more apps (Nextcloud, Gitea and Forgejo, Home Assistant,
Proxmox, Portainer, Grafana, Vaultwarden and others) at
<https://github.com/lldap/lldap/tree/main/example_configs>. Use the values from this guide for
the server, port and names.

## An app on another machine

LDAP on port 3890 isn't encrypted, so don't publish it on your network. For an app on another
machine, turn on lldap's LDAPS (port 6360, with a certificate; see lldap's own guide), publish
only that port, and point the app at it with TLS on.

## Backups

lldap keeps everything in its `lldap-data` volume. Bottleship's backups don't include it: back it
up the way you back up your other apps' data.
