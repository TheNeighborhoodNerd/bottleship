-- Heartbeats can be paused and edited (Status, 0.0.5).
-- `paused`: no alert comes while it is 1, and pings are still logged.
-- `resumed_at`: when it was last resumed. A resumed heartbeat is counted
-- from then, not from its last ping, so it is not late the moment it is back.
ALTER TABLE heartbeats ADD COLUMN paused INTEGER NOT NULL DEFAULT 0 CHECK (paused IN (0, 1));
ALTER TABLE heartbeats ADD COLUMN resumed_at INTEGER;
