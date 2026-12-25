-- Signing in with Jellyfin, and importing its users (roadmap step 17,
-- f53 and f54). Jellyfin checks the password; Bottleship trusts its answer and
-- never copies a password.

-- Where Jellyfin is (plain http on the home network, as for widgets), and
-- an API key for importing, sealed with the key file. One row, or none
-- until an admin connects it.
CREATE TABLE jellyfin_settings (
    id             INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    address        TEXT NOT NULL,
    sealed_api_key BLOB,
    last_problem   TEXT
) STRICT;

-- The Jellyfin user an account belongs to: their Id, never their name
-- (names change). An account with one has no usable Bottleship password.
ALTER TABLE accounts ADD COLUMN jellyfin_id TEXT;
CREATE UNIQUE INDEX accounts_by_jellyfin_id ON accounts (jellyfin_id)
    WHERE jellyfin_id IS NOT NULL;
