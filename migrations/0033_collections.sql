-- Collections (roadmap step 27b, f94): tables of named fields an admin (or an
-- editor they choose) fills in, shown on pages, hosted websites and a public
-- JSON address. All times are whole seconds since 1970 (UTC).

-- Plugins may now bring collection shapes (`collections/<key>.json`). The
-- table is rebuilt to change its CHECK (foreign keys are off meanwhile).
CREATE TABLE plugin_files_new (
    plugin       TEXT NOT NULL REFERENCES plugins (key) ON DELETE CASCADE,
    path         TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('template', 'picture', 'css', 'shape')),
    content_type TEXT NOT NULL,
    data         BLOB NOT NULL,
    PRIMARY KEY (plugin, path)
) STRICT;
INSERT INTO plugin_files_new SELECT plugin, path, kind, content_type, data FROM plugin_files;
DROP TABLE plugin_files;
ALTER TABLE plugin_files_new RENAME TO plugin_files;

-- `plugin` and `shape` name the plugin shape it was made from (NULL: a plain
-- collection). No link to `plugins`: the data is the owner's and stays when
-- the plugin goes; its blocks just aren't drawn until a plugin draws it again.
CREATE TABLE collections (
    id               INTEGER PRIMARY KEY NOT NULL,
    slug             TEXT NOT NULL UNIQUE CHECK (length(slug) BETWEEN 1 AND 60),
    name             TEXT NOT NULL,
    plugin           TEXT,
    shape            TEXT,
    currency         TEXT NOT NULL DEFAULT '$' CHECK (length(currency) BETWEEN 1 AND 4),
    -- Who may see it: the same words pages use.
    visibility       TEXT NOT NULL DEFAULT 'admins',
    min_rank         TEXT NOT NULL DEFAULT 'user',
    -- Who may change its rows besides admins: the same words again
    -- ('admins' means admins only; 'everyone' is never stored).
    editors          TEXT NOT NULL DEFAULT 'admins',
    editors_min_rank TEXT NOT NULL DEFAULT 'user',
    -- Goes up with every change, for the JSON address's cache tag.
    version          INTEGER NOT NULL DEFAULT 1,
    made_at          INTEGER NOT NULL
) STRICT;

CREATE TABLE collection_view_groups (
    collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    group_id      INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    PRIMARY KEY (collection_id, group_id)
) STRICT;

CREATE TABLE collection_edit_groups (
    collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    group_id      INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    PRIMARY KEY (collection_id, group_id)
) STRICT;

-- `key` is made from the label when the field is added and never changes,
-- so renaming a label never breaks a placeholder or a script.
CREATE TABLE collection_fields (
    collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    key           TEXT NOT NULL CHECK (length(key) BETWEEN 1 AND 32),
    label         TEXT NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('text', 'number', 'money', 'date', 'link', 'yes_no')),
    position      INTEGER NOT NULL,
    PRIMARY KEY (collection_id, key)
) STRICT;

-- `fields` is a JSON object, field key to value, checked against the fields
-- on every write (money as whole cents).
CREATE TABLE collection_rows (
    id            INTEGER PRIMARY KEY NOT NULL,
    collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    fields        TEXT NOT NULL,
    changed_at    INTEGER NOT NULL,
    changed_by    INTEGER REFERENCES accounts (id) ON DELETE SET NULL
) STRICT;
CREATE INDEX collection_rows_by_collection ON collection_rows (collection_id, position);

-- The last 20 versions of each row, for "Put this version back".
CREATE TABLE collection_row_versions (
    id         INTEGER PRIMARY KEY NOT NULL,
    row_id     INTEGER NOT NULL REFERENCES collection_rows (id) ON DELETE CASCADE,
    fields     TEXT NOT NULL,
    changed_at INTEGER NOT NULL,
    changed_by INTEGER REFERENCES accounts (id) ON DELETE SET NULL
) STRICT;
CREATE INDEX collection_row_versions_by_row ON collection_row_versions (row_id, id);
