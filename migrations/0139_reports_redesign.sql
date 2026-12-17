-- Reports as a conversation (#518, part 1): more states, an owner, an urgent
-- mark, the app a report is about, team notes, and who wrote each entry.
-- Numbers are never reused (AUTOINCREMENT), so an old alert or issue link
-- can't open a stranger's report. Both tables are rebuilt without dropping
-- `reports` first: its replies would go with it (they reference it).

CREATE TABLE reports_new (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id  INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('problem', 'request', 'question')),
    title       TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 120),
    body        TEXT NOT NULL CHECK (length(body) <= 4000),
    page        TEXT NOT NULL CHECK (length(page) <= 300),
    version     TEXT NOT NULL CHECK (length(version) <= 40),
    -- The app it is about, as the member chose it; empty for something else.
    app         TEXT NOT NULL DEFAULT '' CHECK (length(app) <= 120),
    status      TEXT NOT NULL DEFAULT 'new'
                CHECK (status IN ('new', 'open', 'waiting', 'done', 'declined')),
    -- The admin handling it. Never a member.
    assigned_to INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    urgent      INTEGER NOT NULL DEFAULT 0 CHECK (urgent IN (0, 1)),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    -- When it became done or declined; for "delete finished reports after".
    finished_at INTEGER
) STRICT;

INSERT INTO reports_new (id, account_id, kind, title, body, page, version, app, status,
                         assigned_to, urgent, created_at, updated_at, finished_at)
SELECT id, account_id, kind, title, body, page, version, '',
       CASE status WHEN 'seen' THEN 'open' ELSE status END,
       NULL, 0, created_at, updated_at,
       CASE status WHEN 'done' THEN updated_at END
FROM reports;

CREATE TABLE report_replies_new (
    id          INTEGER PRIMARY KEY,
    report_id   INTEGER NOT NULL REFERENCES reports_new (id) ON DELETE CASCADE,
    account_id  INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    -- 'reply' is seen by the member; 'note' is the team's own.
    entry       TEXT NOT NULL DEFAULT 'reply' CHECK (entry IN ('reply', 'note')),
    -- Who wrote it: the member who sent the report, or an admin.
    side        TEXT NOT NULL DEFAULT 'admin' CHECK (side IN ('member', 'admin')),
    body        TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 2000),
    created_at  INTEGER NOT NULL
) STRICT;

INSERT INTO report_replies_new (id, report_id, account_id, entry, side, body, created_at)
SELECT id, report_id, account_id, 'reply', 'admin', body, created_at FROM report_replies;

DROP TABLE report_replies;
DROP TABLE reports;
ALTER TABLE reports_new RENAME TO reports;
ALTER TABLE report_replies_new RENAME TO report_replies;

CREATE INDEX reports_by_person ON reports (account_id, created_at);
CREATE INDEX reports_by_status ON reports (status, urgent, updated_at);
CREATE INDEX report_replies_by_report ON report_replies (report_id, created_at);
CREATE INDEX report_replies_by_member ON report_replies (account_id, created_at) WHERE side = 'member';

-- An alert can link to the page it is about (a report).
ALTER TABLE notifications ADD COLUMN link TEXT NOT NULL DEFAULT '' CHECK (length(link) <= 300);
