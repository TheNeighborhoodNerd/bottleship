-- Each person's own notifications (#323): alerts for admins, "your access
-- ends" for members. Plain text, capped here as well as in Rust. `read_at`
-- is empty until the person has seen it.
CREATE TABLE notifications (
    id         INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (length(CAST(kind AS BLOB)) BETWEEN 1 AND 40),
    title      TEXT NOT NULL CHECK (length(title) <= 200),
    body       TEXT NOT NULL CHECK (length(body) <= 2000),
    created_at INTEGER NOT NULL,
    read_at    INTEGER
) STRICT;
CREATE INDEX notifications_by_person ON notifications (account_id, created_at);
