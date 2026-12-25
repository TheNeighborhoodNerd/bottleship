-- What each person was told and said OK to (job 8). One row for each account:
-- the items of the notice it covered, and when. A later notice that keeps more
-- (or keeps it longer, or shows it to more people) is not covered, and the
-- person is asked again; one that keeps less is covered and asks nothing.
CREATE TABLE privacy_acks (
    account_id INTEGER PRIMARY KEY NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    items      TEXT NOT NULL CHECK (length(items) <= 4000),
    at         INTEGER NOT NULL
) STRICT;
