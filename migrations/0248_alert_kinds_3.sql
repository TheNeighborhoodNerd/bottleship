-- The last of the new alerts (0.0.6): a chosen device offline, someone asked
-- for a film or show, and the weekly summary. ("The internet was down" keeps
-- nothing.)

-- Told when this device goes offline, and whether that was told this time.
ALTER TABLE network_devices ADD COLUMN watched INTEGER NOT NULL DEFAULT 0 CHECK (watched IN (0, 1));
ALTER TABLE network_devices ADD COLUMN away_told INTEGER NOT NULL DEFAULT 0 CHECK (away_told IN (0, 1));

-- When this source says the device was really there (seen is when it was last
-- on its list, which some keep long after). NULL: it never said.
ALTER TABLE network_seen ADD COLUMN sighted INTEGER;

-- The newest request seen on each Seerr connection.
CREATE TABLE media_requests_seen (
    connection_id INTEGER PRIMARY KEY NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    newest        INTEGER NOT NULL
) STRICT;

-- The last days' scheduled backups, for the weekly summary.
CREATE TABLE backup_runs (
    at INTEGER PRIMARY KEY NOT NULL,
    ok INTEGER NOT NULL CHECK (ok IN (0, 1))
) STRICT;
