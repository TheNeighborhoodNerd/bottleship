-- What's new after an update (#491).
-- The last version whose notes this person saw. NULL: none yet (they see
-- the running version's notes once).
ALTER TABLE accounts ADD COLUMN whats_new_seen TEXT;
-- 1: this person switched the window off on their account page.
ALTER TABLE accounts ADD COLUMN whats_new_off INTEGER NOT NULL DEFAULT 0
    CHECK (whats_new_off IN (0, 1));
-- Everyone who was here before this update has seen up to 0.0.2.
UPDATE accounts SET whats_new_seen = '0.0.2';
