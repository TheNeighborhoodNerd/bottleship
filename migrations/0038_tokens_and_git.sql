-- Admin tokens for scripts (step 34, f18) and publishing sites from Git
-- (f28).

-- A token is shown once and stored only as its SHA-256. Each has one power
-- and one target: for now, uploading new versions of one site.
CREATE TABLE admin_tokens (
    id             INTEGER PRIMARY KEY,
    name           TEXT NOT NULL,
    hash           BLOB NOT NULL UNIQUE,
    power          TEXT NOT NULL CHECK (power IN ('site_upload')),
    site_id        INTEGER NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    -- The admin who made it; its uses are logged under them.
    made_by        INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    made_at        INTEGER NOT NULL,
    expires_at     INTEGER,
    revoked_at     INTEGER,
    last_used_at   INTEGER,
    last_used_from TEXT
) STRICT;

-- Where a site is published from (one per site). The webhook secret and
-- the Git host's read token are sealed with Bottleship's key.
CREATE TABLE git_sources (
    site_id      INTEGER PRIMARY KEY REFERENCES sites (id) ON DELETE CASCADE,
    host_kind    TEXT NOT NULL CHECK (host_kind IN ('forgejo', 'github')),
    repository   TEXT NOT NULL,
    branch       TEXT NOT NULL,
    folder       TEXT NOT NULL DEFAULT '',
    hook_secret  BLOB NOT NULL,
    read_token   BLOB,
    -- The admin who set it up; publishes are logged under them.
    set_by       INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    -- The SHA-256 of the last archive published: an unchanged branch (a
    -- replayed webhook, a second press) isn't published again.
    last_hash    BLOB,
    last_at      INTEGER,
    last_result  TEXT
) STRICT;
