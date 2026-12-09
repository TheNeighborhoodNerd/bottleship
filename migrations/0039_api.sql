-- Bottleship's API (step 35, s54, f112): tokens for programs, holding
-- capabilities like plugins, and events sent out to them.

-- Tokens: a second power, 'program', with no site (its powers are its
-- capability grants), and where its events go.
CREATE TABLE admin_tokens_new (
    id                INTEGER PRIMARY KEY,
    name              TEXT NOT NULL,
    hash              BLOB NOT NULL UNIQUE,
    power             TEXT NOT NULL CHECK (power IN ('site_upload', 'program')),
    site_id           INTEGER REFERENCES sites (id) ON DELETE CASCADE,
    made_by           INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    made_at           INTEGER NOT NULL,
    expires_at        INTEGER,
    revoked_at        INTEGER,
    last_used_at      INTEGER,
    last_used_from    TEXT,
    -- Where events are sent (a program token with 'hear_events'), and the
    -- secret their signature uses, sealed with Bottleship's key.
    events_url        TEXT,
    events_secret     BLOB,
    last_event_at     INTEGER,
    last_event_result TEXT,
    CHECK ((power = 'site_upload') = (site_id IS NOT NULL))
) STRICT;
INSERT INTO admin_tokens_new (id, name, hash, power, site_id, made_by, made_at, expires_at,
                              revoked_at, last_used_at, last_used_from)
    SELECT id, name, hash, power, site_id, made_by, made_at, expires_at, revoked_at,
           last_used_at, last_used_from
    FROM admin_tokens;
DROP TABLE admin_tokens;
ALTER TABLE admin_tokens_new RENAME TO admin_tokens;

-- Grants: tokens may hold them too ('token', its number). The triggers on
-- plugins and app connections name the old table, so they go first and come
-- back below.
DROP TRIGGER plugin_grants_go_with_it;
DROP TRIGGER connection_grants_go_with_it;
CREATE TABLE capability_grants_new (
    holder_kind TEXT NOT NULL CHECK (holder_kind IN ('plugin', 'token')),
    holder      TEXT NOT NULL CHECK (length(holder) BETWEEN 1 AND 64),
    capability  TEXT NOT NULL CHECK (capability IN (
                    'ask_app', 'act_on_app', 'read_collection', 'write_collection',
                    'draw_blocks', 'hear_events', 'manage_app_accounts')),
    target      TEXT NOT NULL DEFAULT '' CHECK (length(target) <= 64),
    granted_at  INTEGER NOT NULL,
    PRIMARY KEY (holder_kind, holder, capability, target)
) STRICT;
INSERT INTO capability_grants_new SELECT * FROM capability_grants;
DROP TABLE capability_grants;
ALTER TABLE capability_grants_new RENAME TO capability_grants;

-- A plugin's grants go with it, as before.
CREATE TRIGGER plugin_grants_go_with_it AFTER DELETE ON plugins
BEGIN
    DELETE FROM capability_grants WHERE holder_kind = 'plugin' AND holder = OLD.key;
END;

-- A connection's grants go with it, as before.
CREATE TRIGGER connection_grants_go_with_it AFTER DELETE ON app_connections
BEGIN
    DELETE FROM capability_grants
    WHERE capability IN ('ask_app', 'act_on_app', 'manage_app_accounts')
      AND target = CAST(OLD.id AS TEXT);
END;

-- A collection's grants to tokens go with it, so a new collection that
-- reuses its name (and so its address) never inherits them (review,
-- 2026-11-18). Only tokens': a plugin's 'own' target isn't a slug.
CREATE TRIGGER collection_grants_go_with_it AFTER DELETE ON collections
BEGIN
    DELETE FROM capability_grants
    WHERE holder_kind = 'token' AND capability IN ('read_collection', 'write_collection')
      AND target = OLD.slug;
END;

-- A token's grants go with it.
CREATE TRIGGER token_grants_go_with_it AFTER DELETE ON admin_tokens
BEGIN
    DELETE FROM capability_grants WHERE holder_kind = 'token' AND holder = CAST(OLD.id AS TEXT);
END;
