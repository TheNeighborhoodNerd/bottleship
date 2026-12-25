-- Quiet hours (2026-12-23): one time, on chosen days, in which alerts aren't
-- sent to phone, email or chat. The bell and Activity, Alerts keep them all.
CREATE TABLE quiet_hours (
    id           INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    is_on        INTEGER NOT NULL CHECK (is_on IN (0, 1)),
    -- The days they start on. Bit 0 is Monday, bit 6 is Sunday.
    weekdays     INTEGER NOT NULL CHECK (weekdays BETWEEN 1 AND 127),
    -- Clock times in the site's time zone. An end at or before the start is
    -- the next day's.
    start_minute INTEGER NOT NULL CHECK (start_minute BETWEEN 0 AND 1439),
    end_minute   INTEGER NOT NULL CHECK (end_minute BETWEEN 0 AND 1439),
    -- 1: urgent alerts are sent anyway.
    urgent       INTEGER NOT NULL CHECK (urgent IN (0, 1)),
    CHECK (start_minute <> end_minute)
) STRICT;

-- What was held back, as it happened, so a restart loses nothing and what
-- happened in a quiet time can be told afterwards.
CREATE TABLE held_alerts (
    id      INTEGER PRIMARY KEY NOT NULL,
    kind    TEXT NOT NULL CHECK (length(CAST(kind AS BLOB)) BETWEEN 1 AND 40),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    address TEXT,
    at      INTEGER NOT NULL
) STRICT;
CREATE INDEX held_alerts_by_time ON held_alerts (at);

-- 1: this alert was held back by quiet hours.
ALTER TABLE notifications ADD COLUMN held INTEGER NOT NULL DEFAULT 0 CHECK (held IN (0, 1));

-- 1: a host offline or a failing drive, which quiet hours can let through.
ALTER TABLE event_outbox ADD COLUMN urgent INTEGER NOT NULL DEFAULT 0 CHECK (urgent IN (0, 1));
