-- Sites already in the owner's Caddy, added to Bottleship by itself (#515).
-- 1: added that way, and no admin has saved it since. Bottleship isn't
-- guarding it, so the self-tests don't expect it to be shut.
ALTER TABLE apps ADD COLUMN found_in_caddy INTEGER NOT NULL DEFAULT 0
    CHECK (found_in_caddy IN (0, 1));
-- Every address ever found, so one an admin removed isn't added again.
CREATE TABLE caddy_found (
    address  TEXT PRIMARY KEY NOT NULL,
    found_at INTEGER NOT NULL
) STRICT;
