-- Integrations an admin made on the "Make your own" form (the custom API).
-- Each is an ordinary integration file (docs/INTEGRATIONS.md), written by
-- Bottleship from the form and read back through the same review a plugin's
-- file gets, so it can only do what any uploaded file can do.
CREATE TABLE custom_integrations (
    key        TEXT PRIMARY KEY NOT NULL CHECK (key GLOB 'custom-*' AND length(key) <= 32),
    name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    data       BLOB NOT NULL CHECK (length(data) <= 65536),
    created_at INTEGER NOT NULL
) STRICT;
