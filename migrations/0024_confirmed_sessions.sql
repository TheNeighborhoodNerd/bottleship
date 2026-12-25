-- Asking for the password again before major admin changes (2026-11-16,
-- issue #14). When this browser last confirmed its password; signing in
-- counts too (`created_at`). Empty until it first confirms.
ALTER TABLE sessions ADD COLUMN confirmed_at INTEGER;
