-- Step s64 (f157-f160): dashboards become Homarr-style boards.
--
-- The tables keep their names and ids (`dashboards` are boards, `tiles` are
-- items), so widget results, sealed keys, number history and icons, all kept
-- by tile id, carry on unchanged. What is new:
--
-- - each board has its own settings (titles, pictures, colours, custom CSS);
-- - layouts: one per screen size (one Mobile from 0 px, one Base, any custom);
-- - sections: tabs (up to five) and containers inside them;
-- - places: where each item and container sits in each layout, in cells;
-- - apps shared by every board, with a status from a plain check.
--
-- The places of existing tiles are made by Rust code that runs in the same
-- transaction right after this file (db.rs, `boards::convert_dashboards`),
-- because "the first free cell" is not something SQL does well.
--
-- Foreign keys are off while migrations run and checked before each is saved
-- (db.rs). All times are whole seconds since 1970 (UTC).

-- Board settings. NULL means "as the site's theme has it".
ALTER TABLE dashboards ADD COLUMN slug TEXT
    CHECK (slug IS NULL OR (length(slug) BETWEEN 1 AND 60 AND slug NOT GLOB '*[^a-z0-9-]*'));
ALTER TABLE dashboards ADD COLUMN page_title TEXT CHECK (page_title IS NULL OR length(page_title) <= 240);
ALTER TABLE dashboards ADD COLUMN meta_title TEXT CHECK (meta_title IS NULL OR length(meta_title) <= 240);
-- Icons are kept icons (`selfhst/<name>` or `upload/<n>`), as tiles' are.
ALTER TABLE dashboards ADD COLUMN logo_icon TEXT CHECK (logo_icon IS NULL OR length(logo_icon) <= 80);
ALTER TABLE dashboards ADD COLUMN favicon_icon TEXT CHECK (favicon_icon IS NULL OR length(favicon_icon) <= 80);
ALTER TABLE dashboards ADD COLUMN background_icon TEXT
    CHECK (background_icon IS NULL OR length(background_icon) <= 80);
ALTER TABLE dashboards ADD COLUMN background_attachment TEXT NOT NULL DEFAULT 'fixed'
    CHECK (background_attachment IN ('fixed', 'scroll'));
ALTER TABLE dashboards ADD COLUMN background_repeat TEXT NOT NULL DEFAULT 'no-repeat'
    CHECK (background_repeat IN ('repeat', 'repeat-x', 'repeat-y', 'no-repeat'));
ALTER TABLE dashboards ADD COLUMN background_size TEXT NOT NULL DEFAULT 'cover'
    CHECK (background_size IN ('cover', 'contain'));
ALTER TABLE dashboards ADD COLUMN primary_color TEXT
    CHECK (primary_color IS NULL OR (length(primary_color) = 7 AND primary_color GLOB '#[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]'));
ALTER TABLE dashboards ADD COLUMN secondary_color TEXT
    CHECK (secondary_color IS NULL OR (length(secondary_color) = 7 AND secondary_color GLOB '#[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]'));
ALTER TABLE dashboards ADD COLUMN icon_color TEXT
    CHECK (icon_color IS NULL OR (length(icon_color) = 7 AND icon_color GLOB '#[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]'));
-- How solid the cards are, in percent.
ALTER TABLE dashboards ADD COLUMN opacity INTEGER NOT NULL DEFAULT 100 CHECK (opacity BETWEEN 0 AND 100);
ALTER TABLE dashboards ADD COLUMN item_radius TEXT
    CHECK (item_radius IS NULL OR item_radius IN ('xs', 'sm', 'md', 'lg', 'xl'));
-- Its size and that it is text (no NUL bytes) are checked before it is saved;
-- it is served as the board's own stylesheet, on this board's page only.
ALTER TABLE dashboards ADD COLUMN custom_css TEXT NOT NULL DEFAULT '' CHECK (length(custom_css) <= 16384);
-- No status dots on this board's apps.
ALTER TABLE dashboards ADD COLUMN status_off INTEGER NOT NULL DEFAULT 0 CHECK (status_off IN (0, 1));
-- Whether iFrame items may be shown on this board (off until an admin turns it on).
ALTER TABLE dashboards ADD COLUMN frames_on INTEGER NOT NULL DEFAULT 0 CHECK (frames_on IN (0, 1));
-- Goes up by one on every change, so a board's stylesheet can be cached.
ALTER TABLE dashboards ADD COLUMN changes INTEGER NOT NULL DEFAULT 0;
-- Unique within a site (step 48b gave each dashboard a site).
CREATE UNIQUE INDEX dashboards_by_slug ON dashboards (hub_site_id, slug);

-- Apps, shared by every board (an app item or bookmark points at one).
CREATE TABLE board_apps (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    description TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 512),
    icon TEXT CHECK (icon IS NULL OR length(icon) <= 80),
    -- What a click opens: an http:// or https:// address, or '' (none).
    address TEXT NOT NULL DEFAULT '' CHECK (length(address) <= 2000),
    -- What the status check asks, if not the address. '' means the address.
    ping_address TEXT NOT NULL DEFAULT '' CHECK (length(ping_address) <= 2000),
    -- An app behind Bottleship's gate (step 12): who may see it comes from there.
    app_id INTEGER REFERENCES apps (id) ON DELETE SET NULL,
    -- The site it belongs to, like `apps` (step 48b).
    hub_site_id INTEGER NOT NULL DEFAULT 1 REFERENCES hub_sites (id) ON DELETE CASCADE,
    -- The last check: up (an answer below 500), its status and time taken.
    up INTEGER CHECK (up IN (0, 1)),
    status_code INTEGER,
    ms INTEGER,
    checked_at INTEGER,
    created_at INTEGER NOT NULL
) STRICT;

-- Items: any kind the registry knows (checked in Rust, as widgets'
-- integrations are), with their options, a title of their own (optional)
-- and extra CSS classes and a border colour for the board's custom CSS.
CREATE TABLE tiles_new (
    id INTEGER PRIMARY KEY,
    dashboard_id INTEGER NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    position INTEGER NOT NULL DEFAULT 0,
    kind TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 40 AND kind NOT GLOB '*[^a-z0-9_-]*'),
    title TEXT NOT NULL,
    address TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL DEFAULT '',
    width INTEGER NOT NULL DEFAULT 1 CHECK (width BETWEEN 1 AND 24),
    height INTEGER NOT NULL DEFAULT 1 CHECK (height BETWEEN 1 AND 24),
    visibility TEXT NOT NULL DEFAULT 'same'
        CHECK (visibility IN ('same', 'signed_in', 'groups', 'admins')),
    min_rank TEXT NOT NULL DEFAULT 'user'
        CHECK (min_rank IN ('user', 'power_user', 'super_user')),
    up INTEGER CHECK (up IN (0, 1)),
    checked_at INTEGER,
    icon TEXT CHECK (icon IS NULL OR length(icon) <= 80),
    machine_id TEXT REFERENCES machines (id) ON DELETE SET NULL,
    -- The widget's options, a JSON object checked against its kind.
    options TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(options) AND json_type(options) = 'object'
                                              AND length(options) <= 65536),
    css_classes TEXT NOT NULL DEFAULT '' CHECK (length(css_classes) <= 200),
    border_color TEXT
        CHECK (border_color IS NULL OR (length(border_color) = 7 AND border_color GLOB '#[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]')),
    -- For app items: which app.
    board_app_id INTEGER REFERENCES board_apps (id) ON DELETE SET NULL
) STRICT;

INSERT INTO tiles_new (id, dashboard_id, position, kind, title, address, body, width, height,
                       visibility, min_rank, up, checked_at, icon, machine_id)
    SELECT id, dashboard_id, position, kind, title, address, body, width, height,
           visibility, min_rank, up, checked_at, icon, machine_id
    FROM tiles;

DROP TABLE tiles;
ALTER TABLE tiles_new RENAME TO tiles;
CREATE INDEX tiles_by_dashboard ON tiles (dashboard_id, position);
CREATE INDEX tiles_by_machine ON tiles (machine_id) WHERE machine_id IS NOT NULL;
CREATE INDEX tiles_by_board_app ON tiles (board_app_id);

-- One layout per screen size. The page uses the one with the largest
-- breakpoint the screen is at least as wide as.
CREATE TABLE board_layouts (
    id INTEGER PRIMARY KEY,
    dashboard_id INTEGER NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 32),
    role TEXT NOT NULL CHECK (role IN ('mobile', 'base', 'custom')),
    breakpoint INTEGER NOT NULL CHECK (breakpoint BETWEEN 0 AND 32767),
    columns INTEGER NOT NULL CHECK (columns BETWEEN 1 AND 24),
    -- Made from Base and not edited since: "Reset from Base" and new items
    -- in Base keep it in step.
    from_base INTEGER NOT NULL DEFAULT 1 CHECK (from_base IN (0, 1)),
    CHECK (role != 'mobile' OR breakpoint = 0),
    UNIQUE (dashboard_id, breakpoint)
) STRICT;
CREATE UNIQUE INDEX board_layouts_one_mobile ON board_layouts (dashboard_id) WHERE role = 'mobile';
CREATE UNIQUE INDEX board_layouts_one_base ON board_layouts (dashboard_id) WHERE role = 'base';

-- Tabs (in order) and containers. A container's options are a JSON object
-- (title shown, collapsible, "open all", scrolling).
CREATE TABLE board_sections (
    id INTEGER PRIMARY KEY,
    dashboard_id INTEGER NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('tab', 'container')),
    name TEXT NOT NULL DEFAULT '' CHECK (length(name) <= 64),
    position INTEGER NOT NULL DEFAULT 0,
    options TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(options) AND json_type(options) = 'object'
                                              AND length(options) <= 4096)
) STRICT;
CREATE INDEX board_sections_by_board ON board_sections (dashboard_id, kind, position);

-- Where a container sits, per layout: inside a tab or another container.
CREATE TABLE board_section_places (
    section_id INTEGER NOT NULL REFERENCES board_sections (id) ON DELETE CASCADE,
    layout_id INTEGER NOT NULL REFERENCES board_layouts (id) ON DELETE CASCADE,
    parent_id INTEGER NOT NULL REFERENCES board_sections (id) ON DELETE CASCADE,
    x INTEGER NOT NULL CHECK (x BETWEEN 0 AND 23),
    y INTEGER NOT NULL CHECK (y BETWEEN 0 AND 32767),
    w INTEGER NOT NULL CHECK (w BETWEEN 1 AND 24),
    h INTEGER NOT NULL CHECK (h BETWEEN 1 AND 24),
    PRIMARY KEY (section_id, layout_id),
    CHECK (parent_id != section_id)
) STRICT;

-- Where an item sits, per layout. It may be in a different section in each.
CREATE TABLE board_item_places (
    tile_id INTEGER NOT NULL REFERENCES tiles (id) ON DELETE CASCADE,
    layout_id INTEGER NOT NULL REFERENCES board_layouts (id) ON DELETE CASCADE,
    section_id INTEGER NOT NULL REFERENCES board_sections (id) ON DELETE CASCADE,
    x INTEGER NOT NULL CHECK (x BETWEEN 0 AND 23),
    y INTEGER NOT NULL CHECK (y BETWEEN 0 AND 32767),
    w INTEGER NOT NULL CHECK (w BETWEEN 1 AND 24),
    h INTEGER NOT NULL CHECK (h BETWEEN 1 AND 24),
    PRIMARY KEY (tile_id, layout_id)
) STRICT;
CREATE INDEX board_item_places_by_section ON board_item_places (section_id, layout_id);
