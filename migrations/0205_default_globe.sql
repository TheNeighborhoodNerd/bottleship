-- Migration 205. Default's globe at the top of a page (2026-12-19).
-- NULL: the defaults. Otherwise nine parts, as
-- `on,lines,horizon,theme,100,100,on,100,off`; src/theme/globe.rs reads it and
-- takes nothing else.
ALTER TABLE site_looks ADD COLUMN globe TEXT CHECK (
    globe IS NULL OR (length(globe) BETWEEN 20 AND 64 AND globe NOT GLOB '*[^0-9a-z,#]*')
);
