-- What an alert is about, for matching a problem with its end (Activity,
-- Alerts, 2026-12-24): 'app:<address>', 'host:<id>/<kind>/<what>' or
-- 'rule:<id>'. Never shown. Empty for older alerts and kinds without one.
ALTER TABLE notifications ADD COLUMN thing TEXT;
