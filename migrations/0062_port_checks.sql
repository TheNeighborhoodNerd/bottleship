-- TCP and DNS checks (step 49e, f138): an admin adds a port that should
-- accept a connection (SSH, MQTT, a database) or a resolver that should
-- answer a name (Pi-hole, AdGuard Home, a router). Uptime checks each one
-- every minute, like the addresses it finds on its own.
CREATE TABLE port_checks (
    id      INTEGER PRIMARY KEY NOT NULL,
    name    TEXT NOT NULL UNIQUE CHECK (length(name) BETWEEN 1 AND 100),
    kind    TEXT NOT NULL CHECK (kind IN ('tcp', 'dns')),
    host    TEXT NOT NULL CHECK (length(host) BETWEEN 1 AND 253),
    port    INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    lookup  TEXT CHECK (lookup IS NULL OR length(lookup) BETWEEN 1 AND 253),
    made_at INTEGER NOT NULL,
    CHECK ((kind = 'dns') = (lookup IS NOT NULL))
) STRICT;
