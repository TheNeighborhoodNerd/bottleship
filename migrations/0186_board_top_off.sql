-- Default's summary at the top of a dashboard (how its apps are, and which
-- were down in the last 24 hours) is on unless the board's owner turns it off.
ALTER TABLE dashboards ADD COLUMN top_off INTEGER NOT NULL DEFAULT 0 CHECK (top_off IN (0, 1));
