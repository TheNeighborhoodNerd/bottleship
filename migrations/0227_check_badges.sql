-- A check's badge (2026-12-21): a small picture anyone with its address can
-- see. `code` is the random part of that address, kept as it is because the
-- check's page shows the address again. It says only what is chosen here.
CREATE TABLE check_badges (
    address TEXT PRIMARY KEY NOT NULL REFERENCES monitors (address) ON DELETE CASCADE,
    code    TEXT NOT NULL UNIQUE,
    shows   TEXT NOT NULL CHECK (shows IN ('status', 'uptime', 'response', 'certificate')),
    days    INTEGER NOT NULL CHECK (days IN (1, 7, 30, 90)),
    label   TEXT NOT NULL,
    shape   TEXT NOT NULL CHECK (shape IN ('round', 'square', 'large'))
) STRICT, WITHOUT ROWID;
