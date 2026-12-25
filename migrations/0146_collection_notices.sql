-- A table may accept incoming notices from a donation site (job 7, part B).
-- The secret address and the site's verification token are kept only as
-- fingerprints, so a copy of the database can't be used to send notices.
CREATE TABLE collection_notices (
    collection_id INTEGER PRIMARY KEY NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    secret_hash   BLOB NOT NULL UNIQUE CHECK (length(secret_hash) = 32),
    token_hash    BLOB NOT NULL CHECK (length(token_hash) = 32),
    -- One line for each field to keep: `field=name in the notice`.
    mapping       TEXT NOT NULL CHECK (length(mapping) <= 1000),
    made_by       INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    made_at       INTEGER NOT NULL
) STRICT;
