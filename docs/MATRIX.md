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
(for Synapse) the server's version. Invites can make a Matrix account for each new member, and
deleting a Bottleship account never deletes the Matrix one.

## 3. Signing in to Matrix with your Bottleship sign-in

Bottleship isn't a sign-in service itself ([POCKET-ID.md](POCKET-ID.md)); Matrix signs people
in through **Pocket ID**, the same one Bottleship uses. Two rules keep it safe:

- **No account takeovers.** Matrix must never attach a sign-in to an account that already
  exists just because the names match. Leave Synapse's `allow_existing_users` off (its
  default). Someone who already has a Matrix account from an invite signs in with it as before,
  or you link the two by hand.
- **Invites and sign-in must not clash.** An invite makes the account `@name:server`. If Pocket
  ID would make the same name when that person first signs in, Matrix refuses (the name is
  taken) instead of merging. Give people the same name in both, and make the Matrix account by
  invite first, or leave invites off for Matrix and let first sign-in make it.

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

### Tuwunel

In `tuwunel.toml` add an `identity_provider` entry with the same issuer, client id and secret
(see Tuwunel's own page on OpenID sign-in for the exact keys of your version; they have changed
between releases) and give Pocket ID the redirect address Tuwunel shows.

## What has and hasn't been tried

Alerts are tested against a made-up Matrix server (sent, wrong token, bot not in the room,
encrypted room, slow down, server down, a retry that keeps one transaction number). **Not yet
tried against a real Synapse or Tuwunel**, and the sign-in settings above are written from their
documentation, not yet run.
