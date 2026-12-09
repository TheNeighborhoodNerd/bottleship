-- The theme system (roadmap step 24): the owner's look, uploaded theme
-- packages, and three personal accessibility switches. All times are whole
-- seconds since 1970 (UTC).

-- Uploaded theme packages. `manifest` is the checked theme.json; the files
-- were checked by their first bytes before they were stored (never SVG).
CREATE TABLE theme_packages (
    key             TEXT PRIMARY KEY NOT NULL CHECK (length(key) BETWEEN 1 AND 32),
    manifest        TEXT NOT NULL,
    preview         BLOB,
    preview_type    TEXT CHECK (preview_type IS NULL OR preview_type IN ('image/png', 'image/webp')),
    font            BLOB,
    background      BLOB,
    background_type TEXT
        CHECK (background_type IS NULL OR background_type IN ('image/png', 'image/jpeg', 'image/webp')),
    installed_at    INTEGER NOT NULL
) STRICT;

-- The owner's choices on top of a theme. Row 1 is live, row 2 is the draft
-- being previewed. Nothing here is free text: `accent` is exactly #rrggbb
-- (lower case), the rest are one of a fixed list. NULL means "the theme's own".
CREATE TABLE site_looks (
    id              INTEGER PRIMARY KEY NOT NULL CHECK (id IN (1, 2)),
    theme           TEXT NOT NULL,
    accent          TEXT CHECK (accent IS NULL OR (
        length(accent) = 7 AND accent GLOB '#[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]')),
    font            TEXT CHECK (font IS NULL OR font IN ('system', 'atkinson', 'literata', 'nunito', 'own')),
    corners         TEXT CHECK (corners IS NULL OR corners IN ('square', 'small', 'round')),
    background      BLOB,
    background_type TEXT
        CHECK (background_type IS NULL OR background_type IN ('image/png', 'image/jpeg', 'image/webp')),
    -- Goes up with every change to the live look, so browsers fetch the new
    -- stylesheet (its address carries it).
    version         INTEGER NOT NULL
) STRICT;

-- Each person's own switches (f90). They change nothing for anyone else.
ALTER TABLE accounts ADD COLUMN high_contrast INTEGER NOT NULL DEFAULT 0 CHECK (high_contrast IN (0, 1));
ALTER TABLE accounts ADD COLUMN larger_text   INTEGER NOT NULL DEFAULT 0 CHECK (larger_text IN (0, 1));
ALTER TABLE accounts ADD COLUMN less_motion   INTEGER NOT NULL DEFAULT 0 CHECK (less_motion IN (0, 1));

-- The old `theme` setting moves into the live look. High contrast is now a
-- personal switch, so a site set to it goes back to Standard; so does an
-- unknown or empty value.
INSERT INTO site_looks (id, theme, version)
    VALUES (1, COALESCE(
        (SELECT value FROM settings WHERE key = 'theme' AND value IN ('paper', 'midnight')),
        'standard'), 1);
DELETE FROM settings WHERE key = 'theme';
