-- Updates of Ghostship itself, asked for with "Update Ghostship". The host is
-- away in the middle of its own update, so how it stands is kept here: a page
-- opened late, or after Bottleship itself was restarted, says what is true.
-- Holds no code, key or anything else secret; rows go after a month.
CREATE TABLE ghostship_updates (
    -- Names this one update to the host, which gives it back with the outcome.
    -- Picked at random: a restored backup must not use a number again.
    id INTEGER PRIMARY KEY NOT NULL CHECK (id > 0),
    -- One press of the button; several hosts share it, in the order of `place`.
    run TEXT NOT NULL CHECK (length(run) BETWEEN 1 AND 64),
    place INTEGER NOT NULL,
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    asked_by INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    made_at INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('waiting', 'going', 'ended', 'not_started')),
    -- When the host was asked, was last on the line, and when it was over.
    asked_at INTEGER,
    heard_at INTEGER,
    ended_at INTEGER,
    -- How it ended, and why a host refused, as words.
    outcome TEXT CHECK (outcome IS NULL OR length(outcome) <= 40),
    refused TEXT CHECK (refused IS NULL OR length(refused) <= 40),
    version_before TEXT CHECK (version_before IS NULL OR length(version_before) <= 64),
    version_after TEXT CHECK (version_after IS NULL OR length(version_after) <= 64),
    -- How the host runs Ghostship, for the commands shown if it stays away.
    runs_as TEXT NOT NULL DEFAULT '' CHECK (length(runs_as) <= 40),
    unit TEXT CHECK (unit IS NULL OR length(unit) <= 128),
    auto_update INTEGER NOT NULL DEFAULT 0 CHECK (auto_update IN (0, 1)),
    UNIQUE (run, place)
) STRICT;

-- One at a time for each host, however often the button is pressed.
CREATE UNIQUE INDEX ghostship_updates_one_open ON ghostship_updates (machine_id)
    WHERE state IN ('waiting', 'going');
CREATE INDEX ghostship_updates_by_machine ON ghostship_updates (machine_id, made_at);
