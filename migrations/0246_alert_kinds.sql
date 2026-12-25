-- New kinds of events (0.0.6). The list has every kind of the set, so the ones
-- that come later don't rebuild this table again.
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
                'number_alert', 'number_cleared', 'heartbeat_late', 'heartbeat_back',
                'intrusion_alert', 'suricata_stopped', 'suricata_back',
                'device_changed', 'device_port_new', 'device_gone',
                'member_expired', 'app_still_down', 'report_new',
                'container_alert', 'stack_put_back', 'stack_waiting',
                'container_job_failed', 'device_certificate', 'device_exposed',
                'heartbeat_failed', 'heartbeat_stuck', 'camera_zone',
                'app_opened',
                'security_updates', 'host_restarted', 'new_bottleship', 'link_slowed',
                'disk_full_soon', 'app_slow', 'app_updates',
                'internet_out', 'device_offline', 'media_request', 'weekly_summary')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT,
    urgent  INTEGER NOT NULL DEFAULT 0 CHECK (urgent IN (0, 1))
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at, address, urgent)
    SELECT id, kind, subject, at, address, urgent FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;

-- When something about a host was last told, for what is told at most once in
-- a while (its security updates: once a week). version: which one was told, of
-- a container's newer image, when its host says.
CREATE TABLE machine_told (
    machine TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    what    TEXT NOT NULL CHECK (length(what) BETWEEN 1 AND 80),
    at      INTEGER NOT NULL,
    version TEXT CHECK (version IS NULL OR length(version) <= 80),
    PRIMARY KEY (machine, what)
) STRICT;

-- The speed of each switch port, in megabits a second, as the switch says it
-- over SNMP. lower: a slower speed seen since lower_at and not told yet.
-- told: that it came down to this speed was told (two hosts may read a switch).
CREATE TABLE switch_speeds (
    machine  TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    switch   TEXT NOT NULL CHECK (length(switch) <= 64),
    port     TEXT NOT NULL CHECK (length(port) <= 64),
    speed    INTEGER NOT NULL CHECK (speed > 0),
    lower    INTEGER CHECK (lower IS NULL OR lower > 0),
    lower_at INTEGER,
    told     INTEGER NOT NULL DEFAULT 0 CHECK (told IN (0, 1)),
    seen     INTEGER NOT NULL,
    PRIMARY KEY (machine, switch, port)
) STRICT;

-- Places that hear what is wrong on a host hear these two as well, and places
-- that hear of a failed backup hear of a new version of Bottleship.
UPDATE alert_destinations SET kinds = kinds || ',security_updates,host_restarted'
 WHERE (',' || kinds || ',') LIKE '%,machine_warning,%';
UPDATE alert_destinations SET kinds = kinds || ',new_bottleship'
 WHERE (',' || kinds || ',') LIKE '%,backup_failed,%';
