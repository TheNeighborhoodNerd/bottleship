# A members area

A members area is a part of your Bottleship that only some people can see: a club,
a family, a team. You don't need anything special to make one. It is built
from four things Bottleship already has.

## 1. Make a group

Open **Admin, Groups** and make a group, for example **Members**.

## 2. Limit pages and subdomains to the group

- For a page: open **Admin, Pages**, choose the page, set **Who can see this page**
  to **People in the groups ticked below**, and tick **Members**.
- For a subdomain or an app: choose the same setting on its settings page.

People who are not in the group don't see these pages in their menus, and
opening the address gives them nothing.

## 3. Make an invite that joins the group

Open **Admin, Invite someone** and:

1. Choose how long the link works: 1 to 7 days. The default is 1 day, and
   Bottleship warns you before you choose longer, because a link that is
   out for a long time can be passed around.
2. Each invite is for **one person**. Make one invite per person; once that
   person has joined, the invite stops working. Nobody can use it twice.
3. Tick **Members** under "Put them in these groups".
4. Bottleship makes the code itself (16 letters and numbers, like
   `7K3D-Q9XA-M2PB-HT4C`). You can't type your own, because a chosen code is
   easier to guess. Bottleship keeps only a fingerprint of the code, so it
   cannot show it to you again.
5. Press **Add invite link**.

If you have set up email, you can also type an address to email the invite
to. Bottleship sends it once and does not save the address, but if the mail service
sends back an error, its message might mention the address. It sends at most
10 invite emails an hour.

## 4. Share it

The next page shows the invite three ways. **It is shown only once**, so
share it now.

- **A QR code.** Show it on a screen or print it. A phone camera opens the
  link.
- **A link.** Send it in a message.
- **A code to type**, like `7K3D-Q9XA-M2PB-HT4C`. Capitals, spaces and dashes
  don't matter. People type it at **Have an invite code?** on the sign-in
  page.

Each person chooses their own username and password and is signed in. They
join as a **User**, in the groups you ticked, and they see the members
pages straight away.

## Access that ends

An invite can also say how long each new account lasts. On **Invite someone**, **Access lasts** is
separate from **The link works for**: the link's time is how long people have to use it, the access
time is how long their account lasts, counted from the day they join. Choose **No end** (the default),
7, 30, 90 days, 1 year, or type a number of days from 1 to 3650. The join page tells the person ("This
invite gives you access for 30 days.") and their account page shows the date.

When the time is up the account is **locked**, not deleted. Nobody can sign in with it, by any way in,
and anyone already signed in is signed out at the next request. They see "Your access has ended. Ask the
admin who invited you." only after they have proved who they are, so someone guessing names never
learns whether an account exists. Admins (the Admin and Co-Admins) never run out of access.

On **Users**, **Ending soon** (the next 7 days) and **Access ended** (when it was locked, and whether
the time ran out or an admin locked it) sit above the table, and each member's row says "Access ends
2026-12-25", "No end" or "Locked". **Change access** on a row lets you **give more time** (counted from
the later of now and the old end, which opens an account that ran out), **give no end**, **unlock** one an
admin locked, or **lock now**. It is the same rank rule as the rest: nobody changes their own, or
a higher rank, or an admin's. Making someone a Co-Admin removes their end (a locked account must be
unlocked first). Each change is a line in Activity.

A member with a confirmed email address gets one email three days before the end, if Mail is set up.
Admins can tick **someone's access ends** under Alerts to hear when an account is locked.

Good to know:

- Locking ends Bottleship's access only. Apps behind the gate close at once, but an app's own login (a
  Jellyfin TV app, say) keeps working, and Bottleship does not delete anything in the app. The lists show
  "Still has accounts in" so you can lock them there, or delete the member to remove them.
- A page or stream already open through an app stays open until it is closed: locking stops new requests,
  not a connection that is already running.
- Importing from Jellyfin or Plex never unlocks anyone, and a new password from an admin or by email
  does not either.
- Nothing deletes an account for running out of time. Deleting is always done by hand.

**A sign-in service that lets new people in:** if you allow new people from a service (Jellyfin, Plex or a sign-in service) and a locked person's account there was never linked to their Bottleship account, signing in that way makes them a new account, with no end. Link people's ways in on their account page, or keep new people switched off, if that matters to you.

## Keeping an eye on it

The **Invite someone** page lists the invites still waiting (for example
"2 of 5" used) and, under **Invites that have ended**, who joined with each
one in the last 30 days. You can cancel a waiting invite at any time. An
invite also stops working if the admin who made it stops being an admin.

## Reports: Report a problem

Everyone signed in has **Report a problem** in their account menu (and on the "Something went
wrong" page). Choose what it is (a problem, a request or a question), say it in a few words, and
send it. Under the form, **My reports** lists everything you sent, with where it stands: *New*,
*Working on it*, *Needs an answer*, *Done* or *Won't be done*. Open one to read the admins'
replies and **answer back**; your answer opens it again. Five reports an hour and twenty answers an
hour at most. You only ever see your own reports; the admins' private notes are never shown to you.
On the same page, **Email me when a report of mine is answered or finished** sends the answer to your confirmed address, with a link (off until you tick it, if the admins allow it).

Admins find them under **Settings → Reports** and in the bell at the top (and in any alert place that
ticks "Someone sends a report"). They reply (tick **I need an answer** to ask for one), add team
notes, hand a report to an admin, mark it urgent, and set its status. Alerts about a reply link
straight to the report.

**Report to Dev** opens the project's public tracker for bugs and ideas about Bottleship itself.
Settings → Reports chooses who sees that link: everyone (the default), admins only, or nobody.

## Good to know

- Anyone who gets the link or code can use it, so for a big group pick a short
  time and the real number of people, and cancel it when everyone is in.
- People who join are always Users. You can change a rank afterwards on the
  Users page.
- The code is long and random, so it can't be guessed. Wrong codes typed by
  hand count as wrong tries, so typing many wrong codes from one place makes
  that place wait 15 minutes; an admin can lift that with Unblock.

## Boarding Pass: accounts in apps

A **Boarding Pass** is an invite that also makes the new member's accounts in the apps it
lists, and the way a member asks for an app and an admin agrees (named 2026-12-04, #428).
Bottleship can make people's accounts in apps for you, like Wizarr: **Jellyfin, Immich, Nextcloud,
Komga, PeerTube, Audiobookshelf, Seerr, Vaultwarden, Matrix (Synapse or Tuwunel) and Stalwart (mail)**. Set each up on Settings
→ Apps; the key must be allowed to manage users (see the table below). Other apps can
come as integration files.

| App | What the key must be | When someone is removed |
|---|---|---|
| Jellyfin | an API key | the account is deleted |
| Immich | an API key of an admin with the **admin user** permissions (create, read, update, delete) | **locked** (a new password nobody knows): their photos stay. Immich has no way for Bottleship to sign out phones and browsers already signed in: they keep working until you delete the user in Immich, so do that soon if they shouldn't keep access. |
| Nextcloud | The name and password of a Nextcloud **admin made just for Bottleship** (Nextcloud only lets a real password, not an app password, make users) | **disabled**: their files stay |
| Komga | an API key of an admin | deleted |
| PeerTube | The name and password of an admin | **blocked**: their videos stay |
| Audiobookshelf | an API key of an admin | deleted |
| Seerr | its API key (local sign-in switched on) | deleted |
| Vaultwarden | the admin token; Vaultwarden must be able to send mail (SMTP), or anyone who knows the address could take the invite | **disabled**: their vault stays |
| Matrix (Synapse) | an admin's access token; set **Account domain** to your server name | **deactivated** (not erased) |
| Matrix (Tuwunel 2) | an admin's access token. Tuwunel must allow registration **with a token** (`allow_registration = true` and a `registration_token`); with registration off no account can be made | **deactivated** (not erased); its name stays taken |
| Stalwart (mail), the default kind | an API key of an account made just for Bottleship, with **no password** (see [Stalwart](#stalwart-mailboxes)); set **Account domain** to your mail domain | **nothing is sent**: you get a to-do on App access to lock the mailbox in Stalwart yourself. The key can't. The mailbox and its mail stay. |
| Stalwart (mail, locks automatically) | the same, with a stronger key | **locked**: new sign-ins stop, mail stays |

How names and emails work:

- The account's name is the member's username **in lower case** (Robin → `robin`). Names with
  anything but letters a to z, digits, dots, dashes or underscores, longer than 32, or kept for the
  app itself (admin, root, postmaster and similar) aren't made: App access says why, and you can make
  that one by hand.
- Apps that sign in by **email** (Immich, Komga, Seerr) get the member's confirmed email, or a
  made-up one ending in `@members.invalid` that can never receive mail. Their account page says
  which to sign in with. **Vaultwarden** invites by email, so it's only made for members with a
  confirmed email.
- **Never a takeover:** if the app already has that name or email (in any capital letters),
  nothing is made and App access says so. Bottleship never changes an account it didn't make.
  On Matrix, turn off open registration, or someone could take the name in the moment between
  Bottleship checking and making it.
- Integration files from **plugins** that may make accounts get the member's confirmed email (or
  the made-up one) too, as the built-in ones do.
- If an app links sign-ins from an outside login (OAuth) to accounts by email, a made-up
  `@members.invalid` address could be matched by a login provider that lets anyone claim any
  address. Don't connect such a provider to that app.
- Removing someone never deletes what they stored: apps that hold their things lock or disable the
  account, and you delete it there when you're sure.
### Stalwart mailboxes

An invite that names Stalwart gives the member a mailbox `name@yourdomain` with a new password made
for it, shown once. Works with Stalwart 1.x (the official image `stalwartlabs/stalwart`, checked on
1.1.1) using Stalwart's own accounts. If Stalwart gets its accounts from outside (LDAP, SQL, OIDC),
accounts aren't Stalwart's to make, and this doesn't apply.

**Set it up in Stalwart (once):**

1. Make a role "Bottleship mailboxes" with the permissions `authenticate`, `sysAccountCreate` and
   `sysDomainQuery`, with the built-in **User** role inside it. (Stalwart refuses to give
   permissions the maker doesn't hold, and a new mailbox gets the User role, so the key must hold
   all of it.) For the locking kind, add `sysAccountUpdate` too.
2. Make an account `bottleship` in your mail domain with that role and **no password**. If you made
   it with a password, remove the password once the key exists. An account with no password has
   only its key.
3. Make an API key on that account (permissions: inherit) and set its **allowed IPs** to
   Bottleship's address only. Copy the key once; Stalwart shows it once. That is what you paste
   into Bottleship.
4. Give that role to no other account. Stalwart can't list who holds a role, so look through your
   accounts by eye.

On Settings → Apps, pick **Stalwart (mail)** (or **Stalwart (mail, locks
automatically)**), use Stalwart's web address, and set **Account domain** to the mail domain. The
tile shows how many mail domains Stalwart has.

**What anyone holding the default key can do:** make new ordinary mailboxes with any unused name (so
receive mail sent to addresses like `postmaster@` or `abuse@` if you haven't made them yourself),
make other accounts that can make mailboxes, make themselves new keys that work from anywhere, and
send mail as `bottleship@`. It can't read, change or lock anyone else's mailbox. **The IP limit only
helps until the key is used once from Bottleship's own machine**: from there it can make itself a
key with no limit. Stalwart can't limit the key to the mailboxes Bottleship made.

**What the locking kind's key can also do:** take over any ordinary mailbox (set a new password, read
and send its mail), lock or unlock any ordinary mailbox, and give ordinary mailboxes
account-making rights. Use the default kind unless the automatic lock is worth that.

**After a leak:** delete **every** API key on the `bottleship` account (not just the one you know).
Then in Stalwart's accounts list check each account's roles, permissions, aliases and credentials,
and delete accounts you didn't expect, especially any holding the Bottleship role or any
`sysAccount...` permission. Then make a new key.

**Names and limits:** the mailbox name is the member's username in lower case. Names Bottleship
never makes anywhere (admin, root, postmaster, abuse and similar) and mail names Stalwart itself
doesn't keep (info, marketing, sales, noc, usenet, news, www, uucp, ftp, mail, smtp, imap, pop,
dmarc, autoconfig, autodiscover, list, bottleship, and Stalwart's own report senders noreply-dmarc, noreply-dkim, noreply-spf, noreply-tls, dmarc-reports, tls-reports, tlsrpt) are never made. Each mailbox gets a 5 GiB quota;
change one in Stalwart. A name Stalwart already has, in any capitals, or an alias, is refused and
App access says so: the existing account is not touched. A member removed by hand who joins again
with the same name is refused the same way, until you delete or rename the kept mailbox in Stalwart.

**Removing a member** never deletes the mailbox or its mail. With the default kind App access shows a
to-do, "Accounts to lock by hand", listing the mailbox (for example `robin@example.org`); lock it in
Stalwart (switch off the `authenticate` permission), then press **Done**. The to-do stays across
restarts until an admin presses Done, and the activity log records which admin did. With the locking
kind, Bottleship switches off `authenticate` itself: new sign-ins stop at once and mail still
arrives and is kept. Two things to know about a locked mailbox:

- **Lock before you delete the connection.** Deleting an app connection also deletes its "Accounts to lock by hand" to-dos, while the mailboxes stay unlocked. Lock them first.
- Stalwart hands an account's id out again after the account is deleted. Before it locks a mailbox, the locking kind asks Stalwart for the name behind the stored id, and leaves the account alone if the name is different (App access says so). A new mailbox that gets an id an old note still holds replaces that note.
- A mail app already connected over IMAP can keep reading until it disconnects. Restart Stalwart, or
  delete the account, if that matters. Also look at the mailbox's filters for a forward to somewhere
  else.
- Changing a locked mailbox's role in Stalwart keeps the lock, but setting its permissions back to
  inherit unlocks it. Don't give mailboxes Bottleship made custom permissions: the lock replaces them.


- **With an invite:** tick the app under "Also make accounts in". Whoever joins gets a Jellyfin
  account with their username and a **new password made for it**, which they see once on their
  account page. Their Bottleship password is never sent to an app (Jellyfin isn't behind the gate,
  so a password guessed there must not open Bottleship). Before joining they see which apps and
  where.
- **By asking:** a member opens **Your account → Your apps** and asks for an app. You decide on
  **Settings → App access**. If you agree, Bottleship makes the account with a new password, which
  the member sees once on their account page.
- **Removing someone** (Settings → Users → Delete) also removes the app accounts Bottleship made
  for them. If an app is down then, it is listed on Settings → App access to try again.
- Passwords are made for the app, sent only to it, and kept (locked) only until the person has
  seen them once. Accounts Bottleship
  didn't make are never touched.
