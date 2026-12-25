-- Themes an admin makes in the browser (0.0.5, stage 1). Up to 10 a site,
-- counted when one is added. `manifest` is a checked theme.json; pictures
-- were decoded and drawn again as JPEG, so they hold no hidden details.
-- `*_shades` are a picture's darkest and brightest colour, as twelve hex
-- digits: how far it must be dimmed for words is worked out from them.
CREATE TABLE theme_templates (
    hub_site_id    INTEGER NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    key            TEXT NOT NULL CHECK (length(key) = 16 AND key GLOB 'tpl-*'
                       AND substr(key, 5) NOT GLOB '*[^0-9a-f]*'),
    manifest       TEXT NOT NULL,
    light_picture  BLOB,
    light_shades   TEXT CHECK ((light_shades IS NULL) = (light_picture IS NULL)
                       AND (light_shades IS NULL OR length(light_shades) = 12)),
    dark_picture   BLOB,
    dark_shades    TEXT CHECK ((dark_shades IS NULL) = (dark_picture IS NULL)
                       AND (dark_shades IS NULL OR length(dark_shades) = 12)),
    -- Pictures also behind the pages of people who are signed in.
    behind_pages   INTEGER NOT NULL DEFAULT 0 CHECK (behind_pages IN (0, 1)),
    -- In percent; a picture that needs more to stay readable gets more.
    dimming        INTEGER NOT NULL DEFAULT 0 CHECK (dimming BETWEEN 0 AND 95),
    -- Goes up with every change: the pictures' addresses carry it.
    version        INTEGER NOT NULL DEFAULT 1,
    created_at     INTEGER NOT NULL,
    PRIMARY KEY (hub_site_id, key)
) STRICT;
