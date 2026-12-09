-- The login gate for apps (roadmap step 12: f50, f51, f71).
--
-- All times are whole seconds since 1970 (UTC).

-- An app behind Bottleship's sign-in, at its own address. Caddy asks Bottleship about
-- every visit before passing it to the app (forward auth).
CREATE TABLE apps (
    id         INTEGER PRIMARY KEY NOT NULL,
    -- What people call it: "Jellyfin".
    name       TEXT NOT NULL,
    -- Lower case, no port, no trailing dot: jellyfin.example.com
    address    TEXT NOT NULL UNIQUE,
    -- Where Caddy sends visitors once Bottleship says yes: localhost:8096. Empty
    -- when the owner's own Caddyfile has the app's block, and Bottleship only
    -- supplies the `import bottleship_gate` line for it.
    upstream   TEXT NOT NULL DEFAULT '',
    -- Who may open it; the same words and meaning as for websites.
    visibility TEXT NOT NULL DEFAULT 'admins'
        CHECK (visibility IN ('everyone', 'signed_in', 'groups', 'admins')),
    min_rank   TEXT NOT NULL DEFAULT 'user',
    -- Only from the home network or VPN, whoever is asking (f71).
    home_only  INTEGER NOT NULL DEFAULT 0 CHECK (home_only IN (0, 1)),
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE app_groups (
    app_id   INTEGER NOT NULL REFERENCES apps (id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    PRIMARY KEY (app_id, group_id)
) STRICT;

-- The gate cookie (plan corrections, 2026-11-05: "two cookies with
-- different powers"). Shared by every subdomain, it can only answer "may
-- this person open app X?". Stored as a fingerprint, and tied to the Bottleship
-- login it came with, so it ends when that login ends.
ALTER TABLE sessions ADD COLUMN gate_hash BLOB;
CREATE UNIQUE INDEX sessions_by_gate ON sessions (gate_hash);
