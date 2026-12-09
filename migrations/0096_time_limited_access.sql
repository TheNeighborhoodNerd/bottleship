-- Time-limited access (#315): an invite can give an account N days, then it is
-- locked. A lock can be undone; nothing here ever deletes an account.

-- How many days of access an invite gives, counted from when the person
-- joins. NULL means no end (every invite so far).
ALTER TABLE invites ADD COLUMN access_days INTEGER
    CHECK (access_days IS NULL OR access_days BETWEEN 1 AND 3650);

-- When a member's access ends (seconds; NULL means never).
ALTER TABLE accounts ADD COLUMN access_until INTEGER;
-- When the account was locked, and why. Always set and cleared together.
ALTER TABLE accounts ADD COLUMN locked_at INTEGER;
ALTER TABLE accounts ADD COLUMN locked_reason TEXT
    CHECK (locked_reason IS NULL OR locked_reason IN ('ended', 'by_admin'));
-- When the "ending soon" email went, so it goes once.
ALTER TABLE accounts ADD COLUMN access_warned_at INTEGER;

CREATE INDEX accounts_access_until ON accounts (access_until)
    WHERE access_until IS NOT NULL;

-- Admins (the Admin and Co-Admins) never run out of access. The code never
-- sets these columns for an admin; these triggers make the database refuse
-- it too, so a restore, an import or a hand edit can't either.
CREATE TRIGGER accounts_admin_no_end_insert
BEFORE INSERT ON accounts
WHEN NEW.role = 'admin' AND (NEW.access_until IS NOT NULL OR NEW.locked_at IS NOT NULL)
BEGIN
    SELECT RAISE(ABORT, 'admins never run out of access');
END;

CREATE TRIGGER accounts_admin_no_end_update
BEFORE UPDATE ON accounts
WHEN NEW.role = 'admin' AND (NEW.access_until IS NOT NULL OR NEW.locked_at IS NOT NULL)
BEGIN
    SELECT RAISE(ABORT, 'admins never run out of access');
END;

-- A new kind of event: someone's time ran out and their account was locked.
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
                'member_expired')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
