-- Starter integrations (step 31, s52): widgets and connections name any
-- integration, plugins may bring integrations, and built-in ones can be
-- switched off. Tables are rebuilt to change their CHECKs (foreign keys are
-- off meanwhile, see db.rs).

-- Widgets: any integration key (checked by Bottleship against those
-- available), not a fixed list of four.
CREATE TABLE widgets_new (
    tile_id INTEGER PRIMARY KEY NOT NULL REFERENCES tiles (id) ON DELETE CASCADE,
    service TEXT NOT NULL CHECK (length(service) BETWEEN 1 AND 32),
    fetch_from TEXT NOT NULL,
    secret BLOB,
    result TEXT,
    fetched_at INTEGER,
    problem TEXT,
    connection_id INTEGER REFERENCES app_connections (id) ON DELETE SET NULL,
    needs_move INTEGER NOT NULL DEFAULT 0 CHECK (needs_move IN (0, 1))
) STRICT;
INSERT INTO widgets_new (tile_id, service, fetch_from, secret, result, fetched_at, problem,
                         connection_id, needs_move)
    SELECT tile_id, service, fetch_from, secret, result, fetched_at, problem, connection_id,
           needs_move
    FROM widgets;
DROP TABLE widgets;
ALTER TABLE widgets_new RENAME TO widgets;

-- Plugins may bring integrations (`integrations/<key>.json`).
CREATE TABLE plugin_files_new (
    plugin       TEXT NOT NULL REFERENCES plugins (key) ON DELETE CASCADE,
    path         TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('template', 'picture', 'css', 'shape', 'integration')),
    content_type TEXT NOT NULL,
    data         BLOB NOT NULL,
    PRIMARY KEY (plugin, path)
) STRICT;
INSERT INTO plugin_files_new SELECT plugin, path, kind, content_type, data FROM plugin_files;
DROP TABLE plugin_files;
ALTER TABLE plugin_files_new RENAME TO plugin_files;

-- Built-in integrations an admin switched off (all are on until then).
CREATE TABLE integration_switches (
    key        TEXT PRIMARY KEY NOT NULL CHECK (length(key) BETWEEN 1 AND 32),
    on_        INTEGER NOT NULL CHECK (on_ IN (0, 1)),
    changed_at INTEGER NOT NULL
) STRICT;
