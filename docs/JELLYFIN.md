# Signing in with Jellyfin

With Jellyfin connected, people can sign in to Bottleship with their **Jellyfin
username and password**. Jellyfin checks the password. Bottleship never copies or
keeps it, and Jellyfin stays the place where those accounts live.

This is optional. Without Jellyfin, the sign-in page just asks for a Bottleship
username and password, and two-factor if it's on.

## Connecting Jellyfin

You need an admin account **signed in with two-factor**. Whoever controls this
controls who can sign in.

1. Go to **Settings → Sign-in options → Jellyfin**.
2. Type Jellyfin's address on your home network, like `http://jellyfin:8096`
   or `http://192.168.1.5:8096`.
3. To import users (see below), also add an **API key**. Make one in Jellyfin
   under **Dashboard → API Keys**. Typing a key here also sets Jellyfin up under
   **Settings → Apps**, where dashboards, invites, account requests and Status use
   it. It goes that way only: a key saved under Apps never turns sign-in on.
4. Press **Save the Jellyfin settings**, then **Check Jellyfin**.

The sign-in page now has a **Sign in with Jellyfin** box under the usual one.

Bottleship talks to Jellyfin over plain `http` on your home network, the same way it
reads app widgets. Keep Jellyfin's address on your home network.

## Signing in

- The first time someone signs in with Jellyfin, Bottleship makes their account. It
  has the same name, and the rank **User**.
- After that, they always come back to the same account, even if their name
  changes in Jellyfin.
- An admin can raise their rank on the Users page. If they become an admin,
  they need Bottleship's two-factor too, like every admin once Bottleship is online.
- If Jellyfin isn't answering, the page says so, and it doesn't count as a
  wrong password.

### When the name is already taken

If a Bottleship account that isn't from Jellyfin already has the same name, Bottleship
**never links the two by itself**. The person is told to ask an admin. Bottleship
can't rename accounts, so the admin either renames the person in Jellyfin (then
they sign in again), or deletes the Bottleship account if nobody uses it.

A Jellyfin name with spaces or characters Bottleship doesn't allow in names isn't
made into an account either; rename it in Jellyfin.

## Importing users

**Import users from Jellyfin** adds every Jellyfin user who isn't in Bottleship yet,
as a User. It needs the API key.

- Nobody already in Bottleship is changed.
- Nobody is deleted.
- No passwords are copied.

Afterwards, Bottleship shows what it did:

- **Added:** new accounts, ready to sign in with Jellyfin.
- **Not added, name taken:** a Bottleship account already has that name.
- **Not added, disabled in Jellyfin:** they couldn't sign in anyway.
- **Gone from Jellyfin:** Bottleship accounts whose Jellyfin user no longer exists.
  They are kept; delete them on the Users page if you want.

Importing again later only adds the people who are new.

## Passwords

A person can also add Jellyfin to an account they already have, or give an
account made from Jellyfin its own Bottleship password, on their account page (see
[Other logins and linked accounts](OTHER-LOGINS.md)). Until then, a Jellyfin
account has no Bottleship password, so its account page has no password boxes. An admin sets its email address on the Users page, and turns its
two-factor off with `bottleship reset-two-factor` on the server. Its password is
Jellyfin's:

- people change or reset it **in Jellyfin**;
- Bottleship's own sign-in box doesn't accept it;
- **Make a new password** and `bottleship reset-password` don't apply to these
  accounts;
- "Forgot your password?" sends no email link for them.

## Keeping someone out

Deleting a Jellyfin person's Bottleship account doesn't keep them out: they get a new
one the next time they sign in with Jellyfin. To keep someone out, **disable or
delete them in Jellyfin**. Their next sign-in is refused, and the next import
signs out any Bottleship browsers they still have.

## When an account's time runs out

An invite can give an account a number of days (see [MEMBERS.md](MEMBERS.md)). When it runs out the
Bottleship account is locked, and signing in with Jellyfin is refused ("Your access has ended") even
though Jellyfin is happy with them. Locking never touches Jellyfin: their Jellyfin account and its apps
keep working until you disable or delete them in Jellyfin. The next import never unlocks anyone.

## Plain http at home

Bottleship talks to Jellyfin over plain `http` on your home network, so someone on
that network who can pretend to be your Jellyfin could see the passwords typed
into "Sign in with Jellyfin", or sign in as a Jellyfin person. Admins are
protected by Bottleship's two-factor, so think twice before raising a Jellyfin
account to admin unless you trust everything on your home network.

## Disconnecting

**Disconnect Jellyfin** removes the address and key. Accounts from Jellyfin
stay, but they can't sign in until Jellyfin is connected again.

## Where streams come from

**Activity → Map → Streams** shows what is playing now, and where from: one arc per viewer from their
city back to your home, on a globe or a flat map. Press **Turn on** there first (it needs the two-step sign-in, as do turning it off and saying where home is). Set where your home
is under **Where your home is**, or press **Choose on the map**.

Places are a guess from the internet address: a phone on mobile data or a VPN can show up somewhere
else. If Jellyfin sits behind a proxy (Caddy, nginx, Traefik), add the proxy under Jellyfin's
**Dashboard → Networking → Known proxies** and restart Jellyfin, or every viewer looks like the proxy
and shows as at home. Plex servers connected to Bottleship are shown the same way.

The same switch keeps places for the Map's other tabs: **Visitors**, **Sign-ins** (the ones that
worked and the ones that failed) and **Attacks** (security alerts and tries blocked for guessing),
each by city. Pick **Circles** or **Heat**, choose one person on Streams or Sign-ins, and open a city
in the list, or press it on the map, to see what happened there. See
[PRIVACY.md](PRIVACY.md) for what is kept.

## Jellyfin's own apps

This page is about signing in to **Bottleship** with a Jellyfin account. Jellyfin's TV and phone
apps sign in to Jellyfin directly, so for one password across Jellyfin and other apps used
outside a browser, see [Apps that sign in with LDAP](LDAP.md).
