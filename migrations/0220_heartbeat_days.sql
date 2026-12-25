-- A heartbeat's history, a row for each day (in the site's time zone) that
-- anything happened: how many runs finished, failed, started, were late or
-- stuck, and how long the timed ones took. Kept 400 days; the 100 newest pings
-- are kept apart, with their details. Gone with the heartbeat.
CREATE TABLE heartbeat_days (
    heartbeat INTEGER NOT NULL REFERENCES heartbeats (id) ON DELETE CASCADE,
    day       TEXT NOT NULL CHECK (length(day) = 10),
    ran       INTEGER NOT NULL DEFAULT 0,
    failed    INTEGER NOT NULL DEFAULT 0,
    started   INTEGER NOT NULL DEFAULT 0,
    late      INTEGER NOT NULL DEFAULT 0,
    stuck     INTEGER NOT NULL DEFAULT 0,
    timed     INTEGER NOT NULL DEFAULT 0,
    run_ms    INTEGER NOT NULL DEFAULT 0,
    longest_ms INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (heartbeat, day)
) STRICT, WITHOUT ROWID;
CREATE INDEX heartbeat_days_by_day ON heartbeat_days (day);
