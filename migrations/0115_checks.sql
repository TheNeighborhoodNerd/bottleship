-- The newest answer of each network check a machine runs (JSON, capped when
-- kept), and conditions of a new kind, "check": one that keeps failing.
ALTER TABLE machine_stats ADD COLUMN checks TEXT NOT NULL DEFAULT '[]' CHECK (length(checks) <= 6000);

CREATE TABLE machine_conditions_new (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('disk', 'temperature', 'container', 'offline', 'host', 'unit', 'drive', 'busy', 'battery', 'pool', 'check')),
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
