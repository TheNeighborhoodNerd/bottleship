# Passkeys

A passkey lets you sign in with your phone, a security key, or your computer's own fingerprint or
face check, with no password. It is made for Bottleship's web address and works only there, so a
look-alike site can't use it.

## When you can use them

Passkeys need Bottleship **online at its own web address** (HTTPS, through Caddy). On the home
network only, they can't be used: browsers only allow passkeys on secure, named addresses. Your
account page says so, and the sign-in page doesn't offer them.

If Bottleship's web address changes, passkeys made for the old one can't be used any more. They
stay listed ("Made for old.example.com") so you can remove them; add new ones at the new address.

## Adding one

On **Your account**, under **Passkeys**:

1. Give it a name you'll recognise, like "My phone" or "Office key".
2. Type your password (accounts that sign in through Jellyfin, Plex or another service instead
   need a sign-in in the last 10 minutes).
3. Choose **Add a passkey** and follow your browser or phone.

An account can have up to ten. Each shows when it was added and last used.

## Signing in with one

On the sign-in page, type your username and choose **Sign in with a passkey**. Your device asks
for its PIN, fingerprint or face; that's it. A passkey counts as **both sign-in steps**, so an
admin needs no code from the authenticator app. An admin may even go online, or turn the
authenticator code off, with a passkey as their second step.

When an admin change asks you to **confirm it's you**, accounts with a passkey can choose
**Confirm with a passkey** instead of typing the password.

## Removing one

Choose **Remove** next to it and type your password. Bottleship never removes your **last way to
sign in** (a password, a linked Jellyfin, Plex or other sign-in, or a passkey): add another way
first.

## Admins whose second step is a passkey

Once an admin has a passkey, they may turn the authenticator code off: the passkey is their second
step. While Bottleship is online, such an admin can't sign in with the password alone (Bottleship
says to use the passkey), and can't remove their last passkey there. Losing the device: an admin
removes the account's passkeys on the server with `bottleship reset-two-factor <name>`, like a lost
authenticator app.

## Password resets

A password reset by email, or a temporary password from an admin, removes a **member's**
passkeys (whoever had the account may have added their own). An **admin's** passkeys stay, like
their authenticator code: removing their only second step would let whoever reset the password set
up their own. Unlike a code, though, a passkey signs in on its own: **if an admin account may have
been taken, also remove any passkey you don't recognise** on its account page, or run
`bottleship reset-two-factor <name>` on the server.

## Going home-network-only

At home, passkeys can't be used. An account whose only way in is a passkey can't sign in until
Bottleship is online again: give it a password first.

## Safety notes

- Wrong passkeys count against the address's guessing limit (5 in 15 minutes), like wrong passwords.
  They never count against the account, and wrong passwords or codes for an account never stop its
  passkeys: a stranger who knows a username can't lock its owner out of a passkey sign-in. See
  [Advanced server settings](HARDENING.md).
- Signing in with a passkey for a username that doesn't exist (or has no passkeys) looks the same
  as one that does, so the sign-in page doesn't reveal which accounts exist or have passkeys.
- Adding, removing and refused passkeys are in Settings → Activity.
- Bottleship keeps only each passkey's public key, never anything that could sign in by itself.
