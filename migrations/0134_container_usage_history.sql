-- What each container used, by the hour (kept 7 days) and by the day (kept
-- 90), so "busiest containers" can look back further than the raw readings
-- (#519, task 7). Keyed by machine, container name and time: a renamed
-- container is a new one.
CREATE TABLE container_hours (
    machine_id  TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    name        TEXT NOT NULL CHECK (length(name) <= 100),
    hour        INTEGER NOT NULL,
    cpu_sum     REAL NOT NULL,
    memory_sum  INTEGER NOT NULL,
    memory_max  INTEGER NOT NULL,
    receive_sum INTEGER NOT NULL,
    send_sum    INTEGER NOT NULL,
    readings    INTEGER NOT NULL CHECK (readings > 0),
    PRIMARY KEY (machine_id, name, hour)
) STRICT;

CREATE TABLE container_days (
    machine_id  TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    name        TEXT NOT NULL CHECK (length(name) <= 100),
    day         INTEGER NOT NULL,
    cpu_sum     REAL NOT NULL,
    memory_sum  INTEGER NOT NULL,
    memory_max  INTEGER NOT NULL,
    receive_sum INTEGER NOT NULL,
    send_sum    INTEGER NOT NULL,
    readings    INTEGER NOT NULL CHECK (readings > 0),
    PRIMARY KEY (machine_id, name, day)
) STRICT;
