-- Invites for a whole club (f47, roadmap step 20). An invite can now be used
-- by several people, one row in invite_uses for each. invites.used_at now
-- means "used up at": the join that takes the last use sets it. used_by is no
-- longer written; invite_uses says who joined.

ALTER TABLE invites ADD COLUMN max_uses INTEGER NOT NULL DEFAULT 1;

CREATE TABLE invite_uses (
    invite_id  INTEGER NOT NULL REFERENCES invites (id) ON DELETE CASCADE,
    account_id INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    username   TEXT NOT NULL,
    used_at    INTEGER NOT NULL
) STRICT;
CREATE INDEX invite_uses_by_invite ON invite_uses (invite_id);

-- Invites used before this step keep their one use.
INSERT INTO invite_uses (invite_id, account_id, username, used_at)
SELECT i.id, i.used_by, COALESCE(a.username, ''), i.used_at
FROM invites i LEFT JOIN accounts a ON a.id = i.used_by
WHERE i.used_at IS NOT NULL;

-- Invite emails sent, to keep to the hourly limit (never the address).
CREATE TABLE invite_emails (
    sent_at INTEGER NOT NULL
) STRICT;
