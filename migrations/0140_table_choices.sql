-- Tables: a choice from a list, long text, and fields that must be filled in
-- (#523 task 1). SQLite can't change a CHECK, so the table is made again.
CREATE TABLE collection_fields_new (
    collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    key           TEXT NOT NULL CHECK (length(key) BETWEEN 1 AND 32),
    label         TEXT NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN
                    ('text', 'number', 'money', 'date', 'link', 'yes_no', 'choice', 'long_text')),
    position      INTEGER NOT NULL,
    -- For a choice: the choices, one to a line.
    options       TEXT NOT NULL DEFAULT '' CHECK (length(options) <= 2500),
    required      INTEGER NOT NULL DEFAULT 0 CHECK (required IN (0, 1)),
    PRIMARY KEY (collection_id, key)
) STRICT;
INSERT INTO collection_fields_new (collection_id, key, label, kind, position)
    SELECT collection_id, key, label, kind, position FROM collection_fields;
DROP TABLE collection_fields;
ALTER TABLE collection_fields_new RENAME TO collection_fields;
