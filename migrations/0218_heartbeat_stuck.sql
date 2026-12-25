-- A heartbeat can say how long a run may take: a job that started (at its
-- /start address) and never finished in that time is "stuck", with an alert
-- of its own. NULL = not watched, as every heartbeat so far.
ALTER TABLE heartbeats ADD COLUMN max_run_seconds INTEGER CHECK (max_run_seconds IS NULL OR max_run_seconds >= 60);
ALTER TABLE heartbeats ADD COLUMN stuck INTEGER NOT NULL DEFAULT 0 CHECK (stuck IN (0, 1));

-- A new kind of event: a job started and never finished.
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
                'heartbeat_failed', 'heartbeat_stuck')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at, address)
    SELECT id, kind, subject, at, address FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;

-- Services that already hear of late jobs hear of stuck ones too.
UPDATE alert_destinations SET kinds = kinds || ',heartbeat_stuck'
 WHERE (',' || kinds || ',') LIKE '%,heartbeat_late,%';
