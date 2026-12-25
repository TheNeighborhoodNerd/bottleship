-- Database checks (0.0.5): Status signs in to a database and asks it a fixed
-- harmless question (PostgreSQL, MySQL/MariaDB, Redis, MongoDB). The table is
-- made again so `kind` takes the new kinds, with the sign-in kept beside the
-- check: the account name, the password sealed with the key file and tied to
-- the check's address (NULL: none), the database to open (empty: the
-- account's own) and whether the connection is encrypted.
CREATE TABLE port_checks_new (
    id      INTEGER PRIMARY KEY NOT NULL,
    name    TEXT NOT NULL UNIQUE CHECK (length(name) BETWEEN 1 AND 100),
    kind    TEXT NOT NULL CHECK (kind IN ('tcp', 'dns', 'ping', 'postgres', 'mysql', 'redis', 'mongodb')),
    host    TEXT NOT NULL CHECK (length(host) BETWEEN 1 AND 253),
    port    INTEGER CHECK (port IS NULL OR port BETWEEN 1 AND 65535),
    lookup  TEXT CHECK (lookup IS NULL OR length(lookup) BETWEEN 1 AND 253),
    made_at INTEGER NOT NULL,
    record  TEXT CHECK (record IS NULL OR (kind = 'dns' AND record IN ('AAAA', 'CNAME', 'MX', 'TXT'))),
    wanted  TEXT CHECK (wanted IS NULL OR (kind = 'dns' AND length(wanted) BETWEEN 1 AND 255)),
    login   TEXT CHECK (login IS NULL OR (kind IN ('postgres', 'mysql', 'redis', 'mongodb') AND length(login) BETWEEN 1 AND 100)),
    secret  BLOB CHECK (secret IS NULL OR login IS NOT NULL OR kind = 'redis'),
    dbname  TEXT CHECK (dbname IS NULL OR (kind IN ('postgres', 'mysql', 'redis', 'mongodb') AND length(dbname) <= 100)),
    secure  INTEGER NOT NULL DEFAULT 0 CHECK (secure IN (0, 1) AND (secure = 0 OR kind IN ('postgres', 'mysql', 'redis', 'mongodb'))),
    CHECK ((kind = 'dns') = (lookup IS NOT NULL)),
    CHECK ((kind = 'ping') = (port IS NULL))
) STRICT;
INSERT INTO port_checks_new (id, name, kind, host, port, lookup, made_at, record, wanted)
    SELECT id, name, kind, host, port, lookup, made_at, record, wanted FROM port_checks;
DROP TABLE port_checks;
ALTER TABLE port_checks_new RENAME TO port_checks;
