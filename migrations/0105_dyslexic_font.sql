-- Migration 105. OpenDyslexic joins the fonts a look may use
-- (2026-11-29: "we should add the dyslexic font as an option"), and Geist,
-- which the Look page offered but this list was never told about, so saving
-- it failed. SQLite can't change a CHECK in place, so the table is rebuilt
-- with every row kept.
CREATE TABLE site_looks_new (
    hub_site_id     INTEGER NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    id              INTEGER NOT NULL CHECK (id IN (1, 2)),
    theme           TEXT NOT NULL,
    accent          TEXT CHECK (accent IS NULL OR (
        length(accent) = 7 AND accent GLOB '#[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]')),
    font            TEXT CHECK (font IS NULL OR font IN
        ('system', 'atkinson', 'literata', 'nunito', 'geist', 'opendyslexic', 'own')),
    corners         TEXT CHECK (corners IS NULL OR corners IN ('square', 'small', 'round')),
    background      BLOB,
    background_type TEXT
        CHECK (background_type IS NULL OR background_type IN ('image/png', 'image/jpeg', 'image/webp')),
    version         INTEGER NOT NULL,
    colour_set      TEXT
        CHECK (colour_set IS NULL OR (length(colour_set) BETWEEN 1 AND 24
               AND colour_set NOT GLOB '*[^a-z-]*')),
    icons           TEXT CHECK (icons IS NULL OR icons IN ('one')),
    PRIMARY KEY (hub_site_id, id)
) STRICT;
INSERT INTO site_looks_new
    (hub_site_id, id, theme, accent, font, corners, background, background_type, version, colour_set, icons)
SELECT hub_site_id, id, theme, accent, font, corners, background, background_type, version, colour_set, icons
FROM site_looks;
DROP TABLE site_looks;
ALTER TABLE site_looks_new RENAME TO site_looks;
