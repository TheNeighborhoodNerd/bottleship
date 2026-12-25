-- Migration 229. A sound for new alerts, each person's own choice, off until
-- they turn it on (#587).
ALTER TABLE accounts ADD COLUMN alert_sound INTEGER NOT NULL DEFAULT 0
    CHECK (alert_sound IN (0, 1));
