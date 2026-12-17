-- Maintenance times (#521, task 6): while one is on, the checks it names are
-- not asked, send no alerts and are left out of uptime. One-off times are
-- UTC seconds; weekly ones are days and a clock time in the site's time zone,
-- so they keep their clock time when the clocks change.
CREATE TABLE check_maintenance (
    id             INTEGER PRIMARY KEY,
    name           TEXT NOT NULL,
    weekly         INTEGER NOT NULL DEFAULT 0 CHECK (weekly IN (0, 1)),
    starts_at      INTEGER,
    ends_at        INTEGER,
    weekdays       INTEGER NOT NULL DEFAULT 0,
    start_minute   INTEGER NOT NULL DEFAULT 0,
    length_minutes INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE check_maintenance_targets (
    maintenance_id INTEGER NOT NULL REFERENCES check_maintenance (id) ON DELETE CASCADE,
    address        TEXT,
    group_id       INTEGER
);
CREATE INDEX check_maintenance_targets_by_window ON check_maintenance_targets (maintenance_id);
