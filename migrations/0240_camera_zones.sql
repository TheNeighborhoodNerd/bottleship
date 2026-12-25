-- The zones of a Frigate connection an admin wants to hear about (0.0.6).
-- No picture and no detection is kept: only the ids already told of.
CREATE TABLE camera_zones (
    connection_id INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    camera        TEXT NOT NULL CHECK (length(camera) BETWEEN 1 AND 100),
    zone          TEXT NOT NULL CHECK (length(zone) BETWEEN 1 AND 100),
    -- Ids of the last hour's detections in this zone (JSON), so each is told
    -- once. NULL until Frigate was first asked: what was there before the
    -- zone was picked is never told.
    seen          TEXT CHECK (seen IS NULL OR json_valid(seen)),
    told_at       INTEGER,
    PRIMARY KEY (connection_id, camera, zone)
) STRICT;

-- A new kind of event: a camera saw something in a picked zone.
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
                'heartbeat_failed', 'heartbeat_stuck', 'camera_zone')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT,
    urgent  INTEGER NOT NULL DEFAULT 0 CHECK (urgent IN (0, 1))
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at, address, urgent)
    SELECT id, kind, subject, at, address, urgent FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
