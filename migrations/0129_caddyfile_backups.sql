-- The owner's Caddyfile as it was before each change Bottleship made (#515).
CREATE TABLE caddyfile_backups (
    id         INTEGER PRIMARY KEY,
    saved_at   INTEGER NOT NULL,
    text       TEXT NOT NULL
) STRICT;
