-- A heartbeat can follow a cron schedule in a time zone ("30 2 * * *" in
-- Europe/London) instead of "every so many hours". NULL schedule = the wait.
ALTER TABLE heartbeats ADD COLUMN schedule TEXT;
ALTER TABLE heartbeats ADD COLUMN zone TEXT NOT NULL DEFAULT '';
