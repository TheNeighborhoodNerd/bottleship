-- Step 49b (f135): numbers from widgets' reads, kept like Ghostship's readings:
-- every reading 7 days, a daily summary 90 days (src/history).

-- One number of one tile: the read it comes from (its place in the
-- integration's file) and its name ("count", or a sum's name), and what was
-- read (the app and its address), so a tile moved to another app starts again.
CREATE TABLE number_series (
    id      INTEGER PRIMARY KEY NOT NULL,
    tile_id INTEGER NOT NULL REFERENCES tiles (id) ON DELETE CASCADE,
    read    INTEGER NOT NULL CHECK (read BETWEEN 0 AND 255),
    name    TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    -- SHA-256 of the app and the address, so no address is kept twice.
    source  BLOB NOT NULL CHECK (length(source) = 32),
    -- When a whole read first didn't make it, NULL while it does. Forgotten
    -- after 7 days missing, so one odd answer doesn't wipe 90 days.
    missing_since INTEGER,
    UNIQUE (tile_id, read, name)
) STRICT;

-- At most one a minute per series.
CREATE TABLE number_readings (
    series_id INTEGER NOT NULL REFERENCES number_series (id) ON DELETE CASCADE,
    at        INTEGER NOT NULL,
    value     REAL NOT NULL,
    PRIMARY KEY (series_id, at)
) STRICT, WITHOUT ROWID;
-- For tidying by time (the oldest readings, the last days' summaries).
CREATE INDEX number_readings_by_time ON number_readings (at);

-- One row per series per day (UTC).
CREATE TABLE number_daily (
    series_id INTEGER NOT NULL REFERENCES number_series (id) ON DELETE CASCADE,
    day       INTEGER NOT NULL,
    average   REAL NOT NULL,
    low       REAL NOT NULL,
    high      REAL NOT NULL,
    readings  INTEGER NOT NULL,
    PRIMARY KEY (series_id, day)
) STRICT, WITHOUT ROWID;
CREATE INDEX number_daily_by_day ON number_daily (day);
