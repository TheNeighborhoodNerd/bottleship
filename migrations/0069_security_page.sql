-- Step 50b (f144): the Security page. Admins only; nothing here is for
-- plugins, the API or any token.

-- The page's one row of settings: the alert floor, and this hour's count of
-- intrusion alerts sent, so a noisy network can't fill every alert service.
CREATE TABLE security_settings (
    id         INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    -- Alerts are sent for Suricata's severity 1 up to this (1: high only,
    -- 2: high and medium, 3: high, medium and low); 0: every alert.
    floor      INTEGER NOT NULL DEFAULT 1 CHECK (floor BETWEEN 0 AND 3),
    hour_start INTEGER NOT NULL DEFAULT 0,
    told       INTEGER NOT NULL DEFAULT 0 CHECK (told >= 0)
) STRICT;
INSERT INTO security_settings (id) VALUES (1);

-- A rule or a device whose alerts are listed but never sent. `target`: the
-- rule's number, the device's hardware address, or an address (a device
-- the network map doesn't know). `until` NULL: for good.
CREATE TABLE security_mutes (
    id      INTEGER PRIMARY KEY NOT NULL,
    what    TEXT NOT NULL CHECK (what IN ('rule', 'device', 'address')),
    target  TEXT NOT NULL CHECK (length(target) BETWEEN 1 AND 64),
    -- What the page calls it when it was muted (a rule's or device's name).
    label   TEXT NOT NULL CHECK (length(label) <= 256),
    until   INTEGER,
    reason  TEXT NOT NULL CHECK (length(reason) <= 200),
    made_at INTEGER NOT NULL,
    UNIQUE (what, target)
) STRICT;

-- After 30 days an alert is folded in here: only how many times, per
-- machine, rule and source address ('' for none), and when first and last.
-- Kept a year.
CREATE TABLE security_alert_counts (
    machine_id   TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    signature_id INTEGER NOT NULL CHECK (signature_id >= 0),
    signature    TEXT NOT NULL CHECK (length(signature) <= 256),
    severity     INTEGER NOT NULL CHECK (severity BETWEEN 0 AND 255),
    -- An anomaly's name (they all have rule number 0), else ''.
    name_key     TEXT NOT NULL DEFAULT '' CHECK (length(name_key) <= 256),
    src_ip       TEXT NOT NULL CHECK (length(src_ip) <= 64),
    times        INTEGER NOT NULL CHECK (times >= 1),
    first_at     INTEGER NOT NULL,
    last_at      INTEGER NOT NULL,
    PRIMARY KEY (machine_id, signature_id, name_key, src_ip)
) STRICT;
-- Counts go after a year, and past a limit per machine the oldest lose
-- their address: both look by time.
CREATE INDEX security_alert_counts_by_machine ON security_alert_counts (machine_id, last_at);
CREATE INDEX security_alert_counts_by_time ON security_alert_counts (last_at);

-- Three new kinds of event: Suricata flagged something at or above the
-- floor, Suricata stopped on a machine, and it is back.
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
                'intrusion_alert', 'suricata_stopped', 'suricata_back')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
