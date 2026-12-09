-- Plugins, tier 1 (roadmap step 27, `s34`): zipped data an admin installs,
-- never code. All times are whole seconds since 1970 (UTC).

-- One row per installed plugin. `manifest` is its checked plugin.json.
CREATE TABLE plugins (
    key          TEXT PRIMARY KEY NOT NULL CHECK (length(key) BETWEEN 1 AND 32),
    name         TEXT NOT NULL,
    version      TEXT NOT NULL,
    interface    INTEGER NOT NULL,
    manifest     TEXT NOT NULL,
    first_party  INTEGER NOT NULL DEFAULT 0 CHECK (first_party IN (0, 1)),
    enabled      INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    installed_at INTEGER NOT NULL
) STRICT;

-- What a plugin brings besides its themes: page templates (checked JSON),
-- the pictures they use (checked by their first bytes, never SVG) and its
-- stylesheet.
CREATE TABLE plugin_files (
    plugin       TEXT NOT NULL REFERENCES plugins (key) ON DELETE CASCADE,
    path         TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('template', 'picture', 'css')),
    content_type TEXT NOT NULL,
    data         BLOB NOT NULL,
    PRIMARY KEY (plugin, path)
) STRICT;

-- A plugin file uploaded and checked, waiting on the "This plugin wants
-- to…" page for Install or Cancel. `id` is the fingerprint of the code in
-- the page's form; rows older than an hour are deleted.
CREATE TABLE plugin_uploads (
    id         BLOB PRIMARY KEY NOT NULL,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    data       BLOB NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

-- Themes keep their table; each now belongs to the plugin that brought it.
ALTER TABLE theme_packages ADD COLUMN plugin TEXT REFERENCES plugins (key) ON DELETE CASCADE;

-- Theme packages installed before plugins become plugins with one theme
-- each, under the theme's own key.
INSERT INTO plugins (key, name, version, interface, manifest, installed_at)
    SELECT key,
           COALESCE(json_extract(manifest, '$.name'), key),
           '1.0.0',
           1,
           json_object('format', 1, 'interface', 1, 'key', key,
                       'name', COALESCE(json_extract(manifest, '$.name'), key),
                       'version', '1.0.0', 'author', '',
                       'description', COALESCE(json_extract(manifest, '$.description'), '')),
           installed_at
    FROM theme_packages;
UPDATE theme_packages SET plugin = key;
