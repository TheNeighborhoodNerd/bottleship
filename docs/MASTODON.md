# Mastodon with Bottleship

Bottleship works with a Mastodon server in three ways. Each is separate; use what you want.

## 1. The server's tile

Settings → Apps, add **Mastodon** (shows the server's version and how many people were
active this month; needs no more than a token that can read).

For the two numbers only an admin can see, **reports waiting** and **sign-ups waiting**, add
**Mastodon (with admin reads)** instead. Its token needs `admin:read:reports` and
`admin:read:accounts`. A token without them is refused, and Bottleship says so; use plain
**Mastodon** then, which leaves those two out.

Make the token on your server under Preferences → Development → New application. Give it only the
permissions it needs. Bottleship only reads.

## 2. Signing in to Mastodon with a Pocket ID account

Mastodon can sign people in through an OpenID Connect service. Bottleship isn't one itself
([POCKET-ID.md](POCKET-ID.md)); use the Pocket ID you already run for Bottleship. In Mastodon's
`.env.production`:

```
OIDC_ENABLED=true
OIDC_DISPLAY_NAME=Pocket ID
OIDC_ISSUER=https://id.example.com
OIDC_DISCOVERY=true
OIDC_SCOPE=openid,profile,email
OIDC_UID_FIELD=preferred_username
OIDC_CLIENT_ID=…
OIDC_CLIENT_SECRET=…
OIDC_REDIRECT_URI=https://social.example.com/auth/auth/openid_connect/callback
OIDC_SECURITY_ASSUME_EMAIL_IS_VERIFIED=true
```

Give Pocket ID the same redirect address. Mastodon makes a person's account the first time they
sign in, so there's no separate account step; tell new people to sign in there once.

**Never turn on `ALLOW_UNSAFE_AUTH_PROVIDER_REATTACH`.** It would let a sign-in take over an old
Mastodon account that happens to share a name. Someone with an older Mastodon account keeps using
its own login. Deleting a Bottleship account never deletes the Mastodon account.

## 3. Posting a notice on Mastodon too

Notices page (Admin → Notices), under the form: **Mastodon**. Make an application on your
server with only the permission `write:statuses` and paste its token and the server's address
(two-factor admins only). The token is kept locked and never shown again. Then each notice has a
box, **Also post to Mastodon**:

- It is **off every time**, and says plainly that a post is public.
- Only notices for **everyone** can be posted; one only some people can see is refused.
- Each post is in the activity log (also when it fails). A retry sends the same idempotency
  number, so the server never makes two posts.
- If Mastodon refuses (wrong token, no permission, slow down, server off, too long: 480 letters
  at most), the notice is still up here and the page says what went wrong.
- Ending or deleting the notice doesn't delete the post.

Alerts are never posted to Mastodon: they can give away private details.

## What has and hasn't been tried

The tile and the posting are tested against a made-up Mastodon that answers the way the
documentation says (working, wrong token, no permission, server off, slow down). **Not yet tried
against a real Mastodon**, and the sign-in settings above are written from Mastodon's
documentation and not yet run.
