-- Step 44f (f121): the one machine that tells the owner when Bottleship
-- itself stops answering, and the alert kind its destinations tick.
ALTER TABLE machines ADD COLUMN watcher INTEGER NOT NULL DEFAULT 0 CHECK (watcher IN (0, 1));
-- It has been the watcher, so it may still hold a copy of the alert
-- settings: told to drop it on every connection while it isn't the watcher.
ALTER TABLE machines ADD COLUMN watched INTEGER NOT NULL DEFAULT 0 CHECK (watched IN (0, 1));
CREATE UNIQUE INDEX machines_one_watcher ON machines (watcher) WHERE watcher = 1;

CREATE TABLE event_outbox_new (
    id      INTEGER PRIMARY KEY NOT NULL,
    kind    TEXT NOT NULL CHECK (kind IN (
                'member_joined', 'member_left', 'app_down', 'app_up',
                'backup_finished', 'backup_failed', 'edge_warning',
                'cert_expiring', 'domain_expiring', 'admin_sign_in',
                'failed_sign_ins', 'backup_stale', 'co_admin_action',
                'update_put_back', 'update_broken',
                'machine_warning', 'machine_cleared', 'bottleship_down')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
