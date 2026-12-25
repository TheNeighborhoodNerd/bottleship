# Matrix with Bottleship

Bottleship works with a Matrix server (Synapse or Tuwunel) in three ways.

## 1. Alerts in a room

See [ALERTS.md](ALERTS.md#alerts-in-a-matrix-room). Make a bot account, join it to an
**unencrypted** room, and paste `matrixs://TOKEN@your.server/!roomid:example.org` as a place
alerts go. Bottleship refuses encrypted rooms (it can't encrypt, so alerts would arrive
unprotected) and says so. Alerts are plain text and never ping the whole room.

## 2. The server's tile and invites

Add **Matrix (Synapse)** or **Matrix (Tuwunel)** under Settings → Apps with an admin
account's access token ([INTEGRATIONS.md](INTEGRATIONS.md)). The tile shows accounts, rooms and
(for Synapse) the server's version. Invites can make a Matrix account for each new member.
The join page and the page that shows the new password say to sign in with that username and
password. The password is one Bottleship makes for Matrix, not the Bottleship one.
Deleting a Bottleship account never deletes the Matrix one, but on Synapse it **deactivates** it:
the person is signed out and removed from their rooms. Their messages stay.

## 3. Signing in to Matrix with your Bottleship sign-in

Bottleship isn't a sign-in service itself ([POCKET-ID.md](POCKET-ID.md)); Matrix signs people
in through **Pocket ID**, the same one Bottleship uses. Two rules keep it safe:

- **No account takeovers.** Matrix must never attach a sign-in to an account that already
  exists just because the names match. Leave Synapse's `allow_existing_users` off (its
  default). Someone who already has a Matrix account from an invite signs in with it as before,
  or you link the two by hand.
- **Pick one way of making accounts.** Matrix never merges the two. If an invite already made
  `@name:server` and the same name then signs in through Pocket ID, the server makes a **second**
  account: Synapse puts a number on the end (`@name1:server`), Tuwunel gives it a random name
  (`@r9j2l3k2gbjoxog:server`). Either way the invite's account is left alone. So either let invites make the Matrix
  account (people sign in with the password Bottleship shows them), or leave Matrix unticked on
  invites and let first sign-in make it.

### Synapse

In `homeserver.yaml`:

```yaml
oidc_providers:
  - idp_id: pocketid
    idp_name: "Pocket ID"
    issuer: "https://id.example.com"
    client_id: "…"          # from Pocket ID → OIDC Clients
    client_secret: "…"
    scopes: ["openid", "profile", "email"]
    allow_existing_users: false
    user_mapping_provider:
      config:
        localpart_template: "{{ user.preferred_username }}"
```

The redirect address to give Pocket ID is
`https://matrix.example.com/_synapse/client/oidc/callback`.

**If your Synapse hands sign-in to Matrix Authentication Service (MAS)**, `oidc_providers` is
not where this goes: MAS keeps its own list of upstream providers (`upstream_oauth2.providers`
in MAS's config), and the redirect address is MAS's, `https://AUTH-ADDRESS/upstream/callback/ID`,
where ID is the provider's id in MAS. The "no takeovers" rule becomes MAS's
`claims_imports.localpart.on_conflict`: leave it on `fail`, its default, so a sign-in whose name
is taken is refused instead of attached (MAS itself warns that attaching can allow an account
takeover). This comes from the Synapse and MAS documentation, **not from a MAS server tried here**,
and what MAS does with accounts made through Synapse's admin API (which is how invites make
accounts) isn't stated there either: try it before relying on it.

### Tuwunel

Tuwunel can sign people in through an OpenID provider (tried with 2.1.1). Its release notes
first mention it in 1.5.0 (31 January 2026); earlier versions don't have it as far as the notes
say, but none was tried. In `tuwunel.toml`:

```toml
[[global.identity_provider]]
brand = "pocketid"
name = "Pocket ID"
client_id = "…"          # from Pocket ID → OIDC Clients
client_secret = "…"
issuer_url = "https://id.example.com"
```

The redirect address to give Pocket ID is your Matrix server's address followed by
`/_tuwunel/sso/callback/CLIENT_ID` (the same client id as above). Set `well_known.client` to
your server's address, or write the address in a `callback_url` line. Your proxy has to pass
`/_tuwunel/` on to Tuwunel. Leave `trusted` off (its default): Tuwunel then never attaches a
sign-in to an existing account because the names match, which is the "no takeovers" rule above.
Keys have changed between releases, so read the example `tuwunel-example.toml` that came with
your version. From the release notes (not tried on those versions): before 2.1.0 the redirect
address was `/_matrix/client/unstable/login/sso/callback/CLIENT_ID`, which still works until
3.0 with a warning when Tuwunel starts, so register the new one at Pocket ID before upgrading
(a changed `callback_url` needs a restart); `sso_aware_preferred` became `oidc_aware_preferred`
in 1.6.1 (the old name is still accepted); and from 2.1.1 `update_displayname` and
`update_avatar` default to `"if_matching"`. A Tuwunel signing in through MAS needs an
`[[global.identity_provider]]` with `brand = "MAS"` as well.

## What has and hasn't been tried

**Synapse** (1.165), 2026-12-19: test and real alerts (and an encrypted room, a wrong token, a
bot that isn't in the room, a stopped server), the tile, an invite that made an account,
deleting that member, and the sign-in settings above (with Pocket ID 1.16).

**Tuwunel** (2.1.1, on a throwaway container, never anyone's live server), 2026-12-21, with
Pocket ID 2.19.2:

- Alerts: a test and a real send to a room (room version 12, whose ids have no server name), an
  encrypted room (refused, and nothing posted), a stopped server ("no answer within 10
  seconds"). A bot that isn't in the room, and a wrong token, were checked against Tuwunel's
  answers (403 and 401), which are the ones Bottleship expects.
- Tile: accounts and rooms.
- Invites: a one-use registration token made an account, the same name was refused the second
  time, and removing the member deactivated the account so it could no longer sign in.
- Sign-in: a first sign-in made `@carol` from Pocket ID's name. A Pocket ID user named
  `alice`, when `@alice` already existed, was **not** let into it and got a new account with a
  random name.

Alerts to a server that says "slow down", and the retry, are tested against a made-up server
only. Tuwunel's SSO cookie is marked secure, so sign-in needs your Matrix address on `https`
(as Caddy gives it) outside of a test on `localhost`.
