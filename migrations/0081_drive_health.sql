-- Drive health from SMART (step 49d-3, f137): each reading keeps the drives
-- the machine's Ghostship read from its host's SMART file (JSON, like the
-- graphics cards), and conditions get a new kind, "drive" (a drive that says
-- it is failing, or has sectors it can't read).
ALTER TABLE machine_stats ADD COLUMN drives TEXT NOT NULL DEFAULT '[]';

CREATE TABLE machine_conditions_new (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('disk', 'temperature', 'container', 'offline', 'host', 'unit', 'drive')),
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
