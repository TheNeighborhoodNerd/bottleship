-- Host watch (step 51c, f149): conditions of a new kind, "host" (a new
-- listening port, a new container or image, a container given the machine's
-- own powers, a changed file, failed SSH logins), and what each machine is
-- known to have, so only what's new is warned about.
CREATE TABLE machine_conditions_new (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('disk', 'temperature', 'container', 'offline', 'host')),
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

-- What a machine is known to have: what was there when host watch started
-- (the baseline), and what an admin marked "expected" since. `pending` holds a
-- changed file's new fingerprint until it is marked expected.
CREATE TABLE host_watch_known (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('port', 'container', 'image', 'file', 'pending', 'expected')),
    key        TEXT NOT NULL CHECK (length(key) BETWEEN 1 AND 200),
    value      TEXT NOT NULL DEFAULT '' CHECK (length(value) <= 64),
    marked_by  INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    first_seen INTEGER NOT NULL,
    last_seen  INTEGER NOT NULL,
    PRIMARY KEY (machine_id, kind, key)
) STRICT;

-- When each machine's baseline was taken (none: the next report is it).
CREATE TABLE host_watch_state (
    machine_id   TEXT PRIMARY KEY NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    baselined_at INTEGER NOT NULL
) STRICT;
