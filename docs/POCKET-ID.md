# Signing in to other apps with Pocket ID, beside Bottleship

Some apps have a **"Sign in with…"** button: Grafana, Nextcloud, Immich, Paperless and many
more. They hand sign-in to a separate **sign-in service** that speaks *OpenID Connect* (OIDC).

Bottleship can't be that service yet: it would be the most security-sensitive code in
Bottleship, so it waits for a well-reviewed way to do it.
**Pocket ID** does the job well today, and Bottleship already signs in through it. This guide
puts the two side by side:

- People sign in to **Pocket ID with a passkey** (a phone, fingerprint or security key: no
  password to steal or forget).
- **Bottleship** signs them in through Pocket ID ([OTHER-LOGINS.md](OTHER-LOGINS.md#pocket-id)).
- **Other apps** sign them in through Pocket ID too, each only for the groups you choose.

## What you need

- Bottleship **online with Caddy** ([CADDY.md](CADDY.md)): passkeys only work on `https://`
  addresses.
- A name for Pocket ID, like `id.example.com`, pointing at your server.

## 1. Start Pocket ID

Make a folder of its own for it, apart from Bottleship's, and put this in it as `compose.yaml`:

```yaml
name: pocket-id
services:
  pocket-id:
    image: ghcr.io/pocket-id/pocket-id:v2.19.3
    restart: unless-stopped
    ports:
      # For this server only: Caddy puts it on the internet with https.
      - "127.0.0.1:1411:1411"
    volumes:
      - ./data:/app/data
    environment:
      - APP_URL=https://id.example.com
      - ENCRYPTION_KEY=paste-the-key-here
      # Caddy's requests arrive from this network's gateway; trust only that address to say
      # who the visitor really is, so Pocket ID's limits and log work per person.
      - TRUST_PROXY=172.30.0.1
    networks:
      - pocket-id

networks:
  pocket-id:
    name: pocket-id
    ipam:
      config:
        - subnet: 172.30.0.0/24
```

Make the key with `openssl rand -base64 32` and paste it in. Then, in that folder:

```sh
chmod 600 compose.yaml
docker compose up -d
```

`chmod 600` makes the file readable by you alone, since the key is in it. **Keep a copy of the
key somewhere safe and separate** (a password manager): Pocket ID can't read its own data
without it, and anyone with both the key and the data could sign in to every connected app.

(If `172.30.0.0/24` is already used on your network, pick another private range and change both
lines to match. After a first sign-in, Pocket ID's audit log should show your own address, not
`172.30.0.1`.)

## 2. Put it online

Add Pocket ID to your Caddyfile **on its own, without Bottleship's sign-in**: people need to
reach Pocket ID to sign in to everything else, Bottleship included. Its passkeys protect it.

```
id.example.com {
	reverse_proxy localhost:1411
}
```

Bottleship's **Proxy** page marks addresses without `import bottleship_gate`. For
Pocket ID that's expected: **don't add the gate** to it, or Bottleship's sign-in would stand in
front of the service Bottleship signs in through. (Bottleship also doesn't make a Pi-hole name for
addresses you add to the Caddyfile yourself; add `id.example.com` there by hand if you use it.)

**If Caddy runs in a container**, put it on the `pocket-id` network instead, and use
`reverse_proxy pocket-id:1411`. In Caddy's own `compose.yaml`:

```yaml
services:
  caddy:
    # ...as it is now...
    networks:
      - default
      - pocket-id

networks:
  pocket-id:
    external: true
```

Start Pocket ID first (it makes the network). The `127.0.0.1:1411` line is then optional, and
`TRUST_PROXY` must be Caddy's address on that network instead of `172.30.0.1`.

Reload Caddy, then open **`https://id.example.com/setup`** straight away: make your admin account
and add a passkey. That page works only until the first account exists. If it says an account
already exists and you didn't make one, stop: `docker compose down`, delete the `data` folder, and
start again.

## 3. People and groups

Choose one way to add people, up front:

- **By hand in Pocket ID** (this section), or
- **copied from lldap**, if you run it for LDAP apps (the end of this page). Then lldap is where
  people and groups are managed, and you skip this section.

In Pocket ID, under **Administration**:

1. **Users:** add each person, with the same user name and email address as in Bottleship. Each
   gets a link to add their own passkey.
2. **User groups:** make one for everyone who may sign in to Bottleship (for example
   `household`), and one per app, for example `grafana_users`, plus an admins group where an app
   has admins, for example `grafana_admins`.

Leave **sign-ups** off (Pocket ID's default): only people you add can get in.

## 4. Sign in to Bottleship with Pocket ID

Follow [OTHER-LOGINS.md](OTHER-LOGINS.md#pocket-id). Then, on the Bottleship client in Pocket ID,
open the **Access** tab and tick your `household` group: a new client may let **nobody** in until
a group is chosen. People then link Pocket ID to their Bottleship account on their account page
(**Ways to sign in**), and sign in with a passkey from then on.

## 5. Connect an app

**Keep the app behind Bottleship's sign-in** too ([CADDY.md](CADDY.md#putting-apps-behind-bottleships-sign-in)).
Bottleship decides who may open the app at all, and Pocket ID decides who the app signs in. If
you ever take an app out from behind Bottleship's sign-in, turn off the app's own password form
(Grafana: `disable_login_form = true`), or its built-in admin password becomes the only lock.

For each app, in Pocket ID: **Administration → OIDC Clients → Add OIDC Client**.

- **Name:** the app's name.
- **Callback URL:** the address the app gives for this (each app's own guide says; Grafana's is
  below).
- **Access** tab: choose **Selected user groups** and tick the app's group. Anyone else sees
  "You are not allowed to access this service". Someone you take out of the group loses access
  at their next sign-in refresh (an app may keep its own session open a little longer).

Copy the **client ID** and **secret** into the app: the secret is shown **only once**. **Show
more details** on the client lists the addresses the app needs (authorization, token, user info).

### Grafana

In Pocket ID, the callback URL is `https://grafana.example.com/login/generic_oauth` (with your
Grafana's address).

In Grafana: **Administration → Authentication → Generic OAuth**:

| Setting | Value |
|---|---|
| Client ID, Client secret | from Pocket ID |
| Scopes | `openid email profile groups` |
| Auth URL, Token URL | from **Show more details** in Pocket ID |
| API URL | leave empty |
| Auth style | Auto Detect |
| Email attribute name | `email:primary` |
| Role attribute path | `contains(groups[*], 'grafana_admins') && 'Admin' \|\| 'Viewer'` (type the two bars without backslashes) |
| Allow sign up | on (Pocket ID's Access tab already limits who gets in) |

Grafana must know its own `https://` address: set `root_url` in `grafana.ini` (for example
`https://grafana.example.com/`).

**Don't** turn on Grafana's `oauth_allow_insecure_email_lookup`. It matches people by email
address, and Pocket ID lets people change their own email without checking it, so anyone
allowed into Grafana could take over the Grafana admin's account.

### Other apps

Pocket ID keeps tested settings for nearly a hundred apps at
<https://pocket-id.org/docs/client-examples>. If an app's guide asks you to "look users up by
email", be careful for the same reason as Grafana.

## Copying people from lldap (optional)

If you run lldap for apps that sign in with LDAP ([LDAP.md](LDAP.md)), Pocket ID can copy its
people and groups from there, so you add each person once.

1. Put Pocket ID on the `ldap` network too ([LDAP.md](LDAP.md), step 4: add `ldap` next to
   `pocket-id` under `networks`, and the `ldap` network as `external: true`).
2. In lldap, make a reading account for Pocket ID (`pocketid_bind`, in `lldap_strict_readonly`).
3. In Pocket ID: **Administration → Application Configuration → LDAP**:

| Setting | Value |
|---|---|
| LDAP URL | `ldap://lldap:3890` |
| LDAP Bind DN | `cn=pocketid_bind,ou=people,dc=home,dc=lan` |
| LDAP Bind Password | the reading account's password |
| LDAP Base DN | `dc=home,dc=lan` |
| User Search Filter | `(objectClass=person)` |
| Groups Search Filter | `(objectClass=groupOfNames)` |
| User Unique Identifier Attribute | `uuid` |
| Username Attribute | `uid` |
| User Mail Attribute | `mail` |
| User First Name Attribute | `givenName` |
| User Last Name Attribute | `sn` |
| Group Members Attribute | `member` |
| Group Unique Identifier Attribute | `uuid` |
| Group Name Attribute | `cn` |
| Admin Group Name | leave empty |

**Leave "Admin Group Name" empty** unless you need it: members of that lldap group become full
Pocket ID admins, who control sign-in to every connected app. If you set it, use a group of its
own, never `lldap_admin`.

Save and sync. People still add their own passkeys in Pocket ID.

## Backups

Pocket ID keeps everything in its `data` folder. Back it up with Pocket ID **stopped**
(`docker compose stop`, copy the folder, `docker compose start`): copying its database while it
runs can give a broken copy. Keep the `ENCRYPTION_KEY` apart from those backups, in your password
manager. Bottleship's backups include neither.
