-- Migration 104. What each source says a device is doing now (Network plan,
-- part 2): Wi-Fi name, switch port, uptime, rates now, experience, and for
-- gear its model, firmware, clients and the internet. JSON, the newest report
-- only: it is overwritten on every look, so it is never a history.
ALTER TABLE network_seen ADD COLUMN now TEXT CHECK (now IS NULL OR length(now) <= 1000);
