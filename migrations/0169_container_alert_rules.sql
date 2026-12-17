-- Migration 163. Container alert rules (C6, from the Dozzle study): lines in
-- a container's log, its processor or memory use, or things that happen to
-- it. Ghostship applies them on the machine and sends only what matched
-- (src/machines/alert_rules.rs). Made from forms; the rule itself is kept as
-- the JSON Ghostship is sent (ghostship_proto::alerts), checked in Rust.
CREATE TABLE container_alert_rules (
    id          INTEGER PRIMARY KEY NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('log', 'metric', 'event')),
    rule        TEXT NOT NULL CHECK (length(rule) <= 4000),
    enabled     INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    -- Who made it (the Admin is told when a Co-Admin deletes theirs).
    made_by     INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    made_at     INTEGER NOT NULL
) STRICT;

-- How often each rule fired, per container and machine, and when last: the
-- page's "Triggered 4 times in 2 containers", and the rule's wait between
-- alerts kept here too (Ghostship keeps one as well; this one survives a
-- reconnection).
CREATE TABLE container_alert_hits (
    rule_id     INTEGER NOT NULL REFERENCES container_alert_rules (id) ON DELETE CASCADE,
    machine_id  TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    container   TEXT NOT NULL CHECK (length(container) <= 255),
    count       INTEGER NOT NULL,
    last_at     INTEGER NOT NULL,
    -- The last alert's words, as sent (already redacted and cut).
    last_detail TEXT NOT NULL CHECK (length(last_detail) <= 300),
    PRIMARY KEY (rule_id, machine_id, container)
) STRICT;

-- Alerts each rule told in the hour that began at hour_start: one noisy rule
-- can't use up the hour for the others (found in the live check: a chatty log
-- rule took all of it and a crash alert after it was lost).
CREATE TABLE container_alert_hour (
    rule_id    INTEGER PRIMARY KEY NOT NULL REFERENCES container_alert_rules (id) ON DELETE CASCADE,
    hour_start INTEGER NOT NULL,
    told       INTEGER NOT NULL
) STRICT;

-- A new kind of event: a container alert rule matched.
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
                'container_alert')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at, address)
    SELECT id, kind, subject, at, address FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
