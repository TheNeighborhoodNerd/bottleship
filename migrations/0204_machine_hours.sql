-- A host's figures by the hour, kept 30 days: the average over the hour and
-- the highest. Full readings are only kept 7, so the month's charts are
-- drawn from these.
CREATE TABLE machine_stats_hours (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    hour       INTEGER NOT NULL,
    highest    INTEGER NOT NULL CHECK (highest IN (0, 1)),
    reading    TEXT NOT NULL CHECK (length(reading) <= 200000),
    PRIMARY KEY (machine_id, hour, highest)
) STRICT;
