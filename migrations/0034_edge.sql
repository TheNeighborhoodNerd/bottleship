-- Edge security (step 28, s49): requests that showed signs of a way around
-- the owner's Caddy, counted in memory and written at most once a minute.
-- One row per kind and address; Bottleship keeps the 50 most recent.
CREATE TABLE edge_events (
    kind     TEXT NOT NULL CHECK (kind IN (
                 'not_through_caddy', 'key_from_outside', 'broken_headers',
                 'proxy_before_caddy', 'proxy_at_home', 'outside_at_home',
                 'public_name_at_home')),
    address  TEXT NOT NULL CHECK (length(address) BETWEEN 1 AND 64),
    first_at INTEGER NOT NULL,
    last_at  INTEGER NOT NULL,
    count    INTEGER NOT NULL CHECK (count >= 1),
    -- When an admin marked it seen; new activity clears it again.
    seen_at  INTEGER,
    PRIMARY KEY (kind, address)
) STRICT;
