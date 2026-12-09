-- Settings changed in the browser (f10) live here as simple name/value rows.
-- STRICT makes SQLite reject values of the wrong type instead of storing them.
CREATE TABLE settings (
    key        TEXT PRIMARY KEY NOT NULL,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;
