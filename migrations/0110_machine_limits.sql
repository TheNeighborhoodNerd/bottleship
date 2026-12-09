-- Alert limits an owner sets for one machine: the warning and critical
-- levels of a kind (disk use, temperature, processor, memory, load and network use). A
-- kind with no row uses the standard limits.
CREATE TABLE machine_limits (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('disk', 'hot', 'cpu', 'memory', 'load', 'network')),
    warning    REAL NOT NULL CHECK (warning > 0 AND warning <= 1000000),
    critical   REAL NOT NULL CHECK (critical > warning AND critical <= 1000000),
    PRIMARY KEY (machine_id, kind)
) STRICT;
