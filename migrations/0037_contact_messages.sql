-- Contact forms (step 33, s21, f33): messages people send from a page's
-- `{{contact form}}`. The sender's internet address is never stored with a
-- message; `contact_counts` keeps only the counted address (an IPv6 /64)
-- and the time, for the per-address limit, and is cleared after a day.
CREATE TABLE contact_messages (
    id          INTEGER PRIMARY KEY,
    page_id     INTEGER REFERENCES pages (id) ON DELETE SET NULL,
    -- The page's title when the message came, kept if the page goes.
    page_title  TEXT NOT NULL,
    name        TEXT NOT NULL DEFAULT '',
    reply_to    TEXT NOT NULL DEFAULT '',
    body        TEXT NOT NULL,
    spam        INTEGER NOT NULL DEFAULT 0 CHECK (spam IN (0, 1)),
    read        INTEGER NOT NULL DEFAULT 0 CHECK (read IN (0, 1)),
    -- Emailed to the admins (at most ten an hour are).
    emailed     INTEGER NOT NULL DEFAULT 0 CHECK (emailed IN (0, 1)),
    received_at INTEGER NOT NULL
) STRICT;

CREATE INDEX contact_messages_newest ON contact_messages (received_at);

CREATE TABLE contact_counts (
    subject TEXT NOT NULL,
    at      INTEGER NOT NULL
) STRICT;

CREATE INDEX contact_counts_by_subject ON contact_counts (subject, at);
