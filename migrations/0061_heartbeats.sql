-- Heartbeats (step 49e, f138): a job Bottleship can't watch itself (a backup,
-- a timed task on another machine) asks its own secret address at least every
-- `every_seconds`. Past that and `grace_seconds` it is late: one alert, and
-- the next ping clears it. Only a hash of the address's secret is kept.
CREATE TABLE heartbeats (
    id            INTEGER PRIMARY KEY NOT NULL,
    name          TEXT NOT NULL UNIQUE CHECK (length(name) BETWEEN 1 AND 100),
    secret_hash   BLOB NOT NULL UNIQUE CHECK (length(secret_hash) = 32),
    every_seconds INTEGER NOT NULL CHECK (every_seconds BETWEEN 60 AND 2678400),
    grace_seconds INTEGER NOT NULL CHECK (grace_seconds BETWEEN 0 AND 86400),
    made_at       INTEGER NOT NULL,
    last_ping_at  INTEGER,
    late          INTEGER NOT NULL DEFAULT 0 CHECK (late IN (0, 1))
) STRICT;

-- Two new kinds of event: a heartbeat is late, and it came back.
CREATE TABLE event_outbox_new (
    id      INTEGER PRIMARY KEY NOT NULL,
    kind    TEXT NOT NULL CHECK (kind IN (
                'member_joined', 'member_left', 'app_down', 'app_up',
                'backup_finished', 'backup_failed', 'edge_warning',
                'cert_expiring', 'domain_expiring', 'admin_sign_in',
                'failed_sign_ins', 'backup_stale', 'co_admin_action',
                'update_put_back', 'update_broken',
                'machine_warning', 'machine_cleared', 'bottleship_down',
                'cloudflare_problem', 'cloudflare_address', 'device_new',
                'number_alert', 'number_cleared', 'heartbeat_late', 'heartbeat_back')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
