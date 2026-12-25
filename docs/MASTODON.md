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
Mastodon account that happens to have the same email address. Someone with an older Mastodon
account keeps using its own login. If they sign in through Pocket ID anyway, Mastodon refuses when
the email address is the same, and otherwise makes a second account (with a number on the end,
`name_1`, if the name is taken). Deleting a Bottleship account never deletes the Mastodon account.

**What `OIDC_SECURITY_ASSUME_EMAIL_IS_VERIFIED=true` does.** Mastodon then records whatever
address the login service sends as confirmed, without checking it. Keep the line only if people
can't type their own address at the login service; otherwise leave it out, and Mastodon emails a
new person to confirm (unless the service itself says the address is checked). With another
OpenID service than Pocket ID, leave it out unless you know how that service checks addresses.

**Don't let usernames move at the login service.** With `OIDC_UID_FIELD=preferred_username`,
Mastodon finds a person's account by that name. Don't let people change their username there, or
give a removed person's username to someone new: they would get the old Mastodon account.

(The three paragraphs above are partly from reading Mastodon 4.5's source; signing in without the
email line, and a changed username, were not tried.)

**Telling a new person when they join.** Under Settings → Users → Invites → Join pages, add a step
**After joining**: say to sign in to Mastodon once with Pocket ID, and give the step a button with
your server's address. If they don't have a Pocket ID account yet, say in the same step how they
get one. A **Standard** step is read by every invite; a step in a set of your own, only by the
invites that use that set.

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

Tried against a real Mastodon (5.0.4) on 2026-12-19: both tiles, posting a notice (and a wrong
token, a token without permission, a stopped server, a notice not for everyone), and the sign-in
settings above with Pocket ID 1.16.

Tried again on 2026-12-24 against Mastodon 5.0.4 with Pocket ID 3.4.0, on a closed network with
made-up people: both tiles (3 reports and 2 sign-ups waiting were counted right; a token without
the admin permissions was refused); the sign-in lines as the app's **Change** page gives them (a
new person signed in through Pocket ID with a login code, and Mastodon made their account); the
**After joining** step with its button; and notices (one post each, ending and deleting a notice
left its post, a notice made straight after deleting another got its own post, a notice not for
everyone was refused, and with a wrong token, a token that can't post, or Mastodon stopped behind
its proxy the notice stayed up and the page said why it wasn't posted).

Not tried: a passkey at Pocket ID (a login code was used), another OpenID service than Pocket ID,
real mail, and a Mastodon that talks to other servers. A server that says "slow down" is tested
against a made-up Mastodon only.
