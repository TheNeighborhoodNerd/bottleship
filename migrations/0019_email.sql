-- Email (roadmap step 16, f14 and f41). Everything here is optional: Bottleship
-- works as before with no mail service and no addresses (2026-11-15:
-- "No user should ever HAVE to use a email").

-- The mail service Bottleship sends through. One row, or none until an admin
-- sets it up. The password is sealed with the key file, never stored as
-- typed.
CREATE TABLE mail_settings (
    id              INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    preset          TEXT NOT NULL,
    host            TEXT NOT NULL,
    port            INTEGER NOT NULL,
    security        TEXT NOT NULL CHECK (security IN ('starttls', 'tls')),
    username        TEXT NOT NULL,
    sealed_password BLOB NOT NULL,
    from_address    TEXT NOT NULL,
    from_name       TEXT NOT NULL,
    -- Bottleship's own address for links in emails at home (like bottleship.lan:8585).
    -- Set on the Mail page, which needs two-factor: an admin's browser
    -- naming another address must not move the reset links.
    link_address    TEXT NOT NULL,
    last_problem    TEXT,
    last_sent_at    INTEGER
) STRICT;

-- An optional address on each account. Only a confirmed one is used for
-- reset links (E1): a typo must not send a takeover link to a stranger.
-- Only confirmed addresses are unique, so typing someone else's address
-- (and never confirming it) can't block its real owner.
ALTER TABLE accounts ADD COLUMN email TEXT;
ALTER TABLE accounts ADD COLUMN email_confirmed INTEGER NOT NULL DEFAULT 0;
CREATE UNIQUE INDEX accounts_by_confirmed_email ON accounts (lower(email))
    WHERE email IS NOT NULL AND email_confirmed = 1;

-- One-time links sent by email: confirming an address, or resetting a
-- password. Only the fingerprint is kept. `address` is where it was sent
-- (a confirm link only confirms that address); `password_hash` is the
-- password a reset link was made for (it stops working if that changes).
CREATE TABLE email_links (
    id            INTEGER PRIMARY KEY NOT NULL,
    code_hash     BLOB NOT NULL UNIQUE,
    account_id    INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    purpose       TEXT NOT NULL CHECK (purpose IN ('confirm', 'reset')),
    address       TEXT NOT NULL,
    password_hash TEXT,
    made_at       INTEGER NOT NULL,
    expires_at    INTEGER NOT NULL,
    used_at       INTEGER
) STRICT;
CREATE INDEX email_links_by_account ON email_links (account_id, purpose);

-- "I have no email address: tell an admin" (E3, 2026-11-15). Shown to the
-- Admin and Co-Admins until dismissed, or the person's password is reset.
CREATE TABLE admin_alerts (
    id           INTEGER PRIMARY KEY NOT NULL,
    account_id   INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    raised_at    INTEGER NOT NULL,
    address      TEXT,
    dismissed_at INTEGER
) STRICT;
