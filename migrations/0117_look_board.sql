-- Migration 117. How strongly each layer of Cyberpunk's circuit board shows
-- (2026-12-03: "these should be the default values, but all of these
-- options should be included in the theme's settings"). NULL: the defaults,
-- the Neighborhood Nerd site's own board. Otherwise five parts, as
-- `14,16,lines,75,35`; src/theme/board.rs reads it and takes nothing else.
ALTER TABLE site_looks ADD COLUMN board TEXT CHECK (
    board IS NULL OR (length(board) BETWEEN 9 AND 24 AND board NOT GLOB '*[^0-9a-z,]*')
);
