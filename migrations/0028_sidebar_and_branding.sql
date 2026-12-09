-- The Organizr-style layout (roadmap step 24, s47): the sidebar, each
-- person's light/dark and fold choices, and Branding (icons).
--
-- The tagline and the "download app icons" switch are rows in `settings`,
-- so they need nothing here.

-- ----- each person's view choices -----------------------------------------

ALTER TABLE accounts ADD COLUMN view_mode TEXT NOT NULL DEFAULT 'auto'
    CHECK (view_mode IN ('auto', 'light', 'dark'));
ALTER TABLE accounts ADD COLUMN sidebar_folded INTEGER NOT NULL DEFAULT 0
    CHECK (sidebar_folded IN (0, 1));

-- ----- the sidebar --------------------------------------------------------

-- One row for each item an admin has arranged. Home and Dashboards are
-- fixed and have no row. An item with no row yet shows at the end with its
-- own name and the standard icon, so nothing has to be written for it to
-- appear; the Sidebar page writes the rows when an admin first arranges them.
CREATE TABLE sidebar_items (
    id       INTEGER PRIMARY KEY,
    kind     TEXT NOT NULL CHECK (kind IN ('page', 'site', 'app', 'dashboard', 'link')),
    -- The page, site, app or dashboard number; NULL for a 'link'.
    target   INTEGER,
    -- Only for a 'link': an http or https address (checked when saved).
    url      TEXT,
    -- Only what an admin typed. NULL means "use the item's own name as it is
    -- now", so a rename shows at once and nothing old is ever copied.
    label    TEXT CHECK (label IS NULL OR length(label) BETWEEN 1 AND 24),
    -- 'ui:<name>', 'selfhst:<slug>' or 'upload:<id>'; NULL for the standard icon.
    icon     TEXT,
    position INTEGER NOT NULL,
    shown    INTEGER NOT NULL DEFAULT 1 CHECK (shown IN (0, 1)),
    -- Who sees a 'link' (as for pages and apps; never "everyone", since a
    -- visitor sees no sidebar). Ignored for the other kinds, whose own
    -- access decides. A new link starts for admins only.
    visibility TEXT NOT NULL DEFAULT 'admins'
        CHECK (visibility IN ('signed_in', 'groups', 'admins')),
    min_rank   TEXT NOT NULL DEFAULT 'user'
        CHECK (min_rank IN ('user', 'power_user', 'super_user'))
) STRICT;

CREATE TABLE sidebar_item_groups (
    item_id  INTEGER NOT NULL REFERENCES sidebar_items (id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    PRIMARY KEY (item_id, group_id)
) STRICT;

-- SQLite hands out the number of a deleted page, website or app again, so a
-- row left behind would put its old label, icon and hidden switch on
-- whatever is made next. Deleting the thing deletes its row.
CREATE TRIGGER sidebar_items_page_gone AFTER DELETE ON pages
BEGIN
    DELETE FROM sidebar_items WHERE kind = 'page' AND target = OLD.id;
END;
CREATE TRIGGER sidebar_items_site_gone AFTER DELETE ON sites
BEGIN
    DELETE FROM sidebar_items WHERE kind = 'site' AND target = OLD.id;
END;
CREATE TRIGGER sidebar_items_app_gone AFTER DELETE ON apps
BEGIN
    DELETE FROM sidebar_items WHERE kind = 'app' AND target = OLD.id;
END;

CREATE UNIQUE INDEX sidebar_items_target ON sidebar_items (kind, target)
    WHERE target IS NOT NULL;

-- ----- Branding -----------------------------------------------------------

-- The square icon: the browser tab, the top bar and the home screen.
CREATE TABLE site_icon (
    id           INTEGER PRIMARY KEY CHECK (id = 1),
    content_type TEXT NOT NULL,
    data         BLOB NOT NULL,
    version      INTEGER NOT NULL
) STRICT;

-- Pictures for sidebar items: app icons downloaded from selfh.st when an
-- admin picked them, and pictures an admin uploaded. Never SVG.
CREATE TABLE icons (
    id           INTEGER PRIMARY KEY,
    source       TEXT NOT NULL CHECK (source IN ('selfhst', 'upload')),
    -- The selfh.st name (lowercase letters, digits and hyphens); NULL for an upload.
    slug         TEXT,
    content_type TEXT NOT NULL,
    data         BLOB NOT NULL,
    added_at     INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX icons_slug ON icons (slug) WHERE source = 'selfhst';
