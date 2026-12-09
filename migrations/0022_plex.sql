-- Signing in with Plex, and importing the people a Plex server is shared
-- with (roadmap step 18, f52 and f55). Plex checks the password on its own
-- page; Bottleship never sees it.

-- Bottleship's side of the Plex connection. One row, made the first time it is
-- needed. `client_id` is a random name for this Bottleship that plex.tv sees on
-- every call. The owner's Plex token (for listing who the server is shared
-- with) is sealed with the key file and never shown. `server_id` is the
-- one Plex server people must be shared with to sign in.
CREATE TABLE plex_settings (
    id                 INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    client_id          TEXT NOT NULL,
    sealed_owner_token BLOB,
    server_id          TEXT,
    server_name        TEXT,
    last_problem       TEXT
) STRICT;

-- The Plex user an account belongs to: their numeric Plex id (kept as
-- text, as Jellyfin's is), never their name (names change). An account
-- with one has no usable Bottleship password.
ALTER TABLE accounts ADD COLUMN plex_id TEXT;
CREATE UNIQUE INDEX accounts_by_plex_id ON accounts (plex_id)
    WHERE plex_id IS NOT NULL;

-- A Plex sign-in (or "connect") waiting for the person to approve it on
-- Plex's page. The PIN's number stays here, on the server. The browser
-- holds a random cookie; only its fingerprint is kept, so another browser
-- can't finish this one's PIN. One per browser; good for 15 minutes.
CREATE TABLE plex_pins (
    browser_hash BLOB PRIMARY KEY NOT NULL,
    pin_id       INTEGER NOT NULL,
    code         TEXT NOT NULL,
    purpose      TEXT NOT NULL CHECK (purpose IN ('sign_in', 'connect')),
    account_id   INTEGER REFERENCES accounts (id) ON DELETE CASCADE,
    made_at      INTEGER NOT NULL
) STRICT;
