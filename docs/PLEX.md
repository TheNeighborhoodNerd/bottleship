# Signing in with Plex

With Plex connected, people can sign in to Bottleship with their **Plex account**,
on Plex's own sign-in page. Plex checks the password. Bottleship never sees it, and
Plex stays the place those accounts live.

Only people your Plex server is **shared with** (your "Plex friends") can sign
in this way, plus you.

This is optional. Without Plex, the sign-in page just asks for a Bottleship
username and password, and two-factor if it's on.

## Connecting Plex

You need an admin account **signed in with two-factor**. Whoever controls this
controls who can sign in.

1. Go to **Settings → Sign-in options → Plex**.
2. Press **Connect with Plex**. You go to Plex's own sign-in page. Sign in as
   the Plex account that **owns your server**, and approve "Bottleship".
3. You come back to Bottleship. If Plex doesn't send you back, stay on Bottleship's
   "Waiting for Plex" page: it checks again by itself every few seconds.
4. Under **Your Plex server**, press **Use this server** for yours.

The sign-in page now has a **Sign in with Plex** button under the usual form.

Bottleship keeps the connected account's Plex sign-in locked on the server and never
shows it. It is used only to ask plex.tv which Plex servers you own and who
they are shared with. Bottleship talks to **plex.tv** (over https) and never to your
Plex server itself, so it works wherever Bottleship can reach the internet.

## Signing in

1. Someone presses **Sign in with Plex**. Bottleship sends them to Plex's page.
2. They approve the sign-in there. Plex sends them back to Bottleship.
3. Bottleship checks that your Plex server is shared with them. If it is, they are in.

- The first time, Bottleship makes their account. It has their Plex username, and the
  rank **User**.
- After that, they always come back to the same account, even if their Plex
  name changes. Bottleship links accounts by Plex's own number for the person, never
  by name.
- If they use Bottleship's two-factor, or are admins, the usual code step comes next.
- The check is made **at every sign-in**. If you stop sharing your server with
  someone, they can't sign in any more, even though they have an account.
- If plex.tv isn't answering, the page says so, and it doesn't count as a wrong
  try.

Bottleship's sign-in is tied to one browser: the person who starts it must finish it
in the same browser, within 15 minutes. Starting too many from one address is
slowed down, so nobody can make plex.tv turn Bottleship away.

### Stay careful with Plex's approve page

Plex's page names the app ("Bottleship") and asks the person to approve it. **Only
approve a sign-in you started yourself, just now.** If someone sends you a link
to a Plex page and asks you to approve it, don't: that is how someone could try
to get into an account that isn't theirs. This is how every Plex app signs in,
and Bottleship's pages say it too.

### When the name is already taken

If a Bottleship account that isn't from Plex already has the same name, Bottleship **never
links the two by itself**. The person is told to ask an admin. Either they
change their Plex username, or an admin deletes the Bottleship account if nobody
uses it.

A Plex name with spaces or characters Bottleship doesn't allow in names isn't made
into an account either; the person changes it in Plex.

## Importing your Plex friends

**Import people from Plex** adds everyone your server is shared with who isn't
in Bottleship yet, as a User. Then they can just press **Sign in with Plex**.

- Nobody already in Bottleship is changed.
- Nobody is deleted.
- No passwords exist to copy.

Afterwards, Bottleship shows what it did:

- **Added:** new accounts, ready to sign in with Plex.
- **Already in Bottleship:** left as they were.
- **Not added, name taken:** a Bottleship account already has that name.
- **Not added, bad name:** the Plex name has spaces or characters Bottleship doesn't
  allow.
- **No longer shared with:** Bottleship accounts from Plex whose person your server
  isn't shared with now. They are **signed out** and kept; delete them on the
  Users page if you want.

People in your Plex Home who are "managed" users (no Plex login of their own)
are not imported, because they can't sign in with Plex.

## Passwords

A person can also add Plex to an account they already have, or give an
account made from Plex its own Bottleship password, on their account page (see
[Other logins and linked accounts](OTHER-LOGINS.md)). Until then, a Plex
account has no Bottleship password, so its account page has no password
boxes. An admin sets its email address on the Users page, and turns its
two-factor off with `bottleship reset-two-factor` on the server. Its password is
Plex's:

- people change or reset it **with Plex**;
- Bottleship's own sign-in box doesn't accept it;
- **Make a new password** and `bottleship reset-password` don't apply to these
  accounts;
- "Forgot your password?" sends no email link for them.

## Keeping someone out

Stop sharing your server with them in Plex. Their next sign-in is refused, and
the next import signs out any Bottleship browsers they still have. Deleting their
Bottleship account alone doesn't keep them out: if they are still shared with, they
get a new one at their next sign-in.

## When an account's time runs out

An invite can give an account a number of days (see [MEMBERS.md](MEMBERS.md)). When it runs out the
Bottleship account is locked, and signing in with Plex is refused ("Your access has ended") even if
they are still shared with. Locking never touches Plex: stop sharing your server with them there. The
next import never unlocks anyone.

## Not built (yet)

- "Anyone with a Plex account may sign in", whether or not they're friends of
  your server. Bottleship makes accounts at first sign-in, so this would be open
  registration for the whole internet.
- Plex Home managed users.

## Disconnecting

**Disconnect Plex** makes Bottleship forget the connected account and server. Accounts
from Plex stay, but they can't sign in until Plex is connected again.
