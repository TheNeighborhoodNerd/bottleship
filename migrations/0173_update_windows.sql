-- Containers C2 task 14: a weekly update window per machine, and the
-- updates waiting for it. Times are in the site's time zone.
CREATE TABLE update_windows (
    machine_id TEXT PRIMARY KEY REFERENCES machines (id) ON DELETE CASCADE,
    -- Bit 0 is Monday.
    days INTEGER NOT NULL CHECK (days BETWEEN 1 AND 127),
    start_minute INTEGER NOT NULL CHECK (start_minute BETWEEN 0 AND 1439),
    hours INTEGER NOT NULL CHECK (hours BETWEEN 1 AND 12)
) STRICT;

CREATE TABLE queued_updates (
    id INTEGER PRIMARY KEY,
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    container TEXT NOT NULL CHECK (length(container) <= 128),
    queued_by INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    queued_at INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('waiting', 'running', 'done', 'refused', 'cancelled')),
    finished_at INTEGER,
    outcome TEXT CHECK (outcome IS NULL OR length(outcome) <= 300),
    missed INTEGER NOT NULL DEFAULT 0 CHECK (missed IN (0, 1))
) STRICT;

CREATE UNIQUE INDEX queued_updates_one_open ON queued_updates (machine_id, container)
    WHERE state IN ('waiting', 'running');
