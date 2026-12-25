-- Migration 125. Ping checks (2026-12-06): Status sends a ping and the
-- check is up when the machine answers. A ping has no port, so the table is
-- made again with the port optional: a TCP or DNS check has one, a ping
-- check never does.
CREATE TABLE port_checks_new (
    id      INTEGER PRIMARY KEY NOT NULL,
    name    TEXT NOT NULL UNIQUE CHECK (length(name) BETWEEN 1 AND 100),
    kind    TEXT NOT NULL CHECK (kind IN ('tcp', 'dns', 'ping')),
    host    TEXT NOT NULL CHECK (length(host) BETWEEN 1 AND 253),
    port    INTEGER CHECK (port IS NULL OR port BETWEEN 1 AND 65535),
    lookup  TEXT CHECK (lookup IS NULL OR length(lookup) BETWEEN 1 AND 253),
    made_at INTEGER NOT NULL,
    CHECK ((kind = 'dns') = (lookup IS NOT NULL)),
    CHECK ((kind = 'ping') = (port IS NULL))
) STRICT;
INSERT INTO port_checks_new SELECT * FROM port_checks;
DROP TABLE port_checks;
ALTER TABLE port_checks_new RENAME TO port_checks;
