-- Capabilities and app connections (step 29, s50, f107 and f108).

-- What each holder may do. A holder is a plugin today ('plugin', its key);
-- code plugins and API tokens later. `target` says on what: a connection's
-- number, a collection's slug, an event kind, or '' when the capability
-- needs none. Bottleship's one check (src/capabilities) reads only this.
-- There is no capability for the agent, and none can be stored.
CREATE TABLE capability_grants (
    holder_kind TEXT NOT NULL CHECK (holder_kind IN ('plugin')),
    holder      TEXT NOT NULL CHECK (length(holder) BETWEEN 1 AND 64),
    capability  TEXT NOT NULL CHECK (capability IN (
                    'ask_app', 'act_on_app', 'read_collection', 'write_collection',
                    'draw_blocks', 'hear_events', 'manage_app_accounts')),
    target      TEXT NOT NULL DEFAULT '' CHECK (length(target) <= 64),
    granted_at  INTEGER NOT NULL,
    PRIMARY KEY (holder_kind, holder, capability, target)
) STRICT;

-- A plugin's grants go with it.
CREATE TRIGGER plugin_grants_go_with_it AFTER DELETE ON plugins
BEGIN
    DELETE FROM capability_grants WHERE holder_kind = 'plugin' AND holder = OLD.key;
END;

-- Plugins installed before this step keep doing what they did: one with
-- collection shapes draws its blocks and reads the collections made from
-- its own shapes ('own').
INSERT INTO capability_grants (holder_kind, holder, capability, target, granted_at)
    SELECT DISTINCT 'plugin', plugin, 'draw_blocks', '', CAST(strftime('%s', 'now') AS INTEGER)
    FROM plugin_files WHERE kind = 'shape';
INSERT INTO capability_grants (holder_kind, holder, capability, target, granted_at)
    SELECT DISTINCT 'plugin', plugin, 'read_collection', 'own', CAST(strftime('%s', 'now') AS INTEGER)
    FROM plugin_files WHERE kind = 'shape';

-- An app, set up once: where it is, its key, and (https with its own
-- certificate) the one certificate the admin confirmed.
CREATE TABLE app_connections (
    -- AUTOINCREMENT: a removed connection's number is never given to a new
    -- one, so a grant naming it can't pass to another app.
    id          INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
    name        TEXT NOT NULL UNIQUE CHECK (length(name) BETWEEN 1 AND 60),
    -- Which app it is ('sonarr', 'pihole'...) or 'other'.
    kind        TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 32),
    -- http:// or https://, maybe with a path.
    address     TEXT NOT NULL CHECK (length(address) BETWEEN 8 AND 300),
    -- The key or password, sealed with the key file and tied to this
    -- connection. NULL: none.
    secret      BLOB,
    -- The address the key was saved for: a key is only ever sent there.
    secret_for  TEXT,
    -- SHA-256 of the certificate the admin confirmed (https only). NULL: the
    -- system's trusted certificates.
    certificate BLOB CHECK (certificate IS NULL OR length(certificate) = 32),
    -- The app behind the gate it belongs to, if any.
    app_id      INTEGER REFERENCES apps (id) ON DELETE SET NULL,
    created_at  INTEGER NOT NULL
) STRICT;

-- A removed connection takes the grants that name it with it.
CREATE TRIGGER connection_grants_go_with_it AFTER DELETE ON app_connections
BEGIN
    DELETE FROM capability_grants
    WHERE capability IN ('ask_app', 'act_on_app', 'manage_app_accounts')
      AND target = CAST(OLD.id AS TEXT);
END;

-- Widget tiles read through a connection. NULL until Bottleship moves an
-- older tile's own address and key across (at start, in Rust: SQL can't
-- seal again).
ALTER TABLE widgets ADD COLUMN connection_id INTEGER
    REFERENCES app_connections (id) ON DELETE SET NULL;
-- Tiles from before this step, to move at the next start. A tile whose
-- connection is later removed is not moved again.
ALTER TABLE widgets ADD COLUMN needs_move INTEGER NOT NULL DEFAULT 0
    CHECK (needs_move IN (0, 1));
UPDATE widgets SET needs_move = 1;

-- Events waiting to be delivered (step 29). Written in the same transaction
-- as what happened, so an event is never sent for something that was
-- undone; delivered to listeners within a second and then deleted. Nothing
-- is kept once delivered.
CREATE TABLE event_outbox (
    id      INTEGER PRIMARY KEY NOT NULL,
    kind    TEXT NOT NULL CHECK (kind IN (
                'member_joined', 'member_left', 'app_down', 'app_up',
                'backup_finished', 'backup_failed', 'edge_warning')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
