-- Migration 103. The Default theme's icons on many colours or one
-- (2026-11-29). NULL: many.
ALTER TABLE site_looks ADD COLUMN icons TEXT CHECK (icons IS NULL OR icons IN ('one'));
