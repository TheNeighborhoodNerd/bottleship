-- Backups (roadmap step 14, f12 and f13). One row of settings.
--
-- sealed_key: the backup passphrase, stretched, then sealed with the key
-- file (2026-11-14: backups are always locked), so scheduled backups can
-- be locked with no admin there. The passphrase itself is never stored.
-- daily: scheduled backups on or off. at_minute: when, in minutes after
-- midnight in the site's time zone. website_files: whether scheduled
-- backups hold the website files (yes by default, with a switch).
-- last_*: how the last scheduled backup went, for the Backups page.
-- long_kept_at: when a backup was last set aside as the two-week copy.

CREATE TABLE backup_settings (
    id             INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    sealed_key     BLOB,
    daily          INTEGER NOT NULL DEFAULT 0 CHECK (daily IN (0, 1)),
    at_minute      INTEGER NOT NULL DEFAULT 180 CHECK (at_minute BETWEEN 0 AND 1439),
    website_files  INTEGER NOT NULL DEFAULT 1 CHECK (website_files IN (0, 1)),
    last_tried_at  INTEGER,
    last_problem   TEXT,
    long_kept_at   INTEGER
) STRICT;

INSERT INTO backup_settings (id) VALUES (1);
