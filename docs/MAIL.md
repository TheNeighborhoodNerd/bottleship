# Email in Bottleship

Email is **optional**. Bottleship works without it, and nobody ever has to give
Bottleship an email address.

With a mail service connected, Bottleship can:

- send a **password-reset link** to people who forgot their password, if they
  added and confirmed an email address;
- tell the Admin and Co-Admins by email when someone asks them for a new
  password.

## Connecting a mail service

You need an admin account **signed in with two-factor** (a code from your
phone app as well as your password). Whoever controls
Bottleship's mail controls its password-reset links, so only such an admin can
change anything here.

1. Go to **Settings → Email**.
2. Pick your mail service from the list. This fills in its server, port and
   encryption for you.
3. Type the **username** (for most services, your full email address) and the
   **password**.
4. Type the address mail should come **from**, and a name to show with it if
   you want one.
5. Press **Save the mail settings**.
6. Under **Send a test email**, type your own address and press the button.
   Check that it arrived, and look in your spam folder too.

If the test fails, the Email page shows what the mail service said.

Bottleship only uses encrypted connections. The password is stored locked with
Bottleship's key file and is never shown again. If you change the server, port,
encryption or username, type the password again.

### Notes for some services

- **Gmail:** turn on 2-Step Verification in your Google account, then make an
  **app password** and use that. Your normal password won't work.
- **iCloud Mail:** make an **app-specific password** in your Apple Account
  settings (account.apple.com), and use that.
- **Proton Mail:** it needs **Proton Mail Bridge** (part of Proton's paid
  plans) running on a computer on your network. Type that computer's address as
  the server, and the username and password Bridge shows you. The port is 1025.
  Bridge normally only accepts connections from its own computer, so it may need
  setting up to accept them from Bottleship's server.

  Bridge uses a certificate of its own, which no public list trusts. Under
  **The server's certificate**, choose **Trust this server's own certificate**,
  then save:
  1. Bottleship connects to Bridge once and remembers that one certificate.
     Under **Status**, **Trusted certificate (SHA-256)** shows its fingerprint.
  2. Compare it with the certificate Bridge shows (in Bridge's settings, or by
     exporting its certificate). They should match. If they don't, something
     between Bottleship and Bridge isn't Bridge: choose the other option, and
     find out why before trusting anything.
  3. From then on, mail only goes to a server showing exactly that certificate.
     The connection is always encrypted, and the password is only sent after
     the certificate matches.

  If Bridge is set up again, it may make a new certificate. Mail then stops
  with "the mail server showed a different certificate", and nothing is sent.
  If you expected that, save the Mail settings again to trust the new one, and
  compare the fingerprint again.

  This has been tested with a mail server using its own certificate, the way
  Bridge does, but not yet with Proton Mail Bridge itself.
- **Outlook.com:** Microsoft has been turning off password sign-in for sending
  mail. If the test email fails, another service may work better.
- **Stalwart, or your own mail server:** type its address, like
  `mail.example.com`. Use port 587 with STARTTLS, or port 465 with TLS. Both
  are ways of locking the connection. If one fails, try the other.

## Email addresses on accounts

Anyone can add an email address on their **Your account** page. They need to
type their password to do it. An admin can also set one on the **Users** page,
but not for someone ranked above them.

Bottleship emails a **confirm link** to every new address. The address is only used
for reset links once that link has been opened. Each link works once. It
stops working after 24 hours.

This counts for an address an admin sets too: it gets a confirm link, and reset links go
there only after its owner opens it (#424). An address nobody has confirmed can't block its
real owner either: when they confirm it on their own account, it's theirs.

This stops a typo from sending a reset link to a stranger.

## Forgot your password?

The sign-in page has a **Forgot your password?** link. It offers two ways:

- **With your email address.** If an account has that confirmed address, Bottleship
  sends it a link. The link works once, for an hour. Using it signs out every
  browser on the account. Two-factor stays on.
- **No email address on your account?** The person types their username, and
  the Admin and Co-Admins see an alert on the admin home and the Users page.
  An admin then picks **Make a new password** for them. If an admin has a
  confirmed address and mail is set up, they get an email too.

Both ways always give the same answer, so nobody can use them to find out
which accounts or addresses exist. Tries are counted two ways (#415): 5 tries in
15 minutes for the same account (the same email address or username) from one
address stops that address for that account, and 20 tries in 15 minutes from one
address, whatever was asked, stops the address. So one person's tries don't stop
others sharing the address (a household or a phone network) from asking for their
own accounts. A stranger elsewhere can't stop anyone. An admin
can lift either stop early from the blocked list, or with `bottleship unblock all`. Bottleship sends at most 3 reset links
per account per hour, and at most 1 alert per account per hour. Alerts are kept
for 7 days.

The Admin's own account can only be reset on the server:

```sh
docker compose exec bottleship bottleship reset-password <your username>
```

## Contact form messages

First turn on **Contact forms** in **Settings → Optional features**; they are off until you do. While
they are off, a page's contact form line draws nothing and the Inbox is hidden (messages already
kept stay kept).

When someone sends a message with a page's contact form (step 33), each admin with a confirmed
email address gets "New message on your site" with the message in the email. The subject is
always the same: nothing a visitor types goes into the email's headers, so reply by copying their
address from the email (or from Settings, Messages). Messages that look like spam aren't emailed.

## Links in emails

Links in emails always use Bottleship's own address. Online, that is the domain on
the Caddy page. At home, it is **Bottleship's address, for links in emails**, on the
Email page. It starts as the address you are using when you save the mail
settings. Links never use an address a visitor typed in.

If Bottleship's address at home changes, change it on the Email page too.

## Stopping email

On the Email page, **Stop sending email** removes the mail service and its
password. Reset links stop until you connect a service again. The "tell an
admin" way keeps working without email.
