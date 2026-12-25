-- 0: held back by quiet hours and not yet in the one message sent when they
-- end (2026-12-23). Those from before that message existed aren't told.
ALTER TABLE held_alerts ADD COLUMN told INTEGER NOT NULL DEFAULT 1 CHECK (told IN (0, 1));
