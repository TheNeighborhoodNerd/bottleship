-- Migration 99. Uptime like Uptime Kuma, part U3 (#336): alerts. Each monitor
-- can tell again while it stays down, and can choose which places hear it.

-- How many misses in a row, after the one that made it down, before the
-- next "still not answering" (0: never).
ALTER TABLE monitors ADD COLUMN resend_every INTEGER NOT NULL DEFAULT 0
    CHECK (resend_every BETWEEN 0 AND 1000);

-- The hour an app's alerts are counted in, so one flapping check can't use
-- up a place's alerts (at most 6 app alerts per monitor an hour).
ALTER TABLE monitors ADD COLUMN alert_hour_start INTEGER NOT NULL DEFAULT 0;
ALTER TABLE monitors ADD COLUMN alert_hour_count INTEGER NOT NULL DEFAULT 0;

-- Which state was last told (1 up, 0 down; NULL: none yet), and whether an
-- alert was held back this hour, so the latest state is sent once the hour
-- is over (a flapping check can't leave the admin believing the wrong state).
ALTER TABLE monitors ADD COLUMN told_up INTEGER CHECK (told_up IN (0, 1));
ALTER TABLE monitors ADD COLUMN alert_held INTEGER NOT NULL DEFAULT 0
    CHECK (alert_held IN (0, 1));
-- 1: only the places in monitor_alert_places hear it, even when every one of
-- them was deleted (then nobody does). 0: every place that takes app alerts.
ALTER TABLE monitors ADD COLUMN alerts_only INTEGER NOT NULL DEFAULT 0
    CHECK (alerts_only IN (0, 1));

-- Which alert places hear a monitor (when alerts_only is 1). Gone with the
-- monitor or the place.
CREATE TABLE monitor_alert_places (
    address        TEXT NOT NULL REFERENCES monitors (address) ON DELETE CASCADE,
    destination_id INTEGER NOT NULL REFERENCES alert_destinations (id) ON DELETE CASCADE,
    PRIMARY KEY (address, destination_id)
) STRICT, WITHOUT ROWID;

-- A new kind of event ("app still not answering"), and which monitor an
-- event is about (kept inside Bottleship, never sent to programs).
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
                'member_expired', 'app_still_down')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at)
    SELECT id, kind, subject, at FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
