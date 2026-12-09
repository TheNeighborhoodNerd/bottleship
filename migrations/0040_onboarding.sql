-- Onboarding and app access (step 37, s55, f113 and f114).

-- The app connections an invite also makes accounts in.
CREATE TABLE invite_apps (
    invite_id     INTEGER NOT NULL REFERENCES invites (id) ON DELETE CASCADE,
    connection_id INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    PRIMARY KEY (invite_id, connection_id)
) STRICT, WITHOUT ROWID;

-- Accounts Bottleship made in apps, so they can be removed with the member.
-- `account_id` empties when the member is deleted; a row left then is one
-- that couldn't be removed ('remove_failed'), kept for the admin to retry.
CREATE TABLE app_accounts (
    id            INTEGER PRIMARY KEY,
    account_id    INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    username      TEXT NOT NULL,
    connection_id INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    app_id        TEXT NOT NULL,
    made_at       INTEGER NOT NULL,
    state         TEXT NOT NULL DEFAULT 'made' CHECK (state IN ('made', 'remove_failed')),
    problem       TEXT
) STRICT;

-- A member asking for an account in an app, and how it ended. A made
-- account's password is sealed here until the member has seen it once.
CREATE TABLE app_requests (
    id              INTEGER PRIMARY KEY,
    account_id      INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    connection_id   INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    asked_at        INTEGER NOT NULL,
    state           TEXT NOT NULL DEFAULT 'open'
                        CHECK (state IN ('open', 'working', 'made', 'turned_down', 'failed')),
    decided_at      INTEGER,
    password_sealed BLOB,
    problem         TEXT
) STRICT;

CREATE UNIQUE INDEX app_requests_one_open ON app_requests (account_id, connection_id)
    WHERE state = 'open';
