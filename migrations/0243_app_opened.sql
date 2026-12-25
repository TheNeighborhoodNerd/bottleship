-- A new kind of event (0.0.6): an app Bottleship guards can be reached past
-- its sign-in, through someone else's router in Traefik.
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
                'app_opened')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT,
    urgent  INTEGER NOT NULL DEFAULT 0 CHECK (urgent IN (0, 1))
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at, address, urgent)
    SELECT id, kind, subject, at, address, urgent FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
