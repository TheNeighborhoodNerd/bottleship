# Other logins and linked accounts

See also [Passkeys](PASSKEYS.md): signing in with a phone, a security key or this computer's
fingerprint or face, with no password (once Bottleship is online).

Bottleship can let people sign in with a **sign-in service** you already run or
use: AuthPortal, Pocket ID, Authentik, Keycloak, and any other service
that speaks *OpenID Connect*. Bottleship never sees anyone's password there: the
person signs in on the service's own page, and the service tells Bottleship who
they are.

People can also reach **one account in several ways**: their Bottleship password,
Jellyfin, Plex, and each sign-in service. They add and remove these on their
account page.

## Adding a sign-in service

You need an admin signed in with two-factor.

1. Open **Settings → Sign-in options**. At the top is **the address to give
   the service**, such as `https://bottleship.example.com/login/with/back`. It is
   built from the address you opened Bottleship with, so open Bottleship the way people
   normally reach it first.
2. At the service, register Bottleship as a new *client* (some services say
   *application* or *OAuth client*). Give it that address as its *redirect
   URI* or *callback URL*, and allow the scopes `openid`, `profile` and
   `email`. The service gives you a **client ID** and a **client secret**.
3. Back in Bottleship, fill in:
   - **The service's address**: its *issuer*, exactly as the service shows
     it, such as `https://auth.example.com`. Bottleship reads the service's
     published settings from there and checks them before saving.
   - **Client ID** and **Client secret**. The secret is locked with Bottleship's
     key file and never shown again.
   - **Name on the button**: the sign-in page says "Sign in with" and this
     name.
   - **Who may come in** (below).
4. **Add the service.** Its button is now on the sign-in page.

Plain `http://` addresses work only for services on your home network or on
the same machine. Anything on the internet must use `https://`.

### Who may come in

By default, **only people who already added this service to their Bottleship
account** may sign in with it. Nobody gets a new account by surprise.

Tick **Make an account for someone the first time they sign in** to let new
people in. They get a **User** account named after their name at the service.
If that name is taken here, or breaks Bottleship's name rules, no account is made
and they are told to sign in another way or ask you.

With new people allowed, you can also list **email domains**, such as
`example.com, family.org`. Then only people whose email *the service has
confirmed* ends in one of them get a new account. **Use this for any big
public service**, where anyone in the world has an account.

These rules apply only to making new accounts. Someone already linked always
gets in. To keep someone out, block or delete them at the service, or delete
their Bottleship account (with new people turned off, so it isn't made again).

### AuthPortal

1. In AuthPortal, sign in as an admin and open **OAuth Clients**. Add a client
   named Bottleship with Bottleship's address from step 1 as its *redirect URI*, and the
   scopes `openid`, `profile` and `email`. Copy the client ID and the secret
   it shows once.
2. In Bottleship, the service's address is AuthPortal's `OIDC_ISSUER` (the same as
   its `APP_BASE_URL` unless you set it), such as `https://auth.example.com`.

AuthPortal asks people the first time whether to let Bottleship see who they are.

**Known problem (AuthPortal 2.0.7 with Jellyfin 12):** AuthPortal 2.0.7 sends
Jellyfin's sign-in a password field that Jellyfin 12 no longer reads, so
Jellyfin people can't sign in to AuthPortal itself. This is AuthPortal's bug,
not Bottleship's. AuthPortal with Plex isn't affected. Bottleship can also sign people in
with Jellyfin directly ([Signing in with Jellyfin](JELLYFIN.md)).

### Pocket ID

1. In Pocket ID, open **OIDC Clients → Add OIDC Client**. Name it Bottleship, give
   it Bottleship's address from step 1 as its *callback URL*, and keep PKCE on. Copy
   the client ID and secret.
2. In Bottleship, the service's address is Pocket ID's `APP_URL`, such as
   `https://id.example.com`.

Pocket ID doesn't confirm email addresses by default, and people can change their own. Bottleship
checks whether a service says an address is confirmed, so with Pocket ID's defaults the email
domains rule refuses everyone rather than letting the wrong people in. Use allowed groups in
Pocket ID instead ([POCKET-ID.md](POCKET-ID.md)).

## Ways to sign in (the account page)

Everyone's account page has a **Ways to sign in** section. It lists the ways
into the account, and lets the person:

- **add** a sign-in service, Plex or Jellyfin. They sign in there at that
  moment, which proves that account is theirs;
- **remove** one, but never the last one;
- **set a Bottleship password**, if their account was made from Jellyfin, Plex or a
  sign-in service and has none yet.

To make any of these changes, Bottleship asks for the person's **Bottleship password**
first. An account without one instead needs a sign-in in the **last 10
minutes**; otherwise the page asks them to sign out and in again.

When a way to sign in is added or removed, or a first password is set, Bottleship
emails the account's confirmed address (if email is set up), so someone who
got in can't quietly add their own way in.

Each service can be linked once per account, and each person at a service can
reach only one Bottleship account. If someone tries to add an account at a service
that is already linked to someone else here, Bottleship refuses and tells them to
ask an admin.

Linking is never automatic. Bottleship never joins accounts because the names or
emails match: a person at a service is known only by the service's own
lasting id for them.

## Checking and removing a service

- **Check** reads the service's published settings and keys again. If
  something is wrong (the service is down, its address changed), the page
  says what went wrong.
- **Remove** removes the service *and everyone's link to it*. Anyone who could
  only sign in that way can't sign in any more; give them a new password on
  the Users page, or add the service again and ask them to link it.

## For the curious: what Bottleship checks

Bottleship uses the standard *authorization code* flow with PKCE. Each sign-in is
tied to the browser that started it, used once, and good for 10 minutes. The
service's answer (the *ID token*) is checked for its signature, made with
the service's published keys, and for its issuer, audience, expiry and the
one-time value Bottleship sent (the *nonce*). Unsigned tokens, and tokens signed
with the client secret instead of the service's keys, are refused. Bottleship
follows no redirects when it talks to the service, and never reaches
link-local addresses or its own back rooms.

## Not built (yet)

- Bottleship as a sign-in service for other apps (it is only a client for now).
- Groups or roles from the service.
- Joining two existing Bottleship accounts into one.
- Admins linking a service for someone else.
