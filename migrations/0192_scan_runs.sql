-- Each sweep a machine's Ghostship ran (Scanopy port, P3 Scan): by the hourly
-- schedule or asked with "Scan now". Counts, times and subnets only, checked
-- (ghostship_proto::scan::checked); the devices found go to the network map
-- as before. `subnets` and `warnings` are comma-separated words. A run still
-- going (`scanning`, `naming`) is updated by each report; one the machine
-- stops reporting (Ghostship restarted) is ended as failed, `interrupted`.
-- Gone with the machine.
CREATE TABLE scan_runs (
    machine     TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    started_at  INTEGER NOT NULL,
    finished_at INTEGER,
    asked       INTEGER NOT NULL DEFAULT 0 CHECK (asked IN (0, 1)),
    subnets     TEXT NOT NULL DEFAULT '' CHECK (length(subnets) <= 8 * 19),
    total       INTEGER NOT NULL CHECK (total BETWEEN 0 AND 8192),
    done        INTEGER NOT NULL CHECK (done BETWEEN 0 AND total),
    found       INTEGER NOT NULL CHECK (found >= 0),
    phase       TEXT NOT NULL CHECK (phase IN ('scanning', 'naming', 'complete', 'failed')),
    warnings    TEXT NOT NULL DEFAULT '' CHECK (length(warnings) <= 200),
    updated     INTEGER NOT NULL,
    PRIMARY KEY (machine, started_at)
) STRICT;
