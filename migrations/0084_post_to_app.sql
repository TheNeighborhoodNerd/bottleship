-- #59: a plugin's integration may send an app the fixed requests its file
-- lists, to read it, with a capability of its own ('post_to_app'), shown at
-- install. The CHECK lists every capability, so the table is made again;
-- the triggers that name it go first and come back below.
DROP TRIGGER plugin_grants_go_with_it;
DROP TRIGGER connection_grants_go_with_it;
DROP TRIGGER collection_grants_go_with_it;
DROP TRIGGER token_grants_go_with_it;
CREATE TABLE capability_grants_new (
    holder_kind TEXT NOT NULL CHECK (holder_kind IN ('plugin', 'token')),
    holder      TEXT NOT NULL CHECK (length(holder) BETWEEN 1 AND 64),
    capability  TEXT NOT NULL CHECK (capability IN (
                    'ask_app', 'act_on_app', 'read_collection', 'write_collection',
                    'draw_blocks', 'hear_events', 'manage_app_accounts', 'post_to_app')),
    target      TEXT NOT NULL DEFAULT '' CHECK (length(target) <= 64),
    granted_at  INTEGER NOT NULL,
    PRIMARY KEY (holder_kind, holder, capability, target)
) STRICT;
INSERT INTO capability_grants_new SELECT * FROM capability_grants;
DROP TABLE capability_grants;
ALTER TABLE capability_grants_new RENAME TO capability_grants;

CREATE TRIGGER plugin_grants_go_with_it AFTER DELETE ON plugins
BEGIN
    DELETE FROM capability_grants WHERE holder_kind = 'plugin' AND holder = OLD.key;
END;

CREATE TRIGGER connection_grants_go_with_it AFTER DELETE ON app_connections
BEGIN
    DELETE FROM capability_grants
    WHERE capability IN ('ask_app', 'act_on_app', 'manage_app_accounts', 'post_to_app')
      AND target = CAST(OLD.id AS TEXT);
END;

CREATE TRIGGER collection_grants_go_with_it AFTER DELETE ON collections
BEGIN
    DELETE FROM capability_grants
    WHERE holder_kind IN ('token', 'plugin')
      AND capability IN ('read_collection', 'write_collection')
      AND target = OLD.slug AND target != 'own';
END;

CREATE TRIGGER token_grants_go_with_it AFTER DELETE ON admin_tokens
BEGIN
    DELETE FROM capability_grants WHERE holder_kind = 'token' AND holder = CAST(OLD.id AS TEXT);
END;
