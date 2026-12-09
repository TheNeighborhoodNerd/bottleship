-- Migration 103. The Default theme's icons on many colours or one
-- (2026-11-29: "the multicolor option should be an option... able to be
-- changed to a single color like the rest of the themes"). NULL: many.
ALTER TABLE site_looks ADD COLUMN icons TEXT CHECK (icons IS NULL OR icons IN ('one'));
