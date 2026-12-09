-- Invite links (f47, roadmap step 15). An admin makes a link; the person
-- chooses their own username and password. 2026-11-14: the link always
-- makes a User, works once, and lasts 1 day unless the admin picks up to 7.
-- Only the link's fingerprint is kept, as for sign-in tokens.

CREATE TABLE invites (
    id           INTEGER PRIMARY KEY NOT NULL,
    code_hash    BLOB NOT NULL UNIQUE,
    made_by      INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    made_at      INTEGER NOT NULL,
    expires_at   INTEGER NOT NULL,
    used_at      INTEGER,
    used_by      INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    cancelled_at INTEGER
) STRICT;

CREATE TABLE invite_groups (
    invite_id INTEGER NOT NULL REFERENCES invites (id) ON DELETE CASCADE,
    group_id  INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    PRIMARY KEY (invite_id, group_id)
) STRICT, WITHOUT ROWID;
