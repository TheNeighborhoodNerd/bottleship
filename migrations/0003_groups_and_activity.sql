-- Groups (f42) and the activity log (f11).
-- All times are whole seconds since 1970 (UTC).

-- Groups an admin makes, such as "Family" or "Band members". Later steps let
-- each page, app and widget say which groups may see it. "Everyone" and
-- "signed-in people" are built in and are not rows here.
CREATE TABLE groups (
    id         INTEGER PRIMARY KEY NOT NULL,
    -- The name as the admin typed it, for display.
    name       TEXT NOT NULL,
    -- The same name in lower case, so "Family" and "family" can't both exist.
    name_key   TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE group_members (
    group_id   INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, account_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX group_members_by_account ON group_members (account_id);

-- What happened, for the admin to read. Entries older than the setting
-- "activity_days" are deleted as new ones are written.
--
-- Deliberately no link to `accounts`: the log keeps the name a person had at
-- the time, and outlives a deleted account. It never holds a password, a
-- code, or a name typed at sign-in that matches no account (that is often a
-- password typed into the wrong box).
CREATE TABLE activity (
    id         INTEGER PRIMARY KEY NOT NULL,
    at         INTEGER NOT NULL,
    -- Who did it, when someone was signed in or named.
    actor_id   INTEGER,
    actor_name TEXT,
    -- What happened, as a fixed word such as 'signed_in' (see activity.rs).
    event      TEXT NOT NULL,
    -- What it was done to (a username, a group name, a setting), if anything.
    subject    TEXT,
    before     TEXT,
    after      TEXT,
    -- The address the request came from, when there was a request.
    address    TEXT
) STRICT;

CREATE INDEX activity_by_time ON activity (at);
