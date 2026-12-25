-- Step 39: passkeys. Each is kept with the domain it was made for (a
-- passkey only works on that name), and the challenges of a ceremony (add,
-- sign in, confirm) wait here between its two requests: five minutes, used
-- once.
CREATE TABLE passkeys (
    id            INTEGER PRIMARY KEY NOT NULL,
    account_id    INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    credential_id TEXT NOT NULL UNIQUE CHECK (length(credential_id) BETWEEN 1 AND 1400),
    -- webauthn-rs's Passkey (public key, counter, flags), as JSON.
    credential    TEXT NOT NULL CHECK (length(credential) <= 20000),
    domain        TEXT NOT NULL CHECK (length(domain) BETWEEN 1 AND 253),
    -- The account's WebAuthn user handle (the same for all its passkeys).
    user_handle   TEXT NOT NULL CHECK (length(user_handle) = 36),
    added_at      INTEGER NOT NULL,
    last_used_at  INTEGER
) STRICT;
CREATE INDEX passkeys_by_account ON passkeys (account_id);

CREATE TABLE passkey_ceremonies (
    token_hash BLOB PRIMARY KEY NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('add', 'sign_in', 'confirm')),
    -- None for a sign-in whose name matched no account (it can only fail).
    account_id INTEGER REFERENCES accounts (id) ON DELETE CASCADE,
    -- The new passkey's name (adding only).
    name       TEXT CHECK (name IS NULL OR length(name) BETWEEN 1 AND 60),
    state      TEXT NOT NULL CHECK (length(state) <= 100000),
    domain     TEXT NOT NULL CHECK (length(domain) BETWEEN 1 AND 253),
    -- Signing in: what a wrong answer counts against (as a wrong password
    -- for that name would), and the address that started it.
    limit_subject TEXT CHECK (limit_subject IS NULL OR length(limit_subject) <= 200),
    from_address  TEXT NOT NULL DEFAULT '' CHECK (length(from_address) <= 64),
    expires_at INTEGER NOT NULL
) STRICT;
CREATE INDEX passkey_ceremonies_by_expiry ON passkey_ceremonies (expires_at);
CREATE INDEX passkey_ceremonies_by_address ON passkey_ceremonies (from_address);
