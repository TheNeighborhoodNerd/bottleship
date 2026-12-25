-- Join pages (Stage 5, Invites): steps shown before joining as well as after,
-- a step the Next button waits for, and sets of steps an invite can use.
--
-- `phase` is `before` (shown on the join page, ahead of the name and password)
-- or `after` (the guide a member sees once they have joined). `must_click`:
-- the Next button waits until the step's own button was used (a reminder in the
-- browser, not a lock). A step with no `set_id` is for every invite; one with a
-- set is for the invites that chose that set.
CREATE TABLE join_sets (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
) STRICT;

ALTER TABLE welcome_steps
    ADD COLUMN phase TEXT NOT NULL DEFAULT 'after' CHECK (phase IN ('before', 'after'));
ALTER TABLE welcome_steps
    ADD COLUMN must_click INTEGER NOT NULL DEFAULT 0 CHECK (must_click IN (0, 1));
ALTER TABLE welcome_steps
    ADD COLUMN set_id INTEGER REFERENCES join_sets (id) ON DELETE CASCADE;

ALTER TABLE invites
    ADD COLUMN set_id INTEGER REFERENCES join_sets (id) ON DELETE SET NULL;
