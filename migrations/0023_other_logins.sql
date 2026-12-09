-- Other logins and linked accounts (roadmap step 19, f56 and f57).

-- Sign-in services that speak OpenID Connect (AuthPortal, Pocket ID,
-- Authentik, Google...). Bottleship is their client. Only a two-factor admin adds
-- one. `issuer` is the service's own address, exactly as it publishes it.
-- The client secret is sealed with the key file and never shown.
-- `new_people`: whether someone with no Bottleship account yet gets one at their
-- first sign-in (off unless an admin turns it on). `email_domains`: if not
-- empty, new people must have a confirmed email at one of these domains
-- (one per line).
CREATE TABLE login_providers (
    id            INTEGER PRIMARY KEY NOT NULL,
    issuer        TEXT NOT NULL UNIQUE,
    client_id     TEXT NOT NULL,
    sealed_secret BLOB NOT NULL,
    label         TEXT NOT NULL,
    new_people    INTEGER NOT NULL DEFAULT 0 CHECK (new_people IN (0, 1)),
    email_domains TEXT NOT NULL DEFAULT '',
    last_problem  TEXT,
    added_at      INTEGER NOT NULL
) STRICT;

-- Every way into an account besides its Bottleship password: Jellyfin, Plex, and
-- each sign-in service. `service` is 'jellyfin', 'plex' or 'provider:<id>';
-- `subject` is the service's own lasting id for the person (never a name or
-- email, which change). One person at a service reaches one account.
CREATE TABLE account_logins (
    service    TEXT NOT NULL,
    subject    TEXT NOT NULL,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    added_at   INTEGER NOT NULL,
    PRIMARY KEY (service, subject)
) STRICT;
CREATE INDEX account_logins_by_account ON account_logins (account_id);

INSERT INTO account_logins (service, subject, account_id, added_at)
    SELECT 'jellyfin', jellyfin_id, id, created_at FROM accounts WHERE jellyfin_id IS NOT NULL;
INSERT INTO account_logins (service, subject, account_id, added_at)
    SELECT 'plex', plex_id, id, created_at FROM accounts WHERE plex_id IS NOT NULL;
DROP INDEX accounts_by_jellyfin_id;
DROP INDEX accounts_by_plex_id;
ALTER TABLE accounts DROP COLUMN jellyfin_id;
ALTER TABLE accounts DROP COLUMN plex_id;

-- A sign-in waiting at a service's page. Tied to the browser that started
-- it (only the fingerprint of its cookie is kept); `state`, `nonce` and the
-- PKCE `verifier` are single-use. `account_id` is set when a signed-in
-- person is adding this service to their account. Good for 10 minutes.
CREATE TABLE login_waits (
    browser_hash BLOB PRIMARY KEY NOT NULL,
    provider_id  INTEGER NOT NULL REFERENCES login_providers (id) ON DELETE CASCADE,
    state        TEXT NOT NULL,
    nonce        TEXT NOT NULL,
    verifier     TEXT NOT NULL,
    account_id   INTEGER REFERENCES accounts (id) ON DELETE CASCADE,
    made_at      INTEGER NOT NULL
) STRICT;

-- Plex PINs may now also be for adding Plex to an account. They only live
-- 15 minutes, so the table is simply made again.
DROP TABLE plex_pins;
CREATE TABLE plex_pins (
    browser_hash BLOB PRIMARY KEY NOT NULL,
    pin_id       INTEGER NOT NULL,
    code         TEXT NOT NULL,
    purpose      TEXT NOT NULL CHECK (purpose IN ('sign_in', 'connect', 'link')),
    account_id   INTEGER REFERENCES accounts (id) ON DELETE CASCADE,
    made_at      INTEGER NOT NULL
) STRICT;
