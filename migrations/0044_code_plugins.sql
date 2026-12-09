-- Code plugins (step 36, s37, f32): a plugin may bring `plugin.wasm`, run in
-- Wasmtime's sandbox through Extism.

-- The code is kept with the plugin's other files.
CREATE TABLE plugin_files_new (
    plugin       TEXT NOT NULL REFERENCES plugins (key) ON DELETE CASCADE,
    path         TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('template', 'picture', 'css', 'shape', 'integration', 'code')),
    content_type TEXT NOT NULL,
    data         BLOB NOT NULL,
    PRIMARY KEY (plugin, path)
) STRICT;
INSERT INTO plugin_files_new SELECT plugin, path, kind, content_type, data FROM plugin_files;
DROP TABLE plugin_files;
ALTER TABLE plugin_files_new RENAME TO plugin_files;

-- Whether it came from the signed official library (1) or an upload (0).
-- Unsigned code only runs while "Allow unsigned code plugins" is on.
ALTER TABLE plugins ADD COLUMN signed INTEGER NOT NULL DEFAULT 0 CHECK (signed IN (0, 1));
ALTER TABLE plugin_uploads ADD COLUMN signed INTEGER NOT NULL DEFAULT 0 CHECK (signed IN (0, 1));

-- What a code plugin wrote to its log, and calls Bottleship refused it; the
-- newest 50 per plugin are kept.
CREATE TABLE plugin_log (
    id     INTEGER PRIMARY KEY,
    plugin TEXT NOT NULL REFERENCES plugins (key) ON DELETE CASCADE,
    at     INTEGER NOT NULL,
    line   TEXT NOT NULL CHECK (length(line) <= 500)
) STRICT;
CREATE INDEX plugin_log_by_plugin ON plugin_log (plugin, id);
