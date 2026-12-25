-- The network map as at a past time: what each device was connected
-- through, a row whenever that changed, and moments an admin saved with a
-- name. Both follow the network history: nothing is written while it is off,
-- and both go when they are older than the days kept. A device's newest row
-- from before then stays: it still says how things were at the start.
CREATE TABLE network_uplinks (
    at     INTEGER NOT NULL,
    mac    TEXT NOT NULL CHECK (length(mac) <= 64),
    -- The hardware address of what it was connected through.
    parent TEXT NOT NULL CHECK (length(parent) <= 64),
    PRIMARY KEY (mac, at)
) STRICT, WITHOUT ROWID;

CREATE TABLE network_moments (
    id   INTEGER PRIMARY KEY NOT NULL,
    at   INTEGER NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60)
) STRICT;
