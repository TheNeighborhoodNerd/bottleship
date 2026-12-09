-- A Co-Admin acted on something the Admin made (2026-11-18): Co-Admins do
-- full site admin work, and the Admin is told when it touches their things.
CREATE TABLE event_outbox_new (
    id      INTEGER PRIMARY KEY NOT NULL,
    kind    TEXT NOT NULL CHECK (kind IN (
                'member_joined', 'member_left', 'app_down', 'app_up',
                'backup_finished', 'backup_failed', 'edge_warning',
                'cert_expiring', 'domain_expiring', 'admin_sign_in',
                'failed_sign_ins', 'backup_stale', 'co_admin_action')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;

-- Places already told about admins signing in from somewhere new are told
-- about this too.
UPDATE alert_destinations SET kinds = kinds || ',co_admin_action'
 WHERE (',' || kinds || ',') LIKE '%,admin_sign_in,%';
