-- Plugins may bring explanations for log lines (#31, step B): a
-- `log-help/<key>.json` pack is kept with the plugin's other files.
CREATE TABLE plugin_files_new (
    plugin       TEXT NOT NULL REFERENCES plugins (key) ON DELETE CASCADE,
    path         TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('template', 'picture', 'css', 'shape', 'integration', 'code', 'log_help')),
    content_type TEXT NOT NULL,
    data         BLOB NOT NULL,
    PRIMARY KEY (plugin, path)
) STRICT;
INSERT INTO plugin_files_new SELECT plugin, path, kind, content_type, data FROM plugin_files;
DROP TABLE plugin_files;
ALTER TABLE plugin_files_new RENAME TO plugin_files;
