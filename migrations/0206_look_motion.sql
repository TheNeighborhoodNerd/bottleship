-- Migration 206. How pages move, as the owner picked it (#547).
-- NULL: the theme's own. src/theme/manifest.rs (`Motion`) knows the words.
ALTER TABLE site_looks ADD COLUMN motion TEXT CHECK (
    motion IS NULL OR (length(motion) BETWEEN 3 AND 16 AND motion NOT GLOB '*[^a-z]*')
);
