-- Accounts, logins and sessions (f40, f43, f44, f46).
-- All times are whole seconds since 1970 (UTC).

CREATE TABLE accounts (
    id            INTEGER PRIMARY KEY NOT NULL,
    -- The name as the person typed it, for display.
    username      TEXT NOT NULL,
    -- The same name in lower case. Logins look accounts up by this alone, so
    -- "Sam" and "sam" can never be two different people.
    username_key  TEXT NOT NULL UNIQUE,
    -- An Argon2id hash. The password itself is never stored.
    password_hash TEXT NOT NULL,
    role          TEXT NOT NULL CHECK (role IN ('admin', 'member')),
    created_at    INTEGER NOT NULL
) STRICT;

-- An account's two-factor set-up. No row means "not set up".
CREATE TABLE second_steps (
    account_id     INTEGER PRIMARY KEY NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- The authenticator secret, sealed with the key file (never in the clear).
    secret_sealed  BLOB NOT NULL,
    -- Empty until the person proves their app works by typing a first code.
    confirmed_at   INTEGER,
    -- The newest 30-second step a code was accepted for, so no code works twice.
    last_used_step INTEGER NOT NULL DEFAULT 0,
    created_at     INTEGER NOT NULL
) STRICT;

-- One-use codes for when the phone is lost. Only fingerprints are stored.
CREATE TABLE recovery_codes (
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    code_hash  BLOB NOT NULL,
    used_at    INTEGER,
    PRIMARY KEY (account_id, code_hash)
) STRICT, WITHOUT ROWID;

-- One row per logged-in browser. Deleting a row logs that browser out.
CREATE TABLE sessions (
    id                 INTEGER PRIMARY KEY NOT NULL,
    -- Fingerprint of the token in the browser's cookie.
    token_hash         BLOB NOT NULL UNIQUE,
    account_id         INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    passed_second_step INTEGER NOT NULL CHECK (passed_second_step IN (0, 1)),
    created_at         INTEGER NOT NULL,
    last_seen_at       INTEGER NOT NULL,
    -- The latest this session may live, however much it is used.
    expires_at         INTEGER NOT NULL
) STRICT;

CREATE INDEX sessions_by_account ON sessions (account_id);

-- A login where the password was right and the second step is still owed.
-- Short-lived, and good for nothing except finishing that login.
CREATE TABLE pending_logins (
    token_hash BLOB PRIMARY KEY NOT NULL,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    needs      TEXT NOT NULL CHECK (needs IN ('code', 'set_up')),
    expires_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- Wrong passwords and wrong codes, counted here on the server (never in the
-- browser). `subject` is who or where the guess was aimed or came from, such
-- as "account:7" or "address:192.168.1.20".
CREATE TABLE login_failures (
    subject TEXT NOT NULL,
    at      INTEGER NOT NULL
) STRICT;

CREATE INDEX login_failures_by_subject ON login_failures (subject, at);
