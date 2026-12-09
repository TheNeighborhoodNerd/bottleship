-- What each machine runs, in detail (step 51, the container map): its
-- containers' groups, networks and mounts, its images, networks and quadlet
-- files, as its Ghostship last answered (JSON, cleaned on arrival). Kept only
-- while the machine allows "containers"; gone with the machine.
CREATE TABLE machine_inventory (
    machine    TEXT PRIMARY KEY NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    at         INTEGER NOT NULL,
    containers TEXT NOT NULL CHECK (length(containers) <= 400000),
    images     TEXT NOT NULL CHECK (length(images) <= 400000),
    networks   TEXT NOT NULL CHECK (length(networks) <= 400000),
    quadlets   TEXT NOT NULL CHECK (length(quadlets) <= 400000),
    -- Something was left out to fit (too many pages, or an item too big).
    truncated  INTEGER NOT NULL CHECK (truncated IN (0, 1))
) STRICT;
