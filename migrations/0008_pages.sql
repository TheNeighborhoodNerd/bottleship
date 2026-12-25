-- Template pages (roadmap step 10, f80) and the homepage settings (f81).
--
-- These are Bottleship's own pages, filled in by an admin from a template
-- (Homepage, Help, FAQ or blank) and drawn by Bottleship in the site's theme,
-- with every character escaped. They are not the uploaded websites of
-- `sites`, which live on addresses of their own and may run scripts.
--
-- All times are whole seconds since 1970 (UTC).

CREATE TABLE pages (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    -- The page's name in its web address (/p/help). Lower case letters,
    -- digits and hyphens only.
    slug TEXT NOT NULL UNIQUE,
    -- Plain text with a few simple marks (see content/body.rs).
    body TEXT NOT NULL,
    -- How it is laid out: 'plain', 'homepage', 'help' or 'faq'.
    layout TEXT NOT NULL DEFAULT 'plain'
        CHECK (layout IN ('plain', 'homepage', 'help', 'faq')),
    -- Order in the list, lowest first.
    position INTEGER NOT NULL,
    -- A draft is seen by admins only, whatever its rule says.
    draft INTEGER NOT NULL DEFAULT 0 CHECK (draft IN (0, 1)),
    -- Who may see it, in the same words as websites and dashboards.
    visibility TEXT NOT NULL DEFAULT 'admins'
        CHECK (visibility IN ('everyone', 'signed_in', 'groups', 'admins')),
    min_rank TEXT NOT NULL DEFAULT 'user'
        CHECK (min_rank IN ('user', 'power_user', 'super_user')),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX pages_by_position ON pages (position, id);

CREATE TABLE page_groups (
    page_id INTEGER NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    PRIMARY KEY (page_id, group_id)
) STRICT, WITHOUT ROWID;

-- Pictures uploaded to a page, named in its text as ![description](name).
-- Only PNG, JPEG, GIF and WebP, checked by their first bytes (never SVG,
-- which can hold scripts).
CREATE TABLE page_pictures (
    id INTEGER PRIMARY KEY,
    page_id INTEGER NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    content_type TEXT NOT NULL
        CHECK (content_type IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp')),
    data BLOB NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (page_id, name)
) STRICT;
