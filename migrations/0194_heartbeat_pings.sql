-- Heartbeats (Status, 0.0.5): a job can say it started and that it failed,
-- not only that it ran, and each heartbeat keeps a short log of its pings.
-- `kind`: 'ok' (it ran), 'start' (it started) or 'fail' (it said it failed).
-- `ms`: how long the run took, from its start ping, when there was one.
-- `source`: the address the ping came from. Only the newest 100 pings of a
-- heartbeat are kept.
CREATE TABLE heartbeat_pings (
    id        INTEGER PRIMARY KEY NOT NULL,
    heartbeat INTEGER NOT NULL REFERENCES heartbeats (id) ON DELETE CASCADE,
    at        INTEGER NOT NULL,
    kind      TEXT NOT NULL CHECK (kind IN ('ok', 'start', 'fail')),
    ms        INTEGER CHECK (ms IS NULL OR ms >= 0),
    method    TEXT NOT NULL CHECK (method IN ('GET', 'POST')),
    source    TEXT NOT NULL CHECK (length(source) <= 45)
) STRICT;
CREATE INDEX heartbeat_pings_by_heartbeat ON heartbeat_pings (heartbeat, at);

-- When the running job started (empty when it isn't running), and whether
-- its last word was that it failed.
ALTER TABLE heartbeats ADD COLUMN started_at INTEGER;
ALTER TABLE heartbeats ADD COLUMN failed INTEGER NOT NULL DEFAULT 0 CHECK (failed IN (0, 1));

-- A new kind of event: a job said it failed.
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
                'heartbeat_failed')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at, address)
    SELECT id, kind, subject, at, address FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;

-- Services that already hear of late jobs hear of failed ones too.
UPDATE alert_destinations SET kinds = kinds || ',heartbeat_failed'
 WHERE (',' || kinds || ',') LIKE '%,heartbeat_late,%';
