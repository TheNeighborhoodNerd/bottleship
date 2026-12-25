-- Migration 201. How the top bar's strip of pages and subdomains names its
-- items (2026-12-18: all three ways, as a setting the admin picks).
-- NULL: a letter and the name (the default). 'letter': only a first-letter
-- icon, the name on hover. 'name': only the name. src/theme/top_bar.rs reads it.
ALTER TABLE site_looks ADD COLUMN top_bar TEXT CHECK (top_bar IS NULL OR top_bar IN ('letter', 'name'));
