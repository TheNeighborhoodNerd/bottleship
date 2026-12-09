-- Migration 98. Uptime like Uptime Kuma, part U2 (dissection K§2.1, K§3.1, K§3.2): each
-- monitor's own timing and rules. The defaults are what Bottleship did:
-- every minute, one retry (down at the second miss), the 10-second wait,
-- Bottleship's own status rule (accepted empty), not upside down.
ALTER TABLE monitors ADD COLUMN every_minutes INTEGER NOT NULL DEFAULT 1
    CHECK (every_minutes BETWEEN 1 AND 1440);
ALTER TABLE monitors ADD COLUMN retries INTEGER NOT NULL DEFAULT 1
    CHECK (retries BETWEEN 0 AND 10);
ALTER TABLE monitors ADD COLUMN upside_down INTEGER NOT NULL DEFAULT 0
    CHECK (upside_down IN (0, 1));
ALTER TABLE monitors ADD COLUMN accepted TEXT NOT NULL DEFAULT ''
    CHECK (length(accepted) <= 200);
ALTER TABLE monitors ADD COLUMN timeout_seconds INTEGER NOT NULL DEFAULT 0
    CHECK (timeout_seconds BETWEEN 0 AND 48);
