-- The check history's index holds the result too, so the Status page reads a
-- day of results for every check from the index alone (0.0.4: with 200 checks
-- the page took seconds).
DROP INDEX uptime_checks_by_address;
CREATE INDEX uptime_checks_by_address ON uptime_checks (address, at, up, ms);
