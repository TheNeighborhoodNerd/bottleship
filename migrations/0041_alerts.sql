-- Alerts and push notifications (step 38, s25, f65 f67 f74 f75).

-- New event kinds: certificate and domain running out, an admin signing in
-- from somewhere new, a burst of failed sign-ins, no recent backup.
CREATE TABLE event_outbox_new (
    id      INTEGER PRIMARY KEY NOT NULL,
    kind    TEXT NOT NULL CHECK (kind IN (
                'member_joined', 'member_left', 'app_down', 'app_up',
                'backup_finished', 'backup_failed', 'edge_warning',
                'cert_expiring', 'domain_expiring', 'admin_sign_in',
                'failed_sign_ins', 'backup_stale')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;

-- Where alerts go. The whole address (with any token in it) is sealed;
-- `shown` is the address without its secret part. `kinds` lists the event
-- kinds it gets, separated by commas.
CREATE TABLE alert_destinations (
    id           INTEGER PRIMARY KEY,
    service      TEXT NOT NULL CHECK (service IN ('ntfy', 'gotify', 'discord', 'email')),
    shown        TEXT NOT NULL,
    sealed       BLOB NOT NULL,
    kinds        TEXT NOT NULL DEFAULT '',
    made_at      INTEGER NOT NULL,
    last_sent_at INTEGER,
    last_problem TEXT,
    -- Alerts sent in the current hour, to cap a flood (30 an hour).
    hour_start   INTEGER NOT NULL DEFAULT 0,
    hour_count   INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Alerts sent lately, so the same one isn't sent again too soon.
CREATE TABLE alerts_sent (
    kind    TEXT NOT NULL,
    subject TEXT NOT NULL,
    at      INTEGER NOT NULL
) STRICT;
CREATE INDEX alerts_sent_by_kind ON alerts_sent (kind, subject, at);

-- Where each admin has signed in from (an address, or an IPv6 /64), for
-- "an admin signed in from somewhere new".
CREATE TABLE admin_sign_in_places (
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    place      TEXT NOT NULL,
    last_seen  INTEGER NOT NULL,
    PRIMARY KEY (account_id, place)
) STRICT, WITHOUT ROWID;
