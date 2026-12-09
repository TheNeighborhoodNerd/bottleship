-- Running the site (roadmap step 22: f15, f16, f17, f05).
--
-- Built as 0026 beside step 21's branch, which also used 0026; renumbered
-- to 0027 when main was merged in.
--
-- All times are whole seconds since 1970 (UTC).

-- ----- announcement banners (f15) -----------------------------------------

CREATE TABLE announcements (
    id         INTEGER PRIMARY KEY,
    -- Plain text, up to 300 characters, tidied before it is saved.
    message    TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('information', 'warning')),
    -- Who sees it; 'groups' uses announcement_groups.
    visibility TEXT NOT NULL CHECK (visibility IN ('everyone', 'signed_in', 'groups')),
    starts_at  INTEGER NOT NULL,
    ends_at    INTEGER NOT NULL,
    made_by    INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    made_at    INTEGER NOT NULL,
    -- When an admin ended it before ends_at.
    ended_at   INTEGER
) STRICT;

CREATE TABLE announcement_groups (
    announcement_id INTEGER NOT NULL REFERENCES announcements (id) ON DELETE CASCADE,
    group_id        INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    PRIMARY KEY (announcement_id, group_id)
) STRICT, WITHOUT ROWID;

-- ----- maintenance (f16) --------------------------------------------------

-- One row for each place that is in maintenance. `place` is 'site' (all of
-- Bottleship, its websites and its apps), 'website:<id>' or 'app:<id>'. A row
-- means "in maintenance"; deleting it switches it off.
CREATE TABLE maintenance (
    place       TEXT PRIMARY KEY NOT NULL,
    message     TEXT NOT NULL DEFAULT '',
    -- When it is expected to end, if the admin said. Only shown.
    until       INTEGER,
    switched_by INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    switched_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- ----- private visitor counts (f17) ---------------------------------------

-- Daily totals only. No address, browser, account or fingerprint is ever
-- stored here (the fingerprints live in memory for the day, with a salt that
-- is never written down).
CREATE TABLE visits_daily (
    -- The day in Bottleship's time zone: 2026-11-16.
    day       TEXT NOT NULL,
    -- 'bottleship', 'site:<address>' or 'app:<address>'.
    place     TEXT NOT NULL,
    path      TEXT NOT NULL,
    views     INTEGER NOT NULL DEFAULT 0,
    signed_in INTEGER NOT NULL DEFAULT 0,
    others    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, place, path)
) STRICT, WITHOUT ROWID;
