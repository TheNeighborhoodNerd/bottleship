-- Step 44b: the devices on the home network (network map). One row per
-- hardware address, merged across sources; what each source last said is
-- kept beside it, newest only, so there is no history of who was home when.
CREATE TABLE network_devices (
    mac        TEXT PRIMARY KEY NOT NULL CHECK (length(mac) = 17),
    -- The admin's own name for it, and the group it is in ("Living room").
    name       TEXT CHECK (name IS NULL OR length(name) BETWEEN 1 AND 64),
    place      TEXT CHECK (place IS NULL OR length(place) BETWEEN 1 AND 40),
    known      INTEGER NOT NULL DEFAULT 0 CHECK (known IN (0, 1)),
    first_seen INTEGER NOT NULL,
    last_seen  INTEGER NOT NULL
) STRICT;

CREATE TABLE network_seen (
    mac        TEXT NOT NULL REFERENCES network_devices (mac) ON DELETE CASCADE,
    connection INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    name       TEXT CHECK (name IS NULL OR length(name) <= 256),
    -- Space-separated, at most eight.
    ips        TEXT NOT NULL DEFAULT '' CHECK (length(ips) <= 400),
    kind       TEXT CHECK (kind IS NULL OR kind IN ('router', 'switch', 'access_point', 'wired', 'wireless')),
    uplink     TEXT CHECK (uplink IS NULL OR length(uplink) = 17),
    signal     INTEGER CHECK (signal IS NULL OR signal BETWEEN -120 AND 0),
    seen       INTEGER NOT NULL,
    PRIMARY KEY (mac, connection)
) STRICT;
CREATE INDEX network_seen_connection ON network_seen (connection);

-- Sources that have been looked through once. The first look at a new
-- source only learns what is there, so adding a router doesn't send an
-- alert for every device already at home.
CREATE TABLE network_sources (
    connection INTEGER PRIMARY KEY NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    -- NULL until its first good look.
    first_look INTEGER,
    last_look  INTEGER NOT NULL,
    -- Why the last look failed, if it did (shown on the Network page).
    problem    TEXT CHECK (problem IS NULL OR length(problem) <= 200),
    -- New-device alerts sent in the hour that began at alert_hour: a
    -- device cycling hardware addresses can't send hundreds an hour.
    alert_hour INTEGER NOT NULL DEFAULT 0,
    alerts     INTEGER NOT NULL DEFAULT 0
) STRICT;

-- A new kind of event: a device joined the home network.
CREATE TABLE event_outbox_new (
    id      INTEGER PRIMARY KEY NOT NULL,
    kind    TEXT NOT NULL CHECK (kind IN (
                'member_joined', 'member_left', 'app_down', 'app_up',
                'backup_finished', 'backup_failed', 'edge_warning',
                'cert_expiring', 'domain_expiring', 'admin_sign_in',
                'failed_sign_ins', 'backup_stale', 'co_admin_action',
                'update_put_back', 'update_broken',
                'machine_warning', 'machine_cleared', 'bottleship_down',
                'cloudflare_problem', 'cloudflare_address', 'device_new')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
