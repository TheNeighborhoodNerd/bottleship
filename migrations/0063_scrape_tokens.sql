-- Bottleship's own /metrics (step 49f, f139): Prometheus asks with a scrape
-- token an admin made. Only a hash of its secret is kept; it reads the
-- numbers on /metrics and nothing else.
CREATE TABLE scrape_tokens (
    id           INTEGER PRIMARY KEY NOT NULL,
    name         TEXT NOT NULL UNIQUE CHECK (length(name) BETWEEN 1 AND 100),
    secret_hash  BLOB NOT NULL UNIQUE CHECK (length(secret_hash) = 32),
    made_at      INTEGER NOT NULL,
    last_used_at INTEGER
) STRICT;
