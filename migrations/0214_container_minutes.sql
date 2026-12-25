-- What each container used, minute by minute for the last day (kept 25 hours),
-- so the Logs overview and a container's trend lines can show the last hour
-- or day as it happened. Same shape as container_hours (0134): keyed by
-- machine, container name and time, so a renamed container is a new one and
-- a removed machine takes its history with it. Nothing from any log is kept.
CREATE TABLE container_minutes (
    machine_id  TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    name        TEXT NOT NULL CHECK (length(name) <= 100),
    minute      INTEGER NOT NULL,
    cpu_sum     REAL NOT NULL,
    memory_sum  INTEGER NOT NULL,
    memory_max  INTEGER NOT NULL,
    receive_sum INTEGER NOT NULL,
    send_sum    INTEGER NOT NULL,
    readings    INTEGER NOT NULL CHECK (readings > 0),
    PRIMARY KEY (machine_id, name, minute)
) STRICT;
