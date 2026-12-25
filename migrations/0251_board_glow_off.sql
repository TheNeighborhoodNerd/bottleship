-- Default's glow around a dashboard's widgets, each in its own colour, is on
-- unless the board's owner turns it off.
ALTER TABLE dashboards ADD COLUMN glow_off INTEGER NOT NULL DEFAULT 0 CHECK (glow_off IN (0, 1));
