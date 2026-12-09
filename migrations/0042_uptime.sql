-- Uptime and status page (step 40, s26, f66 and f38).

-- Every address checked (app tiles, app connections, websites), by its
-- address. `misses` counts checks in a row with no good answer; it is down
-- only after two.
CREATE TABLE monitors (
    address      TEXT PRIMARY KEY NOT NULL,
    -- The name shown to admins, and on the status page (never the address).
    name         TEXT NOT NULL,
    up           INTEGER CHECK (up IN (0, 1)),
    since        INTEGER,
    misses       INTEGER NOT NULL DEFAULT 0,
    checked_at   INTEGER,
    last_ms      INTEGER,
    skip         INTEGER NOT NULL DEFAULT 0 CHECK (skip IN (0, 1)),
    on_status    INTEGER NOT NULL DEFAULT 0 CHECK (on_status IN (0, 1)),
    -- Still found among tiles, connections or websites at the last round.
    seen_at      INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- Each check, kept a week.
CREATE TABLE uptime_checks (
    address TEXT NOT NULL,
    at      INTEGER NOT NULL,
    up      INTEGER NOT NULL CHECK (up IN (0, 1)),
    ms      INTEGER
) STRICT;
CREATE INDEX uptime_checks_by_address ON uptime_checks (address, at);
CREATE INDEX uptime_checks_by_time ON uptime_checks (at);

-- A day's summary, kept 90 days. `day` is the UTC day number.
CREATE TABLE uptime_days (
    address  TEXT NOT NULL,
    day      INTEGER NOT NULL,
    checks   INTEGER NOT NULL,
    ups      INTEGER NOT NULL,
    total_ms INTEGER NOT NULL,
    PRIMARY KEY (address, day)
) STRICT, WITHOUT ROWID;
