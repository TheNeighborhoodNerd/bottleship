-- No homepage (2026-11-13): a public homepage is a sign-in screen with
-- extra steps. Signed-out visitors go to sign in; signed-in people go to
-- their rank's landing dashboard, or the list of dashboards.
--
-- The old homepage choice is dropped. A rank that landed on the homepage
-- lands on the dashboards list. Pages laid out as a homepage become plain
-- pages (their words stay; only the big first line and cards go).
DELETE FROM settings WHERE key = 'homepage';
UPDATE settings SET value = ''
    WHERE key IN ('landing_admins', 'landing_super_users', 'landing_power_users', 'landing_users')
      AND value NOT LIKE 'dashboard:%';
UPDATE pages SET layout = 'plain' WHERE layout = 'homepage';

-- The message on the sign-in screen, written by an admin (plain text in
-- the same simple format as pages). Empty: none.
INSERT OR IGNORE INTO settings (key, value) VALUES ('sign_in_message', '');
