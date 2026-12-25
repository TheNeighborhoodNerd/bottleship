-- Step 44e (f78): what is wrong on each machine now (a disk nearly full,
-- running hot, a container in trouble, not heard from), kept so an alert goes
-- out only when something is raised, gets worse, or clears.
CREATE TABLE machine_conditions (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('disk', 'temperature', 'container', 'offline')),
    subject    TEXT NOT NULL CHECK (length(subject) <= 100),
    level      TEXT NOT NULL CHECK (level IN ('warning', 'critical')),
    detail     TEXT NOT NULL CHECK (length(detail) <= 200),
    first_seen INTEGER NOT NULL,
    last_seen  INTEGER NOT NULL,
    PRIMARY KEY (machine_id, kind, subject)
) STRICT;

-- Their alerts.
CREATE TABLE event_outbox_new (
    id      INTEGER PRIMARY KEY NOT NULL,
    kind    TEXT NOT NULL CHECK (kind IN (
                'member_joined', 'member_left', 'app_down', 'app_up',
                'backup_finished', 'backup_failed', 'edge_warning',
                'cert_expiring', 'domain_expiring', 'admin_sign_in',
                'failed_sign_ins', 'backup_stale', 'co_admin_action',
                'update_put_back', 'update_broken',
                'machine_warning', 'machine_cleared')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;

-- Places already told when an app stops answering are told about these too.
UPDATE alert_destinations SET kinds = kinds || ',machine_warning,machine_cleared'
 WHERE (',' || kinds || ',') LIKE '%,app_down,%';
