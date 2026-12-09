-- System services on bare metal (step 49d-2, f137): the state of the
-- systemd units a machine's host named, as its Ghostship last reported them
-- (replaced on each report), and conditions of a new kind, "unit" (a service
-- that failed, or stopped by itself). Kept only while the machine allows
-- "units"; gone with the machine.
CREATE TABLE machine_units (
    machine_id  TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    name        TEXT NOT NULL CHECK (length(name) <= 100),
    description TEXT NOT NULL CHECK (length(description) <= 100),
    load        TEXT NOT NULL CHECK (length(load) <= 20),
    active      TEXT NOT NULL CHECK (length(active) <= 20),
    sub         TEXT NOT NULL CHECK (length(sub) <= 20),
    since       INTEGER NOT NULL,
    seen_at     INTEGER NOT NULL,
    PRIMARY KEY (machine_id, name)
) STRICT;

CREATE TABLE machine_conditions_new (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('disk', 'temperature', 'container', 'offline', 'host', 'unit')),
    subject    TEXT NOT NULL CHECK (length(subject) <= 100),
    level      TEXT NOT NULL CHECK (level IN ('warning', 'critical')),
    detail     TEXT NOT NULL CHECK (length(detail) <= 200),
    first_seen INTEGER NOT NULL,
    last_seen  INTEGER NOT NULL,
    PRIMARY KEY (machine_id, kind, subject)
) STRICT;
INSERT INTO machine_conditions_new SELECT * FROM machine_conditions;
DROP TABLE machine_conditions;
ALTER TABLE machine_conditions_new RENAME TO machine_conditions;
