-- More new alerts (0.0.6): a disk that will be full soon, new versions of
-- apps, a slow app, and a sign-in to one's own account from somewhere new.

-- When a check was last told to be slow; empty while it answers as usual.
ALTER TABLE monitors ADD COLUMN slow_at INTEGER;

-- Sign-ins from somewhere new whose email to that person waits to be sent.
-- Kept only until then.
CREATE TABLE sign_in_mail (
    id         INTEGER PRIMARY KEY NOT NULL,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    at         INTEGER NOT NULL
) STRICT;

-- Places that hear what is wrong on a host hear this as well.
UPDATE alert_destinations SET kinds = kinds || ',disk_full_soon'
 WHERE (',' || kinds || ',') LIKE '%,machine_warning,%';
