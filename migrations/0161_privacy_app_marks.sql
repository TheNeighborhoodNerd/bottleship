-- "Members don't use this" (privacy round 2): an admin can say members do not
-- use an app that is on the privacy notice. The app's sentences stay on the
-- notice; the mark only adds the admin's line and reason under them. Every
-- change is in the activity log.
CREATE TABLE privacy_app_marks (
    app_key    TEXT PRIMARY KEY NOT NULL CHECK (length(app_key) <= 64),
    reason     TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 200),
    by_account INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    at         INTEGER NOT NULL
) STRICT;
