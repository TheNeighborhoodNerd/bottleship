-- Matrix rooms can be a place alerts go (#526). The service list is a CHECK
-- on the table, which SQLite can only change by making the table again.
CREATE TABLE alert_destinations_new (
    id           INTEGER PRIMARY KEY,
    service      TEXT NOT NULL CHECK (service IN ('ntfy', 'gotify', 'discord', 'email', 'matrix')),
    shown        TEXT NOT NULL,
    sealed       BLOB NOT NULL,
    kinds        TEXT NOT NULL DEFAULT '',
    made_at      INTEGER NOT NULL,
    last_sent_at INTEGER,
    last_problem TEXT,
    hour_start   INTEGER NOT NULL DEFAULT 0,
    hour_count   INTEGER NOT NULL DEFAULT 0
) STRICT;
INSERT INTO alert_destinations_new
    (id, service, shown, sealed, kinds, made_at, last_sent_at, last_problem, hour_start, hour_count)
    SELECT id, service, shown, sealed, kinds, made_at, last_sent_at, last_problem, hour_start, hour_count
    FROM alert_destinations;
DROP TABLE alert_destinations;
ALTER TABLE alert_destinations_new RENAME TO alert_destinations;
