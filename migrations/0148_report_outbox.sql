-- Reports by email (#518 task 4). A message is queued in the same moment as
-- the report or answer, so if mail is down nothing is lost: it is tried
-- again, and dropped after a day. Who gets it is decided when it is queued.
CREATE TABLE report_outbox (
    id         INTEGER PRIMARY KEY,
    report_id  INTEGER NOT NULL REFERENCES reports (id) ON DELETE CASCADE,
    what       TEXT NOT NULL CHECK (what IN ('new', 'member_answered', 'admin_answered', 'finished')),
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    tries      INTEGER NOT NULL DEFAULT 0,
    next_at    INTEGER NOT NULL,
    -- 1 once it was dropped after a day of failing.
    gave_up    INTEGER NOT NULL DEFAULT 0 CHECK (gave_up IN (0, 1))
) STRICT;
CREATE INDEX report_outbox_due ON report_outbox (gave_up, next_at);

-- A member's own tick: "email me about my reports". Off until they choose.
CREATE TABLE report_member_email (
    account_id INTEGER PRIMARY KEY NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    wanted     INTEGER NOT NULL CHECK (wanted IN (0, 1))
) STRICT;
