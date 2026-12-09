-- Three new kinds of event (step 52, f153): a known device's name or maker
-- changed, a known device answers on a port it didn't before, and a known
-- device hasn't been seen for the days the admin chose.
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
                'device_changed', 'device_port_new', 'device_gone')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;

-- How many days a known device may be away before it is alerted (0: never),
-- and whether it has been alerted since it was last seen.
CREATE TABLE network_settings (
    id        INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    gone_days INTEGER NOT NULL DEFAULT 0 CHECK (gone_days BETWEEN 0 AND 90)
) STRICT;
INSERT INTO network_settings (id) VALUES (1);
ALTER TABLE network_devices
    ADD COLUMN gone_alerted INTEGER NOT NULL DEFAULT 0 CHECK (gone_alerted IN (0, 1));
