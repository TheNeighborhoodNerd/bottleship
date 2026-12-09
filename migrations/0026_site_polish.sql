-- Site polish (roadmap step 21): a logo, a description for each template
-- page, and a list of old addresses that now lead somewhere else.
--
-- The site description and the "page not found" page are plain settings
-- (rows of `settings`), so they need nothing here. All times are whole
-- seconds since 1970 (UTC).

-- The admin's logo: one picture, at most one row. `version` goes up with
-- every change, so browsers fetch the new picture (the address carries it).
-- Only PNG, JPEG, GIF and WebP, checked by their first bytes (never SVG,
-- which can hold scripts).
CREATE TABLE site_logo (
    id           INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    content_type TEXT NOT NULL
        CHECK (content_type IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp')),
    data         BLOB NOT NULL,
    version      INTEGER NOT NULL
) STRICT;

-- Written into the page's <meta name="description"> and link previews.
-- Empty means "use the site's description".
ALTER TABLE pages ADD COLUMN description TEXT NOT NULL DEFAULT '';

-- Old address -> new address. `site_id` NULL means Bottleship's own address;
-- otherwise one of the hosted websites. A redirect only answers where
-- nothing else does (see src/redirects.rs).
CREATE TABLE redirects (
    id        INTEGER PRIMARY KEY NOT NULL,
    site_id   INTEGER REFERENCES sites (id) ON DELETE CASCADE,
    from_path TEXT NOT NULL,
    to_target TEXT NOT NULL,
    permanent INTEGER NOT NULL CHECK (permanent IN (0, 1)),
    made_at   INTEGER NOT NULL
) STRICT;

-- One "from" per place. SQLite treats NULLs as different in UNIQUE, so Bottleship's
-- own address (NULL) is counted as 0 here.
CREATE UNIQUE INDEX redirects_one_from_per_place
    ON redirects (COALESCE(site_id, 0), from_path);
