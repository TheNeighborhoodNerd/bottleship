-- Alert limits from an import for a host that isn't in Bottleship yet. They
-- become the host's own when one with that name is added or paired, and go
-- from here.
CREATE TABLE waiting_limits (
    host     TEXT NOT NULL COLLATE NOCASE CHECK (length(host) BETWEEN 1 AND 2048),
    kind     TEXT NOT NULL CHECK (kind IN ('disk', 'hot', 'cpu', 'memory', 'load', 'network')),
    warning  REAL NOT NULL CHECK (warning > 0 AND warning <= 1000000),
    critical REAL NOT NULL CHECK (critical > warning AND critical <= 1000000),
    minutes  INTEGER NOT NULL CHECK (minutes >= 0 AND minutes <= 60),
    made_by  INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    PRIMARY KEY (host, kind)
) STRICT;
