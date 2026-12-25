-- A theme package's pictures, drawn again like a theme template's (0.0.6):
-- the dark side's own, which was left out until now, and each picture's
-- darkest and brightest colour, as twelve hex digits, for the dimming that
-- keeps words readable. NULL shades: added before this, shown as it was.
ALTER TABLE theme_packages ADD COLUMN background_shades TEXT
    CHECK (background_shades IS NULL OR length(background_shades) = 12);
ALTER TABLE theme_packages ADD COLUMN background_dark BLOB;
ALTER TABLE theme_packages ADD COLUMN background_dark_shades TEXT
    CHECK ((background_dark_shades IS NULL) = (background_dark IS NULL)
           AND (background_dark_shades IS NULL OR length(background_dark_shades) = 12));
