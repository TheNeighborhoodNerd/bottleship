-- Counted links and step funnels on the Visits page (job 7, part A). Only
-- counts by day are kept: no visitor, address, browser or time of day. Off
-- until an admin makes a link or a funnel.
CREATE TABLE visit_links (
    name    TEXT PRIMARY KEY NOT NULL CHECK (length(name) BETWEEN 1 AND 40),
    target  TEXT NOT NULL CHECK (length(target) BETWEEN 1 AND 500),
    made_at INTEGER NOT NULL
) STRICT;

CREATE TABLE visit_link_days (
    day  TEXT NOT NULL,
    name TEXT NOT NULL REFERENCES visit_links (name) ON DELETE CASCADE,
    hits INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, name)
) STRICT, WITHOUT ROWID;

CREATE TABLE visit_funnels (
    id      INTEGER PRIMARY KEY,
    name    TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    -- One step on each line: a page address (starts with a slash) or the
    -- name of a counted link.
    steps   TEXT NOT NULL CHECK (length(steps) <= 1000),
    made_at INTEGER NOT NULL
) STRICT;
