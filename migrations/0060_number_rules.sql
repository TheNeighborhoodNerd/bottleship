-- Step 49c (f136): alert rules on widgets' numbers (src/history/rules.rs).
-- A rule watches one kept number (number_series): above or below a value,
-- for some minutes, and clears when it has been back for some minutes.

CREATE TABLE number_rules (
    id            INTEGER PRIMARY KEY NOT NULL,
    -- The number goes (tile deleted, moved to another app, missing 7 days):
    -- its rules go with it.
    series_id     INTEGER NOT NULL REFERENCES number_series (id) ON DELETE CASCADE,
    direction     TEXT NOT NULL CHECK (direction IN ('above', 'below')),
    value         REAL NOT NULL,
    for_minutes   INTEGER NOT NULL CHECK (for_minutes IN (1, 5, 10, 15, 30, 60)),
    clear_minutes INTEGER NOT NULL CHECK (clear_minutes IN (5, 10, 15, 30, 60)),
    -- Who made it (the Admin is told when a Co-Admin deletes theirs).
    made_by       INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    made_at       INTEGER NOT NULL,
    -- The first reading of the current run on the wrong side (NULL: none).
    over_since    INTEGER,
    -- 1 once the start alert went out, until the clear one did. An alert
    -- held back by the hourly limit leaves this as it was, so a later
    -- reading raises it.
    firing        INTEGER NOT NULL DEFAULT 0 CHECK (firing IN (0, 1)),
    -- While firing: the first reading of the current run back (NULL: none).
    back_since    INTEGER,
    -- The last reading looked at, and the time between it and the one
    -- before, to notice gaps (longer than an hour and than twice the usual
    -- time between readings) and clocks stepping back.
    last_at       INTEGER,
    spacing       INTEGER
) STRICT;
CREATE INDEX number_rules_series ON number_rules (series_id);

-- The app and address alone (SHA-256), without the file's version: when
-- only the version changes, rules move to the new version's numbers of the
-- same name. NULL for numbers kept before this.
ALTER TABLE number_series ADD COLUMN place BLOB CHECK (place IS NULL OR length(place) = 32);

-- Number alerts told in the hour that began at hour_start, in all (one
-- row): at most 10 an hour, so rules can't use up a place's 30-an-hour
-- limit and hold back sign-in or backup alerts.
CREATE TABLE number_alert_hour (
    id         INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    hour_start INTEGER NOT NULL,
    told       INTEGER NOT NULL
) STRICT;

-- Two new kinds of event: a number's rule started, and it cleared.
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
                'number_alert', 'number_cleared')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
