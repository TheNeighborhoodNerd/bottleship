-- Fixes from the review of step 16 (2026-11-15, dev-box).

-- Addresses are matched by a key Bottleship writes: the address in lower case,
-- for every alphabet (SQLite's lower() only knows A to Z, so "ÜNAL@…" and
-- "ünal@…" were two addresses). Existing rows get SQLite's lower case;
-- Bottleship writes the full one from now on.
ALTER TABLE accounts ADD COLUMN email_key TEXT;
UPDATE accounts SET email_key = lower(email) WHERE email IS NOT NULL;
DROP INDEX accounts_by_confirmed_email;
CREATE UNIQUE INDEX accounts_by_confirmed_email ON accounts (email_key)
    WHERE email_key IS NOT NULL AND email_confirmed = 1;

-- "Trust this server's own certificate" (for Proton Mail Bridge, or a mail
-- server of your own): the SHA-256 fingerprint of the certificate the
-- server showed when an admin chose to trust it. Mail then goes only to a
-- server showing exactly that certificate. NULL: checked against the
-- system's list of trusted certificates, as before.
ALTER TABLE mail_settings ADD COLUMN pinned_certificate BLOB;

-- Which account a wrong try was aimed at, when Bottleship knows. A password
-- reset by email clears the tries aimed at that account (wherever they came
-- from), and only those: someone who mistyped their own password and then
-- reset it can sign in at once, while tries aimed at other accounts still
-- count.
ALTER TABLE login_failures ADD COLUMN account_id INTEGER;
