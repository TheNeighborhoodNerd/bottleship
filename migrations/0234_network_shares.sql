-- Links that show the network map to someone without an account (0.0.6,
-- 2026-12-22). Each ends by itself. The link's secret is looked up by its
-- fingerprint; the sealed copy (with the key file, never in here) is only
-- for the admin's Copy button.
CREATE TABLE network_shares (
    id          INTEGER PRIMARY KEY NOT NULL,
    -- Only admins see it.
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    code_hash   BLOB NOT NULL UNIQUE,
    code_sealed BLOB NOT NULL,
    -- An Argon2id hash. NULL: no password.
    password    TEXT CHECK (password IS NULL OR length(password) <= 200),
    show_names  INTEGER NOT NULL CHECK (show_names IN (0, 1)),
    show_online INTEGER NOT NULL CHECK (show_online IN (0, 1)),
    made_at     INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL,
    opened      INTEGER NOT NULL DEFAULT 0
) STRICT;
