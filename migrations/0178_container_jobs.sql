-- Containers C4 (spec section 12): exactly two kinds of scheduled job per
-- machine, run by Bottleship inside that machine's update window (C2).
-- Ghostship keeps no schedule and no scripts.
CREATE TABLE container_jobs (
    machine_id  TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('prune_images', 'update_window')),
    every       TEXT NOT NULL DEFAULT 'week' CHECK (every IN ('day', 'week')),
    -- The spec's `on`, named so it needs no quotes in SQL.
    enabled     INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    last_run_at INTEGER,
    last_result TEXT CHECK (last_result IS NULL OR length(last_result) <= 300),
    PRIMARY KEY (machine_id, kind)
) STRICT;

-- A new kind of event: a scheduled job failed.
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
                'container_job_failed')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at, address)
    SELECT id, kind, subject, at, address FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;

UPDATE alert_destinations SET kinds = kinds || ',container_job_failed'
 WHERE (',' || kinds || ',') LIKE '%,update_put_back,%';
