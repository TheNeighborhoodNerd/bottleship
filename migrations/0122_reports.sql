-- Migration 122. Report to Admin (#468, 2026-12-04: "a system where users
-- can report issues and make requests for features"). Each report belongs
-- to the account that sent it and goes with it. Admins reply, and mark it
-- New, Seen or Done. Text is capped here as well as in Rust.
CREATE TABLE reports (
    id          INTEGER PRIMARY KEY,
    account_id  INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('problem', 'request')),
    title       TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 120),
    body        TEXT NOT NULL CHECK (length(body) <= 4000),
    page        TEXT NOT NULL CHECK (length(page) <= 300),
    version     TEXT NOT NULL CHECK (length(version) <= 40),
    status      TEXT NOT NULL DEFAULT 'new' CHECK (status IN ('new', 'seen', 'done')),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX reports_by_person ON reports (account_id, created_at);

-- An admin's reply. The admin's account may go later; the reply stays.
CREATE TABLE report_replies (
    id          INTEGER PRIMARY KEY,
    report_id   INTEGER NOT NULL REFERENCES reports (id) ON DELETE CASCADE,
    account_id  INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    body        TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 2000),
    created_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX report_replies_by_report ON report_replies (report_id, created_at);

-- A new kind of event, "someone sent a report", for admins' alert places.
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
                'member_expired', 'app_still_down', 'report_new')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at, address)
    SELECT id, kind, subject, at, address FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
