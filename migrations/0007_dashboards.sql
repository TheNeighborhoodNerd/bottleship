-- Dashboards and their tiles (roadmap step 9, f35, f36, f37).
--
-- Admins build dashboards; everyone else only looks. Who may see a
-- dashboard uses the same words as websites (see 0005 and 0006), and each
-- tile may be narrowed further. All times are whole seconds since 1970 (UTC).

CREATE TABLE dashboards (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    -- Order in the menu, lowest first.
    position INTEGER NOT NULL DEFAULT 0,
    -- 'everyone' (only after the admin confirmed a warning), 'signed_in',
    -- 'groups' or 'admins' (where a new dashboard starts).
    visibility TEXT NOT NULL DEFAULT 'admins'
        CHECK (visibility IN ('everyone', 'signed_in', 'groups', 'admins')),
    -- With 'signed_in': 'user', 'power_user' or 'super_user' and above.
    min_rank TEXT NOT NULL DEFAULT 'user'
        CHECK (min_rank IN ('user', 'power_user', 'super_user')),
    -- Shown only to visitors who pass the home-network check.
    home_only INTEGER NOT NULL DEFAULT 0 CHECK (home_only IN (0, 1)),
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE dashboard_groups (
    dashboard_id INTEGER NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    PRIMARY KEY (dashboard_id, group_id)
) STRICT;

CREATE TABLE tiles (
    id INTEGER PRIMARY KEY,
    dashboard_id INTEGER NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    -- Order on the dashboard, lowest first.
    position INTEGER NOT NULL DEFAULT 0,
    kind TEXT NOT NULL CHECK (kind IN ('app', 'link', 'note', 'clock')),
    title TEXT NOT NULL,
    -- For apps and links: an http:// or https:// address.
    address TEXT NOT NULL DEFAULT '',
    -- For notes: plain text, shown as written (never as HTML).
    body TEXT NOT NULL DEFAULT '',
    -- Size in grid cells.
    width INTEGER NOT NULL DEFAULT 1 CHECK (width BETWEEN 1 AND 4),
    height INTEGER NOT NULL DEFAULT 1 CHECK (height BETWEEN 1 AND 3),
    -- 'same' as the dashboard, or narrower: 'signed_in', 'groups', 'admins'.
    visibility TEXT NOT NULL DEFAULT 'same'
        CHECK (visibility IN ('same', 'signed_in', 'groups', 'admins')),
    min_rank TEXT NOT NULL DEFAULT 'user'
        CHECK (min_rank IN ('user', 'power_user', 'super_user')),
    -- For apps, the last simple check: 1 up, 0 down, NULL not checked yet.
    up INTEGER CHECK (up IN (0, 1)),
    checked_at INTEGER
) STRICT;

CREATE INDEX tiles_by_dashboard ON tiles (dashboard_id, position);

CREATE TABLE tile_groups (
    tile_id INTEGER NOT NULL REFERENCES tiles (id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    PRIMARY KEY (tile_id, group_id)
) STRICT;
