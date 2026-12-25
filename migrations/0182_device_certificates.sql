-- S1: the certificate a device shows on its https ports (443 and 8443), read
-- by the service check: who it is for, who issued it, when it ends, and how
-- far the alerts for it have gone (0: none yet, 1: three weeks or less,
-- 2: a week or less, 3: ended), so each step alerts once.
ALTER TABLE network_ports ADD COLUMN cert_subject TEXT;
ALTER TABLE network_ports ADD COLUMN cert_issuer TEXT;
ALTER TABLE network_ports ADD COLUMN cert_ends INTEGER;
ALTER TABLE network_ports ADD COLUMN cert_alerted INTEGER NOT NULL DEFAULT 0;

-- A new kind of event: a known device's certificate runs out.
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
                'container_job_failed', 'device_certificate')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at, address)
    SELECT id, kind, subject, at, address FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;

-- Services that already hear of a known device's new port hear of this too.
UPDATE alert_destinations SET kinds = kinds || ',device_certificate'
 WHERE (',' || kinds || ',') LIKE '%,device_port_new,%';
